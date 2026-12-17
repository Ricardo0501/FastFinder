//! 3-stage cryptographic duplicate file finder:
//! 1) In-RAM exact-size grouping (0 disk I/O)
//! 2) Parallel partial `BLAKE3` hash (first 4 KB + last 4 KB)
//! 3) Parallel full streaming `BLAKE3` verification (`64 KB` buffer)

use ff_core::{EntryFlags, EntryId, ROOT_PARENT};
use ff_index::FileIndex;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

const PARTIAL_WINDOW: usize = 4096;
const FULL_READ_BUF: usize = 64 * 1024;

/// Group of byte-identical files sharing the same `BLAKE3` digest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub hash_short: String,
    pub size_bytes: u64,
    pub wasted_bytes: u64,
    pub files: Vec<String>,
}

/// Summary report returned by `find_duplicates`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DuplicateReport {
    pub total_groups: usize,
    pub total_duplicate_files: usize,
    pub total_wasted_bytes: u64,
    pub candidates_hashed: usize,
    pub elapsed_ms: u64,
    pub cancelled: bool,
    pub groups: Vec<DuplicateGroup>,
}

/// Scans `index` for exact duplicate files >= `min_size_bytes`, aborting if `cancel_gen != my_gen`.
pub fn find_duplicates(
    index: &FileIndex,
    min_size_bytes: u64,
    max_groups: usize,
    cancel_gen: &AtomicU64,
    my_gen: u64,
) -> DuplicateReport {
    let start = Instant::now();
    let min_sz = min_size_bytes.max(1);

    // Stage 1: Group by exact size in RAM (0 disk reads).
    let mut by_size: FxHashMap<u64, Vec<EntryId>> = FxHashMap::default();
    for (idx, entry) in index.entries().iter().enumerate() {
        let flags = EntryFlags::from_bits(entry.flags);
        if flags.is_dir() || flags.is_deleted() || flags.is_symlink() {
            continue;
        }
        if entry.parent_id == ROOT_PARENT && entry.name_len == 0 {
            continue;
        }
        let id = idx as EntryId;
        let sz = index.size(id);
        if sz < min_sz {
            continue;
        }
        by_size.entry(sz).or_default().push(id);
    }

    let mut path_buf = String::with_capacity(256);
    let mut size_candidates: Vec<(u64, String)> = Vec::new();
    for (sz, ids) in by_size {
        if ids.len() >= 2 {
            for id in ids {
                index.resolve_path(id, &mut path_buf);
                size_candidates.push((sz, path_buf.clone()));
            }
        }
    }

    if size_candidates.is_empty() || cancel_gen.load(Ordering::Relaxed) != my_gen {
        return empty_report(start, cancel_gen.load(Ordering::Relaxed) != my_gen);
    }

    // Stage 2: Parallel partial BLAKE3 (first 4 KB + last 4 KB).
    let cancelled = AtomicBool::new(false);
    let partial_hashed: Vec<(u64, [u8; 32], String)> = size_candidates
        .into_par_iter()
        .filter_map(|(sz, path)| {
            if cancelled.load(Ordering::Relaxed) || cancel_gen.load(Ordering::Relaxed) != my_gen {
                cancelled.store(true, Ordering::Relaxed);
                return None;
            }
            let h = partial_blake3(&path, sz)?;
            Some((sz, h, path))
        })
        .collect();

    if cancelled.load(Ordering::Relaxed) || cancel_gen.load(Ordering::Relaxed) != my_gen {
        return empty_report(start, true);
    }

    let mut by_partial: FxHashMap<(u64, [u8; 32]), Vec<String>> = FxHashMap::default();
    for (sz, h, path) in partial_hashed {
        by_partial.entry((sz, h)).or_default().push(path);
    }

    let mut full_candidates: Vec<(u64, String)> = Vec::new();
    for ((sz, _), paths) in by_partial {
        if paths.len() >= 2 {
            for p in paths {
                full_candidates.push((sz, p));
            }
        }
    }

    let candidates_hashed = full_candidates.len();
    if candidates_hashed == 0 {
        return empty_report(start, false);
    }

    // Stage 3: Parallel full streaming BLAKE3 verification.
    let full_hashed: Vec<(u64, [u8; 32], String)> = full_candidates
        .into_par_iter()
        .filter_map(|(sz, path)| {
            if cancelled.load(Ordering::Relaxed) || cancel_gen.load(Ordering::Relaxed) != my_gen {
                cancelled.store(true, Ordering::Relaxed);
                return None;
            }
            let h = full_blake3(&path)?;
            Some((sz, h, path))
        })
        .collect();

    if cancelled.load(Ordering::Relaxed) || cancel_gen.load(Ordering::Relaxed) != my_gen {
        return empty_report(start, true);
    }

    let mut by_full: FxHashMap<(u64, [u8; 32]), Vec<String>> = FxHashMap::default();
    for (sz, h, path) in full_hashed {
        by_full.entry((sz, h)).or_default().push(path);
    }

    let mut groups: Vec<DuplicateGroup> = by_full
        .into_iter()
        .filter_map(|((sz, hash), mut files)| {
            if files.len() < 2 {
                return None;
            }
            files.sort();
            let wasted_bytes = sz.saturating_mul((files.len() - 1) as u64);
            let hash_short = format!(
                "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                hash[0], hash[1], hash[2], hash[3], hash[4], hash[5]
            );
            Some(DuplicateGroup {
                hash_short,
                size_bytes: sz,
                wasted_bytes,
                files,
            })
        })
        .collect();

    groups.sort_unstable_by(|a, b| {
        b.wasted_bytes
            .cmp(&a.wasted_bytes)
            .then_with(|| a.hash_short.cmp(&b.hash_short))
    });

    let total_groups = groups.len();
    let total_duplicate_files: usize = groups.iter().map(|g| g.files.len() - 1).sum();
    let total_wasted_bytes: u64 = groups.iter().map(|g| g.wasted_bytes).sum();

    if max_groups > 0 && groups.len() > max_groups {
        groups.truncate(max_groups);
    }

    DuplicateReport {
        total_groups,
        total_duplicate_files,
        total_wasted_bytes,
        candidates_hashed,
        elapsed_ms: start.elapsed().as_millis() as u64,
        cancelled: false,
        groups,
    }
}

