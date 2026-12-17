//! `.zip` archive tree inspection without extracting files to disk.

use crate::{ArchiveEntry, PreviewPayload};
use ff_core::{FfError, FfResult};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

const MAX_ARCHIVE_ENTRIES: usize = 150;

pub fn preview_zip(path: &Path) -> FfResult<PreviewPayload> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut archive = zip::ZipArchive::new(reader)
        .map_err(|e| FfError::IndexCorrupted(format!("ZIP inválido o protegido: {e}")))?;

    let total_entries = archive.len();
    let mut total_uncompressed = 0u64;
    let mut entries = Vec::with_capacity(total_entries.min(MAX_ARCHIVE_ENTRIES));

    for i in 0..total_entries {
        let Ok(entry) = archive.by_index_raw(i) else {
            continue;
        };
        total_uncompressed = total_uncompressed.saturating_add(entry.size());
        if entries.len() < MAX_ARCHIVE_ENTRIES {
            entries.push(ArchiveEntry {
                name: entry.name().to_string(),
                compressed_size: entry.compressed_size(),
                uncompressed_size: entry.size(),
                is_dir: entry.is_dir(),
            });
        }
    }

    Ok(PreviewPayload::Archive {
        format: "ZIP".to_string(),
        total_entries,
        total_uncompressed,
        entries,
        truncated: total_entries > MAX_ARCHIVE_ENTRIES,
    })
}
