//! Windows logical volume enumeration using `GetLogicalDrives` and
//! `GetVolumeInformationW`.

use ff_core::{FfResult, VolumeInfo};
use windows_sys::Win32::Storage::FileSystem::{GetLogicalDrives, GetVolumeInformationW};

/// Lists mounted Windows drive letters along with filesystem type and NTFS capability.
pub fn list_volumes() -> FfResult<Vec<VolumeInfo>> {
    let mask = unsafe { GetLogicalDrives() };
    let mut volumes = Vec::new();

    for bit in 0..26u32 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root_path = format!("{letter}:\\");
        let root_wide: Vec<u16> = root_path.encode_utf16().chain(std::iter::once(0)).collect();

        let mut vol_name = [0u16; 261];
        let mut fs_name = [0u16; 64];
        let ok = unsafe {
            GetVolumeInformationW(
                root_wide.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_name.as_mut_ptr(),
                fs_name.len() as u32,
            )
        };

        if ok == 0 {
            continue;
        }

        let label = utf16_cstr(&vol_name);
        let fs_type = utf16_cstr(&fs_name);
        let is_ntfs = fs_type.eq_ignore_ascii_case("NTFS");

        volumes.push(VolumeInfo {
            id: volumes.len() as u16,
            root_path,
            label,
            fs_type,
            is_ntfs,
        });
    }

    Ok(volumes)
}

fn utf16_cstr(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}
