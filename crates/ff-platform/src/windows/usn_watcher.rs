//! Real-time NTFS USN Journal watcher (`FSCTL_READ_USN_JOURNAL`) for Windows.

use crate::ntfs_parser::{
    parse_usn_journal_buffer, USN_REASON_FILE_CREATE, USN_REASON_FILE_DELETE,
    USN_REASON_RENAME_NEW_NAME, USN_REASON_RENAME_OLD_NAME,
};
use crate::{VolumeWatcher, WatcherHandle};
use ff_core::{FfError, FfResult, FsEvent, VolumeId};
use rustc_hash::FxHashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_JOURNAL_ENTRY_DELETED,
    ERROR_JOURNAL_NOT_ACTIVE, ERROR_OPERATION_ABORTED, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileIdType, GetFinalPathNameByHandleW, OpenFileById, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_NAME_NORMALIZED, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{FSCTL_READ_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0};
use windows_sys::Win32::System::IO::{CancelIoEx, DeviceIoControl};

const USN_BUFFER_BYTES: usize = 64 * 1024;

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

/// Watches an NTFS volume incrementally from `(usn_journal_id, start_usn)`.
#[derive(Clone, Debug)]
pub struct NtfsUsnWatcher {
    pub drive_letter: char,
    pub volume_id: VolumeId,
    pub usn_journal_id: u64,
    pub start_usn: i64,
}

impl NtfsUsnWatcher {
    pub fn new(
        drive_letter: char,
        volume_id: VolumeId,
        usn_journal_id: u64,
        start_usn: i64,
    ) -> Self {
        Self {
            drive_letter: drive_letter.to_ascii_uppercase(),
            volume_id,
            usn_journal_id,
            start_usn,
        }
    }
}

struct UsnWatcherHandle {
    raw_handle: usize,
    stopped: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WatcherHandle for UsnWatcherHandle {
    fn stop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        let handle = self.raw_handle as HANDLE;
        for _ in 0..20 {
            if self.finished.load(Ordering::SeqCst) {
                break;
            }
            unsafe {
                CancelIoEx(handle, std::ptr::null());
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for UsnWatcherHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

impl VolumeWatcher for NtfsUsnWatcher {
    fn start(&self, tx: Sender<Vec<FsEvent>>) -> FfResult<Box<dyn WatcherHandle>> {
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

        let raw_handle = handle as usize;
        let stopped = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));

        let stopped_bg = Arc::clone(&stopped);
        let finished_bg = Arc::clone(&finished);
        let drive = self.drive_letter;
        let vol_id = self.volume_id;
        let journal_id = self.usn_journal_id;
        let start_usn = self.start_usn;

        let thread = std::thread::Builder::new()
            .name(format!("ff-usn-watcher-{drive}"))
            .spawn(move || {
                let safe = SafeHandle(raw_handle as HANDLE);
                run_usn_loop(
                    safe.0,
                    drive,
                    vol_id,
                    journal_id,
                    start_usn,
                    &tx,
                    &stopped_bg,
                );
                finished_bg.store(true, Ordering::SeqCst);
            })?;

        Ok(Box::new(UsnWatcherHandle {
            raw_handle,
            stopped,
            finished,
            thread: Some(thread),
        }))
    }
}

fn run_usn_loop(
    vol_handle: HANDLE,
    drive: char,
    volume_id: VolumeId,
    usn_journal_id: u64,
    mut next_usn: i64,
    tx: &Sender<Vec<FsEvent>>,
    stopped: &AtomicBool,
) {
    let mut aligned = vec![0u64; USN_BUFFER_BYTES / 8];
    let raw_buf: &mut [u8] = unsafe {
        std::slice::from_raw_parts_mut(aligned.as_mut_ptr().cast::<u8>(), aligned.len() * 8)
    };
    let mut rename_old_names: FxHashMap<u64, String> = FxHashMap::default();

    while !stopped.load(Ordering::SeqCst) {
        let mut read_data = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: next_usn,
            ReasonMask: USN_REASON_FILE_CREATE
                | USN_REASON_FILE_DELETE
                | USN_REASON_RENAME_OLD_NAME
                | USN_REASON_RENAME_NEW_NAME,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 1,
            UsnJournalID: usn_journal_id,
        };

        let mut bytes_returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                vol_handle,
                FSCTL_READ_USN_JOURNAL,
                (&raw mut read_data).cast::<c_void>(),
                std::mem::size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                raw_buf.as_mut_ptr().cast::<c_void>(),
                raw_buf.len() as u32,
                &raw mut bytes_returned,
                std::ptr::null_mut(),
            )
        };

        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_OPERATION_ABORTED || stopped.load(Ordering::SeqCst) {
                break;
            }
            if code == ERROR_JOURNAL_ENTRY_DELETED || code == ERROR_JOURNAL_NOT_ACTIVE {
                let _ = tx.send(vec![FsEvent::RescanRequired {
                    volume_id,
                    reason: format!("USN journal wrapped or inactive on {drive}: (code {code})"),
                }]);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        }

