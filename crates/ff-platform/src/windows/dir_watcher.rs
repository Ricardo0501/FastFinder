//! Unprivileged real-time Windows directory watcher using `ReadDirectoryChangesW`
//! with clean `CancelIoEx` shutdown.

use crate::{VolumeWatcher, WatcherHandle};
use ff_core::{EntryFlags, FfError, FfResult, FsEvent, VolumeId};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::UNIX_EPOCH;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_OPERATION_ABORTED, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED,
    FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::CancelIoEx;

const WATCH_BUFFER_BYTES: usize = 64 * 1024;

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

/// Real-time subtree watcher backed by Win32 `ReadDirectoryChangesW`.
#[derive(Clone, Debug)]
pub struct WindowsDirWatcher {
    pub root: PathBuf,
    pub volume_id: VolumeId,
}

impl WindowsDirWatcher {
    /// Creates a new directory watcher rooted at `root`.
    pub fn new(root: impl Into<PathBuf>, volume_id: VolumeId) -> Self {
        Self {
            root: root.into(),
            volume_id,
        }
    }
}

struct DirWatcherHandle {
    raw_handle: usize,
    stopped: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WatcherHandle for DirWatcherHandle {
    fn stop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        let handle = self.raw_handle as HANDLE;
        // Retry CancelIoEx briefly in case worker thread is entering ReadDirectoryChangesW.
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

impl Drop for DirWatcherHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

impl VolumeWatcher for WindowsDirWatcher {
    fn start(&self, tx: Sender<Vec<FsEvent>>) -> FfResult<Box<dyn WatcherHandle>> {
        let root_str = self.root.to_string_lossy();
        let root_wide: Vec<u16> = root_str.encode_utf16().chain(std::iter::once(0)).collect();

        let handle = unsafe {
            CreateFileW(
                root_wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };

        if handle == INVALID_HANDLE_VALUE {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                return Err(FfError::AccessDenied {
                    target: root_str.into_owned(),
                });
            }
            return Err(FfError::Io(err));
        }

        let raw_handle = handle as usize;
        let stopped = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));

        let stopped_bg = Arc::clone(&stopped);
        let finished_bg = Arc::clone(&finished);
        let root_bg = self.root.clone();
        let vol_id = self.volume_id;

        let thread = std::thread::Builder::new()
            .name("ff-dir-watcher".to_string())
            .spawn(move || {
                let safe = SafeHandle(raw_handle as HANDLE);
                run_watch_loop(safe.0, &root_bg, vol_id, &tx, &stopped_bg);
                finished_bg.store(true, Ordering::SeqCst);
            })?;

        Ok(Box::new(DirWatcherHandle {
            raw_handle,
            stopped,
            finished,
            thread: Some(thread),
        }))
    }
}

fn run_watch_loop(
    handle: HANDLE,
    root: &Path,
    volume_id: VolumeId,
    tx: &Sender<Vec<FsEvent>>,
    stopped: &AtomicBool,
) {
    let mut aligned = vec![0u32; WATCH_BUFFER_BYTES / 4];
    let raw_buf: &mut [u8] = unsafe {
        std::slice::from_raw_parts_mut(aligned.as_mut_ptr().cast::<u8>(), aligned.len() * 4)
    };
    let notify_filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_LAST_WRITE;

    while !stopped.load(Ordering::SeqCst) {
        let mut bytes_returned: u32 = 0;
        let ok = unsafe {
            ReadDirectoryChangesW(
                handle,
                raw_buf.as_mut_ptr().cast::<c_void>(),
                raw_buf.len() as u32,
                1,
                notify_filter,
                &raw mut bytes_returned,
                std::ptr::null_mut(),
                None,
            )
        };

        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_OPERATION_ABORTED || stopped.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        }

        let valid = bytes_returned as usize;
        if valid == 0 {
            continue;
        }

        let events = parse_notify_buffer(&raw_buf[..valid], root, volume_id);
        if !events.is_empty() && tx.send(events).is_err() {
            break;
        }
    }
}

