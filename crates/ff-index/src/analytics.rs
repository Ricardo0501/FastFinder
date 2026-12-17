//! Instant in-RAM disk space analyzer operating directly over the `FileIndex`
//! Structure-of-Arrays (SoA) without touching the filesystem.

use crate::soa::FileIndex;
use ff_core::{EntryFlags, EntryId, FileCategory, ROOT_PARENT};
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// Aggregated space usage for a single semantic category.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CategoryUsage {
    pub category: String,
    pub bytes: u64,
    pub file_count: usize,
    pub percent: f64,
}

/// Recursive folder size summary computed in-RAM via `parent_id` rollups.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderUsage {
    pub entry_id: EntryId,
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub file_count: u32,
    pub percent: f64,
}

/// Top individual large file discovered in RAM.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LargeFile {
    pub entry_id: EntryId,
    pub name: String,
    pub path: String,
    pub bytes: u64,
}

/// Full storage analytics report returned to desktop UI or CLI.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StorageReport {
    pub total_bytes: u64,
    pub total_files: usize,
    pub total_dirs: usize,
    pub elapsed_us: u64,
    pub categories: Vec<CategoryUsage>,
    pub top_folders: Vec<FolderUsage>,
    pub top_files: Vec<LargeFile>,
}

/// Computes folder tree rollups, category breakdown, and heaviest files in O(N) RAM.
pub fn analyze_storage(index: &FileIndex, top_dirs: usize, top_files: usize) -> StorageReport {
    let start = Instant::now();
    let entries = index.entries();
    let n = entries.len();

    let mut folder_bytes = vec![0u64; n];
    let mut folder_counts = vec![0u32; n];
    let mut cat_bytes = [0u64; 10];
    let mut cat_counts = [0usize; 10];

    let mut total_bytes = 0u64;
    let mut total_files = 0usize;
    let mut total_dirs = 0usize;
    let mut file_candidates: Vec<(u64, EntryId)> = Vec::new();

    for (idx, entry) in entries.iter().enumerate() {
        let flags = EntryFlags::from_bits(entry.flags);
        if flags.is_deleted() {
            continue;
        }
        if entry.parent_id == ROOT_PARENT && entry.name_len == 0 {
            continue;
        }

        let id = idx as EntryId;
        if flags.is_dir() {
            total_dirs += 1;
            continue;
        }

        let sz = index.size(id);
        total_files += 1;
        total_bytes = total_bytes.saturating_add(sz);

        let cat = index.ext_interner().category(entry.ext_id);
        let cat_idx = (cat as usize).min(cat_bytes.len() - 1);
        cat_bytes[cat_idx] = cat_bytes[cat_idx].saturating_add(sz);
        cat_counts[cat_idx] += 1;

        if top_files > 0 && sz > 0 {
            file_candidates.push((sz, id));
        }

        // Propagate size & file count up the parent directory chain.
        let mut curr = entry.parent_id;
        let mut depth = 0usize;
        while curr != ROOT_PARENT && (curr as usize) < n && depth < 256 {
            let ci = curr as usize;
            folder_bytes[ci] = folder_bytes[ci].saturating_add(sz);
            folder_counts[ci] = folder_counts[ci].saturating_add(1);
            let next_parent = entries[ci].parent_id;
            if next_parent == curr {
                break;
            }
            curr = next_parent;
            depth += 1;
        }
    }

    let denom = if total_bytes > 0 {
        total_bytes as f64
    } else {
        1.0
    };

    let cat_labels: &[(FileCategory, &str)] = &[
        (FileCategory::Video, "Video"),
        (FileCategory::Image, "Imágenes"),
        (FileCategory::Code, "Código"),
        (FileCategory::Document, "Documentos"),
        (FileCategory::Archive, "Comprimidos"),
        (FileCategory::Audio, "Audio"),
        (FileCategory::Executable, "Ejecutables"),
        (FileCategory::Other, "Otros"),
    ];

    let mut categories: Vec<CategoryUsage> = cat_labels
        .iter()
        .filter_map(|&(cat, label)| {
            let idx = cat as usize;
            if cat_counts[idx] == 0 {
                return None;
            }
            Some(CategoryUsage {
                category: label.to_string(),
                bytes: cat_bytes[idx],
                file_count: cat_counts[idx],
                percent: (cat_bytes[idx] as f64 / denom) * 100.0,
            })
        })
        .collect();
    categories.sort_unstable_by_key(|c| std::cmp::Reverse(c.bytes));

    let mut dir_candidates: Vec<(u64, EntryId)> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, e)| {
            let flags = EntryFlags::from_bits(e.flags);
            if !flags.is_dir() || flags.is_deleted() {
                return None;
            }
            if e.parent_id == ROOT_PARENT && e.name_len == 0 {
                return None;
            }
            let b = folder_bytes[idx];
            if b == 0 && folder_counts[idx] == 0 {
                return None;
            }
            Some((b, idx as EntryId))
        })
        .collect();

    if dir_candidates.len() > top_dirs && top_dirs > 0 {
        dir_candidates.select_nth_unstable_by(top_dirs, |a, b| b.0.cmp(&a.0));
        dir_candidates.truncate(top_dirs);
    } else if top_dirs == 0 {
        dir_candidates.clear();
    }
    dir_candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut path_buf = String::with_capacity(256);
    let top_folders = dir_candidates
        .into_iter()
        .map(|(bytes, id)| {
            index.resolve_path(id, &mut path_buf);
            FolderUsage {
                entry_id: id,
                name: index.name(id).to_string(),
                path: path_buf.clone(),
                bytes,
                file_count: folder_counts[id as usize],
                percent: (bytes as f64 / denom) * 100.0,
            }
        })
        .collect();

    if file_candidates.len() > top_files && top_files > 0 {
        file_candidates.select_nth_unstable_by(top_files, |a, b| b.0.cmp(&a.0));
        file_candidates.truncate(top_files);
    }
    file_candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let top_files_list = file_candidates
        .into_iter()
        .map(|(bytes, id)| {
            index.resolve_path(id, &mut path_buf);
            LargeFile {
                entry_id: id,
                name: index.name(id).to_string(),
                path: path_buf.clone(),
                bytes,
            }
        })
        .collect();

    StorageReport {
        total_bytes,
        total_files,
        total_dirs,
        elapsed_us: start.elapsed().as_micros() as u64,
        categories,
        top_folders,
        top_files: top_files_list,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IndexBuilder;
    use ff_core::{ScannedRecord, VolumeInfo};

    #[test]
    fn rolls_up_nested_folder_sizes_and_categories_in_ram() {
        let mut b = IndexBuilder::new();
        let vol = b.add_volume(
            VolumeInfo {
                id: 0,
                root_path: "C:\\".into(),
                label: "Win".into(),
                fs_type: "NTFS".into(),
                is_ntfs: true,
            },
            1,
        );

        let rows: &[(u64, u64, &str, bool, u64)] = &[
            (2, 1, "Media", true, 0),
            (3, 2, "Videos", true, 0),
            (4, 3, "movie.mp4", false, 5_000),
            (5, 2, "cover.png", false, 1_500),
            (6, 1, "src", true, 0),
            (7, 6, "main.rs", false, 500),
        ];

        for &(id, parent, name, is_dir, size) in rows {
            b.push_record(ScannedRecord {
                volume_id: vol,
                native_id: id,
                native_parent_id: parent,
                name,
                flags: if is_dir {
                    EntryFlags::NONE.with(EntryFlags::IS_DIR)
                } else {
                    EntryFlags::NONE
                },
                size,
                mtime_secs: 1_770_000_000,
            });
        }

        let idx = b.finish();
        let report = analyze_storage(&idx, 5, 5);
        assert_eq!(report.total_bytes, 7_000);
        assert_eq!(report.total_files, 3);
        assert_eq!(report.total_dirs, 3);

        // `Media` holds `movie.mp4` (5000) + `cover.png` (1500) = 6500
        assert_eq!(report.top_folders[0].name, "Media");
        assert_eq!(report.top_folders[0].bytes, 6_500);
        assert_eq!(report.top_folders[0].file_count, 2);

        // `Videos` holds 5000
        assert_eq!(report.top_folders[1].name, "Videos");
        assert_eq!(report.top_folders[1].bytes, 5_000);

        // Largest file is `movie.mp4`
        assert_eq!(report.top_files[0].name, "movie.mp4");
        assert_eq!(report.top_files[0].bytes, 5_000);
        assert_eq!(report.categories[0].category, "Video");
    }
}