        let valid = bytes_returned as usize;
        let Some((new_next_usn, records)) = parse_usn_journal_buffer(&raw_buf[..valid]) else {
            continue;
        };
        next_usn = new_next_usn;

        if records.is_empty() {
            continue;
        }

        let mut events = Vec::with_capacity(records.len());
        for rec in records {
            let is_dir = rec.flags.is_dir();
            if (rec.reason & USN_REASON_RENAME_OLD_NAME) != 0 {
                let old_path = resolve_parent_path(vol_handle, drive, rec.parent_frn)
                    .map(|p| format!("{p}\\{}", rec.name))
                    .unwrap_or_else(|| format!("{drive}:\\{}", rec.name));
                rename_old_names.insert(rec.frn, old_path);
                continue;
            }

            if (rec.reason & USN_REASON_RENAME_NEW_NAME) != 0 {
                let new_path = resolve_frn_path(vol_handle, rec.frn)
                    .or_else(|| {
                        resolve_parent_path(vol_handle, drive, rec.parent_frn)
                            .map(|p| format!("{p}\\{}", rec.name))
                    })
                    .unwrap_or_else(|| format!("{drive}:\\{}", rec.name));

                if let Some(old_path) = rename_old_names.remove(&rec.frn) {
                    events.push(FsEvent::Renamed {
                        volume_id,
                        old_path,
                        new_path,
                        is_dir,
                        flags: rec.flags,
                        size: 0,
                        mtime_secs: 0,
                        next_usn: Some(rec.usn),
                    });
                } else {
                    events.push(FsEvent::Upsert {
                        volume_id,
                        path: new_path,
                        is_dir,
                        flags: rec.flags,
                        size: 0,
                        mtime_secs: 0,
                        next_usn: Some(rec.usn),
                    });
                }
                continue;
            }

            if (rec.reason & USN_REASON_FILE_DELETE) != 0 {
                let del_path = resolve_parent_path(vol_handle, drive, rec.parent_frn)
                    .map(|p| format!("{p}\\{}", rec.name))
                    .unwrap_or_else(|| format!("{drive}:\\{}", rec.name));
                events.push(FsEvent::Remove {
                    volume_id,
                    path: del_path,
                    is_dir,
                    next_usn: Some(rec.usn),
                });
                continue;
            }

            if (rec.reason & USN_REASON_FILE_CREATE) != 0 {
                let path = resolve_frn_path(vol_handle, rec.frn)
                    .or_else(|| {
                        resolve_parent_path(vol_handle, drive, rec.parent_frn)
                            .map(|p| format!("{p}\\{}", rec.name))
                    })
                    .unwrap_or_else(|| format!("{drive}:\\{}", rec.name));
                events.push(FsEvent::Upsert {
                    volume_id,
                    path,
                    is_dir,
                    flags: rec.flags,
                    size: 0,
                    mtime_secs: 0,
                    next_usn: Some(rec.usn),
                });
            }
        }

        if !events.is_empty() && tx.send(events).is_err() {
            break;
        }
    }
}

fn resolve_parent_path(vol_handle: HANDLE, drive: char, parent_frn: u64) -> Option<String> {
    if parent_frn == 5 {
        return Some(format!("{drive}:"));
    }
    resolve_frn_path(vol_handle, parent_frn)
}

fn resolve_frn_path(vol_handle: HANDLE, frn: u64) -> Option<String> {
    let mut desc = FILE_ID_DESCRIPTOR {
        dwSize: std::mem::size_of::<FILE_ID_DESCRIPTOR>() as u32,
        Type: FileIdType,
        Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: frn as i64 },
    };
    let file_handle = unsafe {
        OpenFileById(
            vol_handle,
            &raw mut desc,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            FILE_FLAG_BACKUP_SEMANTICS,
        )
    };
    if file_handle == INVALID_HANDLE_VALUE || file_handle.is_null() {
        return None;
    }
    let _guard = SafeHandle(file_handle);
    let mut buf = vec![0u16; 512];
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file_handle,
            buf.as_mut_ptr(),
            buf.len() as u32,
            FILE_NAME_NORMALIZED,
        )
    };
    if len == 0 || len as usize >= buf.len() {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..len as usize]);
    Some(s.strip_prefix("\\\\?\\").unwrap_or(&s).to_string())
}
