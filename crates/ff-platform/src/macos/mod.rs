//! macOS native volume discovery, `getattrlistbulk` batched syscall scanner,
//! and Apple `FSEvents` real-time watcher.

pub mod scanner;
pub mod watcher;

use ff_core::{FfResult, VolumeInfo};
use std::path::Path;

/// Lists macOS mounted volumes (`/` plus external volumes under `/Volumes`).
pub fn list_volumes() -> FfResult<Vec<VolumeInfo>> {
    let mut volumes = vec![VolumeInfo {
        id: 0,
        root_path: "/".to_string(),
        label: "Macintosh HD".to_string(),
        fs_type: "APFS".to_string(),
        is_ntfs: false,
    }];

    if let Ok(entries) = std::fs::read_dir("/Volumes") {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(meta) = std::fs::symlink_metadata(&path) {
                // Skip the symlink back to `/` (e.g., `/Volumes/Macintosh HD -> /`).
                if meta.file_type().is_symlink() {
                    if let Ok(target) = std::fs::read_link(&path) {
                        if target == Path::new("/") {
                            continue;
                        }
                    }
                }
                if meta.is_dir() {
                    let label = entry.file_name().to_string_lossy().into_owned();
                    volumes.push(VolumeInfo {
                        id: volumes.len() as u16,
                        root_path: path.to_string_lossy().into_owned(),
                        label,
                        fs_type: "Volume".to_string(),
                        is_ntfs: false,
                    });
                }
            }
        }
    }

    Ok(volumes)
}
