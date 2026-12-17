//! macOS platform stub (native `getattrlistbulk` + `FSEvents` scheduled for Phase 5).

use ff_core::{FfResult, VolumeInfo};

pub fn list_volumes() -> FfResult<Vec<VolumeInfo>> {
    Ok(vec![VolumeInfo {
        id: 0,
        root_path: "/".to_string(),
        label: "Macintosh HD".to_string(),
        fs_type: "APFS".to_string(),
        is_ntfs: false,
    }])
}
