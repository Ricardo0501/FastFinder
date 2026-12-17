//! Bounded immediate directory summary (direct child counts and top items).

use crate::{FolderChild, PreviewPayload};
use ff_core::FfResult;
use std::path::Path;

const MAX_SCAN_CHILDREN: usize = 500;
const MAX_TOP_CHILDREN: usize = 15;

pub fn preview_folder(path: &Path) -> FfResult<PreviewPayload> {
    let read_dir = std::fs::read_dir(path)?;
    let mut direct_files = 0usize;
    let mut direct_dirs = 0usize;
    let mut immediate_bytes = 0u64;
    let mut truncated = false;
    let mut children: Vec<FolderChild> = Vec::with_capacity(64);

    for (idx, entry_res) in read_dir.enumerate() {
        if idx >= MAX_SCAN_CHILDREN {
            truncated = true;
            break;
        }
        let Ok(entry) = entry_res else {
            continue;
        };
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let is_dir = ft.is_dir();
        let size = if is_dir {
            direct_dirs += 1;
            0
        } else {
            direct_files += 1;
            let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
            immediate_bytes = immediate_bytes.saturating_add(sz);
            sz
        };

        children.push(FolderChild {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir,
            size,
        });
    }

    children.sort_unstable_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.name.cmp(&b.name))
    });
    children.truncate(MAX_TOP_CHILDREN);

    Ok(PreviewPayload::Folder {
        direct_files,
        direct_dirs,
        immediate_bytes,
        truncated,
        top_children: children,
    })
}
