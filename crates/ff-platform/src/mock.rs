//! Deterministic mock volume scanner generating realistic multi-level file
//! hierarchies (up to millions of entries) for benchmarks and cross-OS tests.

use crate::{ScanStats, VolumeScanner, VolumeWatcher, WatcherHandle};
use ff_core::{EntryFlags, FfResult, FsEvent, ScanSink, ScannedRecord, VolumeInfo};
use std::sync::mpsc::Sender;
use std::time::Instant;

/// Deterministic synthetic filesystem generator.
#[derive(Clone, Debug)]
pub struct MockVolumeScanner {
    pub target_entries: usize,
    pub root_path: String,
    pub seed: u64,
}

impl MockVolumeScanner {
    /// Creates a mock scanner targeting `target_entries` files and folders.
    pub fn new(target_entries: usize) -> Self {
        Self {
            target_entries,
            root_path: "C:\\".to_string(),
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

const TOP_DIRS: &[&str] = &[
    "Projects",
    "Documents",
    "Downloads",
    "Pictures",
    "Videos",
    "Music",
    "Users",
    "Windows",
    "Program Files",
    "Workspaces",
];

const SUB_DIRS: &[&str] = &[
    "src",
    "docs",
    "assets",
    "reports",
    "invoices",
    "2025",
    "2026",
    "node_modules",
    ".git",
    "target",
    "System32",
    "backups",
];

const STEMS: &[&str] = &[
    "main",
    "lib",
    "index",
    "invoice",
    "presupuesto",
    "report",
    "readme",
    "config",
    "engine",
    "logo",
    "avatar",
    "kernel",
    "backup",
    "notes",
    "fastfinder",
    "dashboard",
    "factura",
    "schema",
    "benchmark",
    "trailer",
];

const EXTS: &[&str] = &[
    "rs", "ts", "tsx", "pdf", "docx", "xlsx", "png", "jpg", "svg", "mp4", "mp3", "json", "toml",
    "md", "zip", "dll", "exe", "txt", "csv", "log",
];

struct Xorshift64(u64);

impl Xorshift64 {
    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

impl VolumeScanner for MockVolumeScanner {
    fn scan(&self, sink: &mut dyn ScanSink) -> FfResult<ScanStats> {
        let start = Instant::now();
        let vol_id = sink.begin_volume(
            VolumeInfo {
                id: 0,
                root_path: self.root_path.clone(),
                label: "MockDisk".to_string(),
                fs_type: "MOCK_NTFS".to_string(),
                is_ntfs: true,
            },
            1,
        );

        let mut rng = Xorshift64(self.seed.max(1));
        let mut next_id: u64 = 2;
        let mut entries_scanned: u64 = 0;
        let mut dirs_scanned: u64 = 0;

        // Build ~1 top dir + nested subdirs so paths look realistic (depth 3-4).
        let mut dir_ids = Vec::with_capacity(2048);
        for &top in TOP_DIRS {
            if entries_scanned as usize >= self.target_entries {
                break;
            }
            let top_id = next_id;
            next_id += 1;
            sink.on_record(ScannedRecord {
                volume_id: vol_id,
                native_id: top_id,
                native_parent_id: 1,
                name: top,
                flags: EntryFlags::NONE.with(EntryFlags::IS_DIR),
                size: 0,
                mtime_secs: 1_760_000_000,
            });
            dir_ids.push(top_id);
            entries_scanned += 1;
            dirs_scanned += 1;

            for &sub in SUB_DIRS {
                if entries_scanned as usize >= self.target_entries {
                    break;
                }
                let sub_id = next_id;
                next_id += 1;
                sink.on_record(ScannedRecord {
                    volume_id: vol_id,
                    native_id: sub_id,
                    native_parent_id: top_id,
                    name: sub,
                    flags: EntryFlags::NONE.with(EntryFlags::IS_DIR),
                    size: 0,
                    mtime_secs: 1_765_000_000,
                });
                dir_ids.push(sub_id);
                entries_scanned += 1;
                dirs_scanned += 1;
            }
        }

        // Add additional synthetic folders (~5% of total) for realistic folder counts.
        let extra_dirs = (self.target_entries / 25).min(20_000);
        let mut name_buf = String::with_capacity(48);

        for i in 0..extra_dirs {
            if entries_scanned as usize >= self.target_entries {
                break;
            }
            let parent = dir_ids[(rng.next_u64() as usize) % dir_ids.len()];
            let id = next_id;
            next_id += 1;
            name_buf.clear();
            use std::fmt::Write;
            let _ = write!(name_buf, "module_{i}");
            sink.on_record(ScannedRecord {
                volume_id: vol_id,
                native_id: id,
                native_parent_id: parent,
                name: &name_buf,
                flags: EntryFlags::NONE.with(EntryFlags::IS_DIR),
                size: 0,
                mtime_secs: 1_768_000_000,
            });
            dir_ids.push(id);
            entries_scanned += 1;
            dirs_scanned += 1;
        }

        // Populate remaining entries as realistic files.
        let base_mtime = 1_740_000_000i64;
        while (entries_scanned as usize) < self.target_entries {
            let r = rng.next_u64();
            let parent = dir_ids[(r as usize) % dir_ids.len()];
            let stem = STEMS[((r >> 16) as usize) % STEMS.len()];
            let ext = EXTS[((r >> 24) as usize) % EXTS.len()];
            let suffix = (r >> 32) % 10_000;

            name_buf.clear();
            use std::fmt::Write;
            if suffix < 100 && entries_scanned < 5000 {
                let _ = write!(name_buf, "{stem}.{ext}");
            } else {
                let _ = write!(name_buf, "{stem}_{suffix}.{ext}");
            }

            let size = match r % 20 {
                0 => 60_000_000 + (r % 250_000_000), // giant file > 50MB
                1..=3 => 1_500_000 + (r % 15_000_000),
                _ => 512 + (r % 256_000),
            };
            let mtime = base_mtime + ((r >> 40) % 40_000_000) as i64;

            let id = next_id;
            next_id += 1;
            sink.on_record(ScannedRecord {
                volume_id: vol_id,
                native_id: id,
                native_parent_id: parent,
                name: &name_buf,
                flags: EntryFlags::NONE,
                size,
                mtime_secs: mtime,
            });
            entries_scanned += 1;
        }

        Ok(ScanStats {
            entries_scanned,
            dirs_scanned,
            elapsed_ms: start.elapsed().as_millis() as u64,
            backend: "MockVolumeScanner",
            usn_journal_id: None,
            next_usn: None,
        })
    }
}

/// Deterministic mock watcher emitting preconfigured event batches on `start()`.
#[derive(Clone, Debug, Default)]
pub struct MockWatcher {
    pub batches: Vec<Vec<FsEvent>>,
}

struct MockWatcherHandle;
impl WatcherHandle for MockWatcherHandle {
    fn stop(&mut self) {}
}

impl VolumeWatcher for MockWatcher {
    fn start(&self, tx: Sender<Vec<FsEvent>>) -> FfResult<Box<dyn WatcherHandle>> {
        for batch in &self.batches {
            let _ = tx.send(batch.clone());
        }
        Ok(Box::new(MockWatcherHandle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::VolumeId;

    struct CountingSink(usize);
    impl ScanSink for CountingSink {
        fn begin_volume(&mut self, _info: VolumeInfo, _root_native_id: u64) -> VolumeId {
            0
        }
        fn on_record(&mut self, _record: ScannedRecord<'_>) {
            self.0 += 1;
        }
    }

    #[test]
    fn generates_exact_target_count() {
        let scanner = MockVolumeScanner::new(5_000);
        let mut sink = CountingSink(0);
        let stats = scanner.scan(&mut sink).expect("mock scan succeeds");
        assert_eq!(stats.entries_scanned, 5_000);
        assert_eq!(sink.0, 5_000);
    }
}
