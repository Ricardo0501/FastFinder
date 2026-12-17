//! Linux native volume discovery (`/proc/mounts`), raw `getdents64` scanner,
//! and `inotify` / `fanotify` watchers.

pub mod scanner;
pub mod watcher;

use crate::unix_common::parse_proc_mounts;
use ff_core::{FfResult, VolumeInfo};

/// Lists mounted non-virtual Linux filesystems from `/proc/mounts`.
pub fn list_volumes() -> FfResult<Vec<VolumeInfo>> {
    if let Ok(contents) = std::fs::read_to_string("/proc/mounts") {
        let parsed = parse_proc_mounts(&contents);
        if !parsed.is_empty() {
            return Ok(parsed);
        }
    }
    Ok(vec![VolumeInfo {
        id: 0,
        root_path: "/".to_string(),
        label: "Root".to_string(),
        fs_type: "VFS".to_string(),
        is_ntfs: false,
    }])
}
