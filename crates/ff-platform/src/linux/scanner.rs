//! Ultra-fast Linux filesystem scanner using raw `SYS_getdents64`, `fstatat`,
//! pseudo-FS exclusions, and `(st_dev, st_ino)` bind-mount deduplication.

use crate::unix_common::{
    is_linux_excluded_path, parse_linux_dirent64_buffer, InodeGuard, DT_DIR, DT_LNK, DT_UNKNOWN,
};
use crate::{ScanStats, VolumeScanner};
use ff_core::{EntryFlags, FfError, FfResult, ScanSink, ScannedRecord, VolumeInfo};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Instant;

const DIRENT_BUF_BYTES: usize = 64 * 1024;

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

/// Multi-threaded Linux scanner using `SYS_getdents64` + `fstatat`.
#[derive(Clone, Debug)]
pub struct LinuxFastScanner {
    pub root: PathBuf,
    pub label: String,
}

impl LinuxFastScanner {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let label = root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Root")
            .to_string();
        Self { root, label }
    }
}

impl VolumeScanner for LinuxFastScanner {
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
                fs_type: "LinuxVFS".to_string(),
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
                    walk_linux_dir(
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
            backend: "LinuxGetdents64Scanner",
            usn_journal_id: None,
            next_usn: None,
        })
    }
}

#[allow(clippy::too_many_arguments, clippy::unnecessary_cast)]
fn walk_linux_dir<'scope>(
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
        return;
    }
    let fd = SafeFd(raw_fd);

    let mut raw_buf = vec![0u8; DIRENT_BUF_BYTES];
    let mut batch = Vec::with_capacity(64);
    let mut subdirs: Vec<(PathBuf, u64)> = Vec::new();

    loop {
        let nread = unsafe {
            libc::syscall(
                libc::SYS_getdents64,
                fd.0,
                raw_buf.as_mut_ptr(),
                raw_buf.len() as libc::c_uint,
            )
        };
        if nread <= 0 {
            break;
        }
        let entries = parse_linux_dirent64_buffer(&raw_buf[..nread as usize]);
        for entry in entries {
            let Ok(c_name) = CString::new(entry.name.as_str()) else {
                continue;
            };
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            let stat_ok =
                unsafe { libc::fstatat(fd.0, c_name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) }
                    == 0;

            let (is_dir, is_symlink) = if entry.d_type != DT_UNKNOWN {
                (entry.d_type == DT_DIR, entry.d_type == DT_LNK)
            } else if stat_ok {
                let fmt = st.st_mode & libc::S_IFMT;
                (fmt == libc::S_IFDIR, fmt == libc::S_IFLNK)
            } else {
                (false, false)
            };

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

            let (size, mtime_secs) = if stat_ok {
                let sz = if is_dir { 0 } else { st.st_size.max(0) as u64 };
                (sz, st.st_mtime as i64)
            } else {
                (0, 0)
            };

            let id = next_id.fetch_add(1, Ordering::Relaxed);
            entries_scanned.fetch_add(1, Ordering::Relaxed);

            if is_dir && !is_symlink {
                let child_path = dir.join(&entry.name);
                let child_str = child_path.to_string_lossy();
                if !is_linux_excluded_path(&child_str)
                    && (!stat_ok || guard.visit(st.st_dev as u64, st.st_ino as u64))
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
                size,
                mtime_secs,
            });
        }
    }

    if !batch.is_empty() {
        let _ = tx.send(batch);
    }

    for (subdir, sub_id) in subdirs {
        let tx_child = tx.clone();
        scope.spawn(move |s| {
            walk_linux_dir(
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
    fn scans_real_directory_with_getdents64() {
        let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        let scanner = LinuxFastScanner::new(&docs_dir);
        let mut sink = CaptureSink(Vec::new());
        let stats = scanner.scan(&mut sink).expect("getdents64 scan succeeds");
        assert_eq!(stats.backend, "LinuxGetdents64Scanner");
        assert!(stats.entries_scanned >= 2);
        assert!(sink.0.iter().any(|n| n == "MEMORY.md"));
    }
}
