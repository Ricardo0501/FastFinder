//! Multi-threaded unprivileged directory walker used as cross-platform
//! fallback for non-NTFS volumes, network shares, or unprivileged directory scans.

use crate::{ScanStats, VolumeScanner};
use ff_core::{EntryFlags, FfError, FfResult, ScanSink, ScannedRecord, VolumeInfo};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Instant, UNIX_EPOCH};

/// Multi-threaded directory walker powered by `rayon::scope`.
#[derive(Clone, Debug)]
pub struct ParallelWalkerScanner {
    pub root: PathBuf,
    pub label: String,
}

impl ParallelWalkerScanner {
    /// Creates a parallel walker rooted at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let label = root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Local")
            .to_string();
        Self { root, label }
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

impl VolumeScanner for ParallelWalkerScanner {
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
                fs_type: "FS_WALKER".to_string(),
                is_ntfs: false,
            },
            root_native_id,
        );

        let next_id = AtomicU64::new(2);
        let entries_scanned = AtomicU64::new(0);
        let dirs_scanned = AtomicU64::new(0);
        let (tx, rx) = mpsc::channel::<Vec<OwnedRecord>>();

        std::thread::scope(|tscope| {
            let root = &self.root;
            let next_id_ref = &next_id;
            let entries_ref = &entries_scanned;
            let dirs_ref = &dirs_scanned;

            tscope.spawn(move || {
                rayon::scope(|scope| {
                    walk_dir(
                        scope,
                        root,
                        root_native_id,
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
            backend: "ParallelWalkerScanner",
            usn_journal_id: None,
            next_usn: None,
        })
    }
}

fn walk_dir<'scope>(
    scope: &rayon::Scope<'scope>,
    dir: &Path,
    parent_id: u64,
    next_id: &'scope AtomicU64,
    entries_scanned: &'scope AtomicU64,
    dirs_scanned: &'scope AtomicU64,
    tx: mpsc::Sender<Vec<OwnedRecord>>,
) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };

    let mut batch: Vec<OwnedRecord> = Vec::with_capacity(64);
    let mut subdirs: Vec<(PathBuf, u64)> = Vec::new();

    for entry_res in read_dir {
        let Ok(entry) = entry_res else {
            continue;
        };
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() {
            continue;
        }

        let is_symlink = ft.is_symlink();
        let is_dir = ft.is_dir() && !is_symlink;
        let id = next_id.fetch_add(1, Ordering::Relaxed);

        let mut flags = EntryFlags::NONE;
        if is_dir {
            flags = flags.with(EntryFlags::IS_DIR);
        }
        if is_symlink {
            flags = flags.with(EntryFlags::IS_SYMLINK);
        }

        let (size, mtime_secs, extra_flags) = match entry.metadata() {
            Ok(meta) => {
                let sz = if is_dir { 0 } else { meta.len() };
                let mt = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let xf = platform_flags(&meta, &name);
                (sz, mt, xf)
            }
            Err(_) => (0, 0, EntryFlags::NONE),
        };
        flags = EntryFlags::from_bits(flags.bits() | extra_flags.bits());

        if is_dir {
            dirs_scanned.fetch_add(1, Ordering::Relaxed);
            subdirs.push((entry.path(), id));
        }
        entries_scanned.fetch_add(1, Ordering::Relaxed);

        batch.push(OwnedRecord {
            native_id: id,
            native_parent_id: parent_id,
            name,
            flags,
            size,
            mtime_secs,
        });
    }

    if !batch.is_empty() {
        let _ = tx.send(batch);
    }

    for (subdir, sub_id) in subdirs {
        let tx_child = tx.clone();
        scope.spawn(move |s| {
            walk_dir(
                s,
                &subdir,
                sub_id,
                next_id,
                entries_scanned,
                dirs_scanned,
                tx_child,
            );
        });
    }
}

#[cfg(windows)]
fn platform_flags(meta: &std::fs::Metadata, _name: &str) -> EntryFlags {
    use std::os::windows::fs::MetadataExt;
    let attrs = meta.file_attributes();
    let mut flags = EntryFlags::NONE;
    if (attrs & 0x2) != 0 {
        flags = flags.with(EntryFlags::IS_HIDDEN);
    }
    if (attrs & 0x4) != 0 {
        flags = flags.with(EntryFlags::IS_SYSTEM);
    }
    if (attrs & 0x1) != 0 {
        flags = flags.with(EntryFlags::IS_READONLY);
    }
    flags
}

#[cfg(not(windows))]
fn platform_flags(meta: &std::fs::Metadata, name: &str) -> EntryFlags {
    let mut flags = EntryFlags::NONE;
    if name.starts_with('.') {
        flags = flags.with(EntryFlags::IS_HIDDEN);
    }
    if meta.permissions().readonly() {
        flags = flags.with(EntryFlags::IS_READONLY);
    }
    flags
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
    fn scans_real_workspace_docs_directory() {
        let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs");
        let scanner = ParallelWalkerScanner::new(&docs_dir);
        let mut sink = CaptureSink(Vec::new());
        let stats = scanner.scan(&mut sink).expect("docs scan succeeds");
        assert!(stats.entries_scanned >= 2);
        assert!(sink.0.iter().any(|n| n == "MEMORY.md"));
    }
}