fn partial_blake3(path: &str, size: u64) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; PARTIAL_WINDOW];

    let head_n = file.read(&mut buf).ok()?;
    hasher.update(&buf[..head_n]);

    if size > (PARTIAL_WINDOW as u64) * 2 {
        file.seek(SeekFrom::End(-(PARTIAL_WINDOW as i64))).ok()?;
        let tail_n = file.read(&mut buf).ok()?;
        hasher.update(&buf[..tail_n]);
    } else if size > PARTIAL_WINDOW as u64 {
        let mut rest = Vec::new();
        file.read_to_end(&mut rest).ok()?;
        hasher.update(&rest);
    }

    Some(*hasher.finalize().as_bytes())
}

fn full_blake3(path: &str) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; FULL_READ_BUF];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(*hasher.finalize().as_bytes())
}

fn empty_report(start: Instant, cancelled: bool) -> DuplicateReport {
    DuplicateReport {
        total_groups: 0,
        total_duplicate_files: 0,
        total_wasted_bytes: 0,
        candidates_hashed: 0,
        elapsed_ms: start.elapsed().as_millis() as u64,
        cancelled,
        groups: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::{ScannedRecord, VolumeInfo};
    use ff_index::IndexBuilder;

    #[test]
    fn finds_exact_blake3_duplicates_and_rejects_same_size_false_positives() {
        let dir = std::env::temp_dir().join(format!("ff_dupes_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dupes dir");

        let payload_a = vec![b'A'; 12_000];
        let payload_b = vec![b'B'; 12_000]; // Exact same size (12,000 B), different bytes!

        std::fs::write(dir.join("copy1.bin"), &payload_a).expect("write copy1");
        std::fs::write(dir.join("copy2.bin"), &payload_a).expect("write copy2");
        std::fs::write(dir.join("copy3.bin"), &payload_a).expect("write copy3");
        std::fs::write(dir.join("different.bin"), &payload_b).expect("write different");

        let mut b = IndexBuilder::new();
        let vol = b.add_volume(
            VolumeInfo {
                id: 0,
                root_path: dir.to_string_lossy().into_owned(),
                label: "Tmp".into(),
                fs_type: "FS".into(),
                is_ntfs: false,
            },
            1,
        );
        for (i, name) in ["copy1.bin", "copy2.bin", "copy3.bin", "different.bin"]
            .iter()
            .enumerate()
        {
            b.push_record(ScannedRecord {
                volume_id: vol,
                native_id: (i + 2) as u64,
                native_parent_id: 1,
                name,
                flags: EntryFlags::NONE,
                size: 12_000,
                mtime_secs: 1_770_000_000,
            });
        }
        let idx = b.finish();
        let gen = AtomicU64::new(1);

        let report = find_duplicates(&idx, 1024, 50, &gen, 1);
        assert!(!report.cancelled);
        assert_eq!(report.total_groups, 1);
        assert_eq!(report.total_duplicate_files, 2);
        assert_eq!(report.total_wasted_bytes, 24_000);
        assert_eq!(report.groups[0].files.len(), 3);
        assert!(!report.groups[0]
            .files
            .iter()
            .any(|f| f.ends_with("different.bin")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
