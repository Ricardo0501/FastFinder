//! Real-time Linux subtree watcher using `inotify` (with `max_user_watches` guard)
//! and optional `fanotify` capability probe.

use crate::unix_common::{is_linux_excluded_path, parse_inotify_buffer};
use crate::{VolumeWatcher, WatcherHandle};
use ff_core::{EntryFlags, FfError, FfResult, FsEvent, VolumeId};
use rustc_hash::FxHashMap;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::UNIX_EPOCH;

const INOTIFY_BUF_BYTES: usize = 32 * 1024;

struct SafeFd(libc::c_int);

impl Drop for SafeFd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe {
                libc::close(self.0);
            }
        }
    }
}

/// Probes whether privileged `fanotify` (`FAN_CLASS_NOTIF`) is available in the current process.
pub fn is_fanotify_available() -> bool {
    const FAN_CLASS_NOTIF: libc::c_uint = 0x0;
    const FAN_CLOEXEC: libc::c_uint = 0x1;
    const FAN_NONBLOCK: libc::c_uint = 0x2;
    let fd = unsafe {
        libc::syscall(
            libc::SYS_fanotify_init,
            FAN_CLASS_NOTIF | FAN_CLOEXEC | FAN_NONBLOCK,
            libc::O_RDONLY,
        )
    };
    if fd >= 0 {
        unsafe {
            libc::close(fd as libc::c_int);
        }
        true
    } else {
        false
    }
}

/// Real-time Linux subtree watcher powered by `inotify_init1`.
#[derive(Clone, Debug)]
pub struct LinuxInotifyWatcher {
    pub root: PathBuf,
    pub volume_id: VolumeId,
}

impl LinuxInotifyWatcher {
    pub fn new(root: impl Into<PathBuf>, volume_id: VolumeId) -> Self {
        Self {
            root: root.into(),
            volume_id,
        }
    }
}

struct InotifyHandle {
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WatcherHandle for InotifyHandle {
    fn stop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for InotifyHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

impl VolumeWatcher for LinuxInotifyWatcher {
    fn start(&self, tx: Sender<Vec<FsEvent>>) -> FfResult<Box<dyn WatcherHandle>> {
        let raw_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw_fd < 0 {
            return Err(FfError::Io(std::io::Error::last_os_error()));
        }
        let inotify_fd = SafeFd(raw_fd);

        let max_watches = read_watch_cap();
        let mut wd_to_path: FxHashMap<i32, PathBuf> = FxHashMap::default();
        register_tree_watches(inotify_fd.0, &self.root, max_watches, &mut wd_to_path);

        let stopped = Arc::new(AtomicBool::new(false));
        let stopped_bg = Arc::clone(&stopped);
        let vol_id = self.volume_id;

        let thread = std::thread::Builder::new()
            .name("ff-linux-inotify".into())
            .spawn(move || {
                run_inotify_loop(
                    inotify_fd,
                    wd_to_path,
                    max_watches,
                    vol_id,
                    &tx,
                    &stopped_bg,
                );
            })?;

        Ok(Box::new(InotifyHandle {
            stopped,
            thread: Some(thread),
        }))
    }
}

fn read_watch_cap() -> usize {
    let sys_limit = std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches")
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(8192);
    (sys_limit / 4).clamp(256, 16_384)
}

fn register_tree_watches(
    fd: libc::c_int,
    dir: &Path,
    cap: usize,
    wd_to_path: &mut FxHashMap<i32, PathBuf>,
) {
    if wd_to_path.len() >= cap {
        return;
    }
    let dir_str = dir.to_string_lossy();
    if is_linux_excluded_path(&dir_str) {
        return;
    }
    let Ok(c_path) = CString::new(dir.as_os_str().as_bytes()) else {
        return;
    };
    let mask = libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_MODIFY
        | libc::IN_MOVED_FROM
        | libc::IN_MOVED_TO
        | libc::IN_DELETE_SELF;
    let wd = unsafe { libc::inotify_add_watch(fd, c_path.as_ptr(), mask) };
    if wd < 0 {
        return;
    }
    wd_to_path.insert(wd, dir.to_path_buf());

    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if wd_to_path.len() >= cap {
            break;
        }
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() && !ft.is_symlink() {
                register_tree_watches(fd, &entry.path(), cap, wd_to_path);
            }
        }
    }
}

