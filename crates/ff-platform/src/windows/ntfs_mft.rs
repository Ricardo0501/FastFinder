//! Ultra-fast NTFS `$MFT` enumerator using `FSCTL_ENUM_USN_DATA`.

use crate::ntfs_parser::parse_usn_enum_buffer;
use crate::{ScanStats, VolumeScanner};
use ff_core::{FfError, FfResult, ScanSink, VolumeInfo};
use std::ffi::c_void;
use std::time::Instant;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_HANDLE_EOF, GENERIC_READ, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, MFT_ENUM_DATA_V0, USN_JOURNAL_DATA_V0,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const NTFS_ROOT_FRN: u64 = 5;
const ENUM_BUFFER_BYTES: usize = 128 * 1024;

struct SafeHandle(HANDLE);

impl Drop for SafeHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Scans an entire NTFS volume directly from its `$MFT` table via `DeviceIoControl`.
#[derive(Clone, Debug)]
pub struct NtfsMftScanner {
    pub drive_letter: char,
}

impl NtfsMftScanner {
    /// Creates an NTFS MFT scanner for `drive_letter` (e.g., `'C'`).
    pub fn new(drive_letter: char) -> Self {
        Self {
            drive_letter: drive_letter.to_ascii_uppercase(),
        }
    }
}

impl VolumeScanner for NtfsMftScanner {
    fn scan(&self, sink: &mut dyn ScanSink) -> FfResult<ScanStats> {
        let start = Instant::now();
        let device_path = format!("\\\\.\\{}:", self.drive_letter);
        let device_wide: Vec<u16> = device_path
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let handle = unsafe {
            CreateFileW(
                device_wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };

        if handle == INVALID_HANDLE_VALUE {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                return Err(FfError::AccessDenied {
                    target: device_path,
                });
            }
            return Err(FfError::Io(err));
        }
        let handle = SafeHandle(handle);

        // Query USN Journal metadata (optional; MFT enum still works if journal is disabled).
        let (usn_journal_id, next_usn) = query_usn_journal(handle.0);

        let vol_id = sink.begin_volume(
            VolumeInfo {
                id: 0,
                root_path: format!("{}:\\", self.drive_letter),
                label: String::new(),
                fs_type: "NTFS".to_string(),
                is_ntfs: true,
            },
            NTFS_ROOT_FRN,
        );

        let mut enum_data = MFT_ENUM_DATA_V0 {
            StartFileReferenceNumber: 0,
            LowUsn: 0,
            HighUsn: i64::MAX,
        };

        // 8-byte aligned backing storage for USN records.
        let mut aligned_buf = vec![0u64; ENUM_BUFFER_BYTES / 8];
        let raw_buf: &mut [u8] = unsafe {
            std::slice::from_raw_parts_mut(
                aligned_buf.as_mut_ptr().cast::<u8>(),
                aligned_buf.len() * 8,
            )
        };

        let mut name_scratch = String::with_capacity(128);
        let mut entries_scanned = 0u64;
        let mut dirs_scanned = 0u64;

        loop {
            let mut bytes_returned: u32 = 0;
            let ok = unsafe {
                DeviceIoControl(
                    handle.0,
                    FSCTL_ENUM_USN_DATA,
                    (&raw const enum_data).cast::<c_void>(),
                    std::mem::size_of::<MFT_ENUM_DATA_V0>() as u32,
                    raw_buf.as_mut_ptr().cast::<c_void>(),
                    raw_buf.len() as u32,
                    &raw mut bytes_returned,
                    std::ptr::null_mut(),
                )
            };

            if ok == 0 {
                let code = unsafe { GetLastError() };
                if code == ERROR_HANDLE_EOF {
                    break;
                }
                if code == ERROR_ACCESS_DENIED {
                    return Err(FfError::AccessDenied {
                        target: device_path,
                    });
                }
                return Err(FfError::Io(std::io::Error::from_raw_os_error(code as i32)));
            }

            let valid_len = bytes_returned as usize;
            if valid_len <= 8 {
                break;
            }

            let Some(res) =
                parse_usn_enum_buffer(&raw_buf[..valid_len], vol_id, sink, &mut name_scratch)
            else {
                break;
            };

            entries_scanned += res.records_parsed;
            dirs_scanned += res.dirs_parsed;
            enum_data.StartFileReferenceNumber = res.next_start_frn;
        }

        Ok(ScanStats {
            entries_scanned,
            dirs_scanned,
            elapsed_ms: start.elapsed().as_millis() as u64,
            backend: "NtfsMftScanner",
            usn_journal_id,
            next_usn,
        })
    }
}

fn query_usn_journal(handle: HANDLE) -> (Option<u64>, Option<i64>) {
    let mut journal: USN_JOURNAL_DATA_V0 = unsafe { std::mem::zeroed() };
    let mut bytes_returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_QUERY_USN_JOURNAL,
            std::ptr::null(),
            0,
            (&raw mut journal).cast::<c_void>(),
            std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
            &raw mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        (Some(journal.UsnJournalID), Some(journal.NextUsn))
    } else {
        (None, None)
    }
}
