//! Ultra-fast macOS filesystem scanner using `getattrlistbulk` batched kernel
//! syscalls, APFS firmlink exclusions, and TCC `EPERM` resilience.

use crate::unix_common::{
    is_macos_excluded_path, parse_macos_attrbulk_buffer, InodeGuard, ATTR_CMN_FILEID,
    ATTR_CMN_MODTIME, ATTR_CMN_NAME, ATTR_CMN_OBJTYPE, ATTR_CMN_RETURNED_ATTRS,
    ATTR_FILE_TOTALSIZE, VDIR, VLNK,
};
use crate::{ScanStats, VolumeScanner};
use ff_core::{EntryFlags, FfError, FfResult, ScanSink, ScannedRecord, VolumeInfo};
use std::ffi::{c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Instant;

const ATTR_BIT_MAP_COUNT: u16 = 5;
const BULK_BUF_BYTES: usize = 64 * 1024;

#[repr(C)]
#[derive(Clone, Copy)]
struct AttrList {
    bitmapcount: u16,
    reserved: u16,
    commonattr: u32,
    volattr: u32,
    dirattr: u32,
    fileattr: u32,
    forkattr: u32,
}

extern "C" {
    fn getattrlistbulk(
        dirfd: libc::c_int,
        alist: *mut AttrList,
        attribute_buffer: *mut c_void,
        buffer_size: libc::size_t,
        options: u64,
    ) -> libc::c_int;
}

struct SafeFd(libc::c_int);

impl Drop for SafeFd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe {
                libc::close(self.0);
            }
        }
    }
}

struct OwnedRecord {
    native_id: u64,
    native_parent_id: u64,
    name: String,
    flags: EntryFlags,
    size: u64,
    mtime_secs: i64,
}

/// Multi-threaded macOS scanner powered by Apple `getattrlistbulk`.
#[derive(Clone, Debug)]
pub struct MacosBulkScanner {
    pub root: PathBuf,
    pub label: String,
}

impl MacosBulkScanner {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let label = root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Macintosh HD")
            .to_string();
        Self { root, label }
    }
}

