//! Linux platform stub (native `getdents64`/`statx` + `fanotify` scheduled for Phase 5).

use ff_core::{FfResult, VolumeInfo};

pub fn list_volumes() -> FfResult<Vec<VolumeInfo>> {
    Ok(vec![VolumeInfo {
        id: 0,
        root_path: "/".to_string(),
        label: "Root".to_string(),
        fs_type: "VFS".to_string(),
        is_ntfs: false,
    }])
}