fn run_inotify_loop(
    inotify_fd: SafeFd,
    mut wd_to_path: FxHashMap<i32, PathBuf>,
    cap: usize,
    volume_id: VolumeId,
    tx: &Sender<Vec<FsEvent>>,
    stopped: &AtomicBool,
) {
    let mut buf = vec![0u8; INOTIFY_BUF_BYTES];
    let mut moved_from: FxHashMap<u32, (String, bool)> = FxHashMap::default();

    while !stopped.load(Ordering::SeqCst) {
        let mut pfd = libc::pollfd {
            fd: inotify_fd.0,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, 100) };
        if ready <= 0 {
            // Flush any unmatched IN_MOVED_FROM after a poll cycle as Remove.
            if !moved_from.is_empty() {
                let removals: Vec<FsEvent> = moved_from
                    .drain()
                    .map(|(_, (path, is_dir))| FsEvent::Remove {
                        volume_id,
                        path,
                        is_dir,
                        next_usn: None,
                    })
                    .collect();
                if tx.send(removals).is_err() {
                    break;
                }
            }
            continue;
        }

        let n = unsafe { libc::read(inotify_fd.0, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            continue;
        }

        let records = parse_inotify_buffer(&buf[..n as usize]);
        let mut events = Vec::with_capacity(records.len());

        for rec in records {
            let Some(parent_dir) = wd_to_path.get(&rec.wd).cloned() else {
                continue;
            };
            let full_path = if rec.name.is_empty() {
                parent_dir.clone()
            } else {
                parent_dir.join(&rec.name)
            };
            let full_str = full_path.to_string_lossy().into_owned();
            let is_dir = (rec.mask & libc::IN_ISDIR) != 0;

            if (rec.mask & libc::IN_MOVED_FROM) != 0 {
                moved_from.insert(rec.cookie, (full_str, is_dir));
                continue;
            }

            if (rec.mask & libc::IN_MOVED_TO) != 0 {
                let (actual_dir, flags, size, mtime_secs) = inspect_meta(&full_path, is_dir);
                if actual_dir {
                    register_tree_watches(inotify_fd.0, &full_path, cap, &mut wd_to_path);
                }
                if let Some((old_path, _)) = moved_from.remove(&rec.cookie) {
                    events.push(FsEvent::Renamed {
                        volume_id,
                        old_path,
                        new_path: full_str,
                        is_dir: actual_dir,
                        flags,
                        size,
                        mtime_secs,
                        next_usn: None,
                    });
                } else {
                    events.push(FsEvent::Upsert {
                        volume_id,
                        path: full_str,
                        is_dir: actual_dir,
                        flags,
                        size,
                        mtime_secs,
                        next_usn: None,
                    });
                }
                continue;
            }

            if (rec.mask & (libc::IN_DELETE | libc::IN_DELETE_SELF)) != 0 {
                if (rec.mask & libc::IN_DELETE_SELF) != 0 {
                    wd_to_path.remove(&rec.wd);
                }
                events.push(FsEvent::Remove {
                    volume_id,
                    path: full_str,
                    is_dir,
                    next_usn: None,
                });
                continue;
            }

            if (rec.mask & (libc::IN_CREATE | libc::IN_MODIFY)) != 0 {
                let (actual_dir, flags, size, mtime_secs) = inspect_meta(&full_path, is_dir);
                if actual_dir && (rec.mask & libc::IN_CREATE) != 0 {
                    register_tree_watches(inotify_fd.0, &full_path, cap, &mut wd_to_path);
                }
                events.push(FsEvent::Upsert {
                    volume_id,
                    path: full_str,
                    is_dir: actual_dir,
                    flags,
                    size,
                    mtime_secs,
                    next_usn: None,
                });
            }
        }

        if !events.is_empty() && tx.send(events).is_err() {
            break;
        }
    }
}

fn inspect_meta(path: &Path, hint_dir: bool) -> (bool, EntryFlags, u64, i64) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        let flags = if hint_dir {
            EntryFlags::NONE.with(EntryFlags::IS_DIR)
        } else {
            EntryFlags::NONE
        };
        return (hint_dir, flags, 0, 0);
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
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|s| s.starts_with('.'))
    {
        flags = flags.with(EntryFlags::IS_HIDDEN);
    }
    (is_dir, flags, size, mtime_secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn watches_real_linux_create_rename_delete() {
        let dir = std::env::temp_dir().join(format!("ff_linux_watch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create watch dir");

        let watcher = LinuxInotifyWatcher::new(&dir, 0);
        let (tx, rx) = mpsc::channel();
        let mut handle = watcher.start(tx).expect("start inotify watcher");

        let f1 = dir.join("alpha.txt");
        let f2 = dir.join("beta.txt");
        std::fs::write(&f1, b"linux").expect("write alpha");
        std::fs::rename(&f1, &f2).expect("rename alpha->beta");
        std::fs::remove_file(&f2).expect("delete beta");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut collected = Vec::new();
        while Instant::now() < deadline {
            if let Ok(batch) = rx.recv_timeout(Duration::from_millis(100)) {
                collected.extend(batch);
                let has_create = collected.iter().any(
                    |e| matches!(e, FsEvent::Upsert { path, .. } if path.ends_with("alpha.txt")),
                );
                let has_rename = collected.iter().any(|e| {
                    matches!(e, FsEvent::Renamed { old_path, new_path, .. } if old_path.ends_with("alpha.txt") && new_path.ends_with("beta.txt"))
                });
                let has_del = collected.iter().any(
                    |e| matches!(e, FsEvent::Remove { path, .. } if path.ends_with("beta.txt")),
                );
                if has_create && has_rename && has_del {
                    break;
                }
            }
        }

        handle.stop();
        let _ = std::fs::remove_dir_all(&dir);

        assert!(
            collected
                .iter()
                .any(|e| matches!(e, FsEvent::Upsert { path, .. } if path.ends_with("alpha.txt"))),
            "missing Upsert in {collected:?}"
        );
        assert!(
            collected.iter().any(|e| matches!(e, FsEvent::Renamed { old_path, new_path, .. } if old_path.ends_with("alpha.txt") && new_path.ends_with("beta.txt"))),
            "missing Renamed in {collected:?}"
        );
        assert!(
            collected
                .iter()
                .any(|e| matches!(e, FsEvent::Remove { path, .. } if path.ends_with("beta.txt"))),
            "missing Remove in {collected:?}"
        );
    }
}