fn parse_notify_buffer(buf: &[u8], root: &Path, volume_id: VolumeId) -> Vec<FsEvent> {
    let mut events = Vec::new();
    let mut offset = 0usize;
    let mut pending_rename_old: Option<String> = None;

    while offset + 12 <= buf.len() {
        let next_off = read_u32_le(buf, offset).unwrap_or(0) as usize;
        let action = read_u32_le(buf, offset + 4).unwrap_or(0);
        let name_bytes_len = read_u32_le(buf, offset + 8).unwrap_or(0) as usize;

        let name_start = offset + 12;
        let name_end = name_start.saturating_add(name_bytes_len);
        if name_end <= buf.len() {
            let rel = decode_utf16(&buf[name_start..name_end]);
            let full_path = root.join(&rel);
            let full_str = full_path.to_string_lossy().into_owned();

            match action {
                FILE_ACTION_ADDED | FILE_ACTION_MODIFIED => {
                    if let Some(old_path) = pending_rename_old.take() {
                        events.push(FsEvent::Remove {
                            volume_id,
                            path: old_path,
                            is_dir: false,
                            next_usn: None,
                        });
                    }
                    let (is_dir, flags, size, mtime_secs) = inspect_path_meta(&full_path);
                    events.push(FsEvent::Upsert {
                        volume_id,
                        path: full_str,
                        is_dir,
                        flags,
                        size,
                        mtime_secs,
                        next_usn: None,
                    });
                }
                FILE_ACTION_REMOVED => {
                    if let Some(old_path) = pending_rename_old.take() {
                        events.push(FsEvent::Remove {
                            volume_id,
                            path: old_path,
                            is_dir: false,
                            next_usn: None,
                        });
                    }
                    events.push(FsEvent::Remove {
                        volume_id,
                        path: full_str,
                        is_dir: false,
                        next_usn: None,
                    });
                }
                FILE_ACTION_RENAMED_OLD_NAME => {
                    if let Some(prev_old) = pending_rename_old.replace(full_str) {
                        events.push(FsEvent::Remove {
                            volume_id,
                            path: prev_old,
                            is_dir: false,
                            next_usn: None,
                        });
                    }
                }
                FILE_ACTION_RENAMED_NEW_NAME => {
                    let (is_dir, flags, size, mtime_secs) = inspect_path_meta(&full_path);
                    if let Some(old_path) = pending_rename_old.take() {
                        events.push(FsEvent::Renamed {
                            volume_id,
                            old_path,
                            new_path: full_str,
                            is_dir,
                            flags,
                            size,
                            mtime_secs,
                            next_usn: None,
                        });
                    } else {
                        events.push(FsEvent::Upsert {
                            volume_id,
                            path: full_str,
                            is_dir,
                            flags,
                            size,
                            mtime_secs,
                            next_usn: None,
                        });
                    }
                }
                _ => {}
            }
        }

        if next_off == 0 {
            break;
        }
        offset = offset.saturating_add(next_off);
    }

    if let Some(unpaired_old) = pending_rename_old {
        events.push(FsEvent::Remove {
            volume_id,
            path: unpaired_old,
            is_dir: false,
            next_usn: None,
        });
    }

    events
}

fn inspect_path_meta(path: &Path) -> (bool, EntryFlags, u64, i64) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return (false, EntryFlags::NONE, 0, 0);
    };
    let is_symlink = meta.file_type().is_symlink();
    let is_dir = meta.is_dir() && !is_symlink;
    let size = if is_dir { 0 } else { meta.len() };
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut flags = EntryFlags::NONE;
    if is_dir {
        flags = flags.with(EntryFlags::IS_DIR);
    }
    if is_symlink {
        flags = flags.with(EntryFlags::IS_SYMLINK);
    }

    use std::os::windows::fs::MetadataExt;
    let attrs = meta.file_attributes();
    if (attrs & 0x2) != 0 {
        flags = flags.with(EntryFlags::IS_HIDDEN);
    }
    if (attrs & 0x4) != 0 {
        flags = flags.with(EntryFlags::IS_SYSTEM);
    }
    if (attrs & 0x1) != 0 {
        flags = flags.with(EntryFlags::IS_READONLY);
    }

    (is_dir, flags, size, mtime_secs)
}

fn decode_utf16(bytes: &[u8]) -> String {
    let (chunks, _) = bytes.as_chunks::<2>();
    let iter = chunks.iter().map(|&p| u16::from_le_bytes(p));
    char::decode_utf16(iter)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let s: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn watches_real_create_rename_delete_events() {
        let test_dir = std::env::temp_dir().join(format!("ff_dirwatch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&test_dir);
        std::fs::create_dir_all(&test_dir).expect("create temp watch dir");

        let watcher = WindowsDirWatcher::new(&test_dir, 0);
        let (tx, rx) = mpsc::channel();
        let mut handle = watcher.start(tx).expect("start dir watcher");

        std::thread::sleep(Duration::from_millis(50));

        let file_a = test_dir.join("hello.txt");
        let file_b = test_dir.join("renamed.txt");
        std::fs::write(&file_a, b"fastfinder").expect("write hello.txt");
        std::fs::rename(&file_a, &file_b).expect("rename hello.txt");
        std::fs::remove_file(&file_b).expect("delete renamed.txt");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut collected = Vec::new();
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(batch) => {
                    collected.extend(batch);
                    let saw_upsert = collected.iter().any(|e| match e {
                        FsEvent::Upsert { path, .. } => path.ends_with("hello.txt"),
                        _ => false,
                    });
                    let saw_rename = collected.iter().any(|e| match e {
                        FsEvent::Renamed {
                            old_path, new_path, ..
                        } => old_path.ends_with("hello.txt") && new_path.ends_with("renamed.txt"),
                        _ => false,
                    });
                    let saw_remove = collected.iter().any(|e| match e {
                        FsEvent::Remove { path, .. } => path.ends_with("renamed.txt"),
                        _ => false,
                    });
                    if saw_upsert && saw_rename && saw_remove {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            }
        }

        handle.stop();
        let _ = std::fs::remove_dir_all(&test_dir);

        assert!(
            collected
                .iter()
                .any(|e| matches!(e, FsEvent::Upsert { path, .. } if path.ends_with("hello.txt"))),
            "expected Upsert for hello.txt, got: {collected:?}"
        );
        assert!(
            collected.iter().any(|e| matches!(e, FsEvent::Renamed { old_path, new_path, .. } if old_path.ends_with("hello.txt") && new_path.ends_with("renamed.txt"))),
            "expected Renamed hello.txt -> renamed.txt, got: {collected:?}"
        );
        assert!(
            collected.iter().any(
                |e| matches!(e, FsEvent::Remove { path, .. } if path.ends_with("renamed.txt"))
            ),
            "expected Remove for renamed.txt, got: {collected:?}"
        );
    }
}