impl VolumeScanner for MacosBulkScanner {
    fn scan(&self, sink: &mut dyn ScanSink) -> FfResult<ScanStats> {
        if !self.root.exists() {
            return Err(FfError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("path does not exist: {}", self.root.display()),
            )));
        }

        let start = Instant::now();
        let root_str = self.root.to_string_lossy().into_owned();
        let root_native_id = 1u64;
        let vol_id = sink.begin_volume(
            VolumeInfo {
                id: 0,
                root_path: root_str,
                label: self.label.clone(),
                fs_type: "APFS".to_string(),
                is_ntfs: false,
            },
            root_native_id,
        );

        let guard = InodeGuard::new();
        if let Ok(c_root) = CString::new(self.root.as_os_str().as_bytes()) {
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            if unsafe { libc::lstat(c_root.as_ptr(), &mut st) } == 0 {
                #[allow(clippy::unnecessary_cast)]
                guard.visit(st.st_dev as u64, st.st_ino as u64);
            }
        }

        let next_id = AtomicU64::new(2);
        let entries_scanned = AtomicU64::new(0);
        let dirs_scanned = AtomicU64::new(0);
        let (tx, rx) = mpsc::channel::<Vec<OwnedRecord>>();

        std::thread::scope(|tscope| {
            let root = &self.root;
            let guard_ref = &guard;
            let next_id_ref = &next_id;
            let entries_ref = &entries_scanned;
            let dirs_ref = &dirs_scanned;

            tscope.spawn(move || {
                rayon::scope(|scope| {
                    walk_macos_dir(
                        scope,
                        root,
                        root_native_id,
                        guard_ref,
                        next_id_ref,
                        entries_ref,
                        dirs_ref,
                        tx,
                    );
                });
            });

            for batch in rx {
                for rec in &batch {
                    sink.on_record(ScannedRecord {
                        volume_id: vol_id,
                        native_id: rec.native_id,
                        native_parent_id: rec.native_parent_id,
                        name: &rec.name,
                        flags: rec.flags,
                        size: rec.size,
                        mtime_secs: rec.mtime_secs,
                    });
                }
            }
        });

        Ok(ScanStats {
            entries_scanned: entries_scanned.load(Ordering::Relaxed),
            dirs_scanned: dirs_scanned.load(Ordering::Relaxed),
            elapsed_ms: start.elapsed().as_millis() as u64,
            backend: "MacosGetattrlistbulkScanner",
            usn_journal_id: None,
            next_usn: None,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_macos_dir<'scope>(
    scope: &rayon::Scope<'scope>,
    dir: &Path,
    parent_id: u64,
    guard: &'scope InodeGuard,
    next_id: &'scope AtomicU64,
    entries_scanned: &'scope AtomicU64,
    dirs_scanned: &'scope AtomicU64,
    tx: mpsc::Sender<Vec<OwnedRecord>>,
) {
    let Ok(c_dir) = CString::new(dir.as_os_str().as_bytes()) else {
        return;
    };
    let raw_fd = unsafe {
        libc::open(
            c_dir.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if raw_fd < 0 {
        // Gracefully skip TCC-protected directories (EPERM/EACCES).
        return;
    }
    let fd = SafeFd(raw_fd);

    let mut dir_stat: libc::stat = unsafe { std::mem::zeroed() };
    let dir_dev = if unsafe { libc::fstat(fd.0, &mut dir_stat) } == 0 {
        dir_stat.st_dev as u64
    } else {
        0
    };

    let mut alist = AttrList {
        bitmapcount: ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: ATTR_CMN_RETURNED_ATTRS
            | ATTR_CMN_NAME
            | ATTR_CMN_OBJTYPE
            | ATTR_CMN_MODTIME
            | ATTR_CMN_FILEID,
        volattr: 0,
        dirattr: 0,
        fileattr: ATTR_FILE_TOTALSIZE,
        forkattr: 0,
    };

    let mut aligned = vec![0u64; BULK_BUF_BYTES / 8];
    let raw_buf: &mut [u8] = unsafe {
        std::slice::from_raw_parts_mut(aligned.as_mut_ptr().cast::<u8>(), aligned.len() * 8)
    };

    let mut batch = Vec::with_capacity(64);
    let mut subdirs: Vec<(PathBuf, u64)> = Vec::new();

    loop {
        let count = unsafe {
            getattrlistbulk(
                fd.0,
                &raw mut alist,
                raw_buf.as_mut_ptr().cast::<c_void>(),
                raw_buf.len(),
                0,
            )
        };
        if count <= 0 {
            break;
        }

        let entries = parse_macos_attrbulk_buffer(raw_buf, count as usize);
        for entry in entries {
            let is_dir = entry.obj_type == VDIR;
            let is_symlink = entry.obj_type == VLNK;

            let mut flags = EntryFlags::NONE;
            if is_dir {
                flags = flags.with(EntryFlags::IS_DIR);
            }
            if is_symlink {
                flags = flags.with(EntryFlags::IS_SYMLINK);
            }
            if entry.name.starts_with('.') {
                flags = flags.with(EntryFlags::IS_HIDDEN);
            }

            let id = next_id.fetch_add(1, Ordering::Relaxed);
            entries_scanned.fetch_add(1, Ordering::Relaxed);

            if is_dir && !is_symlink {
                let child_path = dir.join(&entry.name);
                let child_str = child_path.to_string_lossy();
                if !is_macos_excluded_path(&child_str)
                    && (entry.file_id == 0 || guard.visit(dir_dev, entry.file_id))
                {
                    dirs_scanned.fetch_add(1, Ordering::Relaxed);
                    subdirs.push((child_path, id));
                }
            }

            batch.push(OwnedRecord {
                native_id: id,
                native_parent_id: parent_id,
                name: entry.name,
                flags,
                size: if is_dir { 0 } else { entry.size },
                mtime_secs: entry.mtime_secs,
            });
        }
    }

    if !batch.is_empty() {
        let _ = tx.send(batch);
    }

    for (subdir, sub_id) in subdirs {
        let tx_child = tx.clone();
        scope.spawn(move |s| {
            walk_macos_dir(
                s,
                &subdir,
                sub_id,
                guard,
                next_id,
                entries_scanned,
                dirs_scanned,
                tx_child,
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::VolumeId;

    struct CaptureSink(Vec<String>);
    impl ScanSink for CaptureSink {
        fn begin_volume(&mut self, _info: VolumeInfo, _root_native_id: u64) -> VolumeId {
            0
        }
        fn on_record(&mut self, record: ScannedRecord<'_>) {
            self.0.push(record.name.to_string());
        }
    }

    #[test]
    fn scans_real_directory_with_getattrlistbulk() {
        let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        let scanner = MacosBulkScanner::new(&docs_dir);
        let mut sink = CaptureSink(Vec::new());
        let stats = scanner
            .scan(&mut sink)
            .expect("getattrlistbulk scan succeeds");
        assert_eq!(stats.backend, "MacosGetattrlistbulkScanner");
        assert!(stats.entries_scanned >= 2);
        assert!(sink.0.iter().any(|n| n == "MEMORY.md"));
    }
}
