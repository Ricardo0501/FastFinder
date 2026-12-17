//! Real-time macOS subtree watcher powered by Apple `FSEvents`.

use crate::{VolumeWatcher, WatcherHandle};
use ff_core::{EntryFlags, FfError, FfResult, FsEvent, VolumeId};
use notify::event::{ModifyKind, RenameMode};
use notify::{Config, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::UNIX_EPOCH;

/// Real-time macOS filesystem watcher backed by `FSEvents`.
#[derive(Clone, Debug)]
pub struct MacosFsEventsWatcher {
    pub root: PathBuf,
    pub volume_id: VolumeId,
}

impl MacosFsEventsWatcher {
    pub fn new(root: impl Into<PathBuf>, volume_id: VolumeId) -> Self {
        Self {
            root: root.into(),
            volume_id,
        }
    }
}

struct FsEventsHandle {
    _watcher: Option<RecommendedWatcher>,
}

impl WatcherHandle for FsEventsHandle {
    fn stop(&mut self) {
        self._watcher.take();
    }
}

impl VolumeWatcher for MacosFsEventsWatcher {
    fn start(&self, tx: Sender<Vec<FsEvent>>) -> FfResult<Box<dyn WatcherHandle>> {
        let vol_id = self.volume_id;
        let mut watcher = RecommendedWatcher::new(
            move |res: notify::Result<notify::Event>| {
                let Ok(ev) = res else {
                    return;
                };
                let mapped = translate_event(vol_id, ev);
                if !mapped.is_empty() {
                    let _ = tx.send(mapped);
                }
            },
            Config::default(),
        )
        .map_err(|e| FfError::Platform(format!("FSEvents init error: {e}")))?;

        watcher
            .watch(&self.root, RecursiveMode::Recursive)
            .map_err(|e| FfError::Platform(format!("FSEvents watch error: {e}")))?;

        Ok(Box::new(FsEventsHandle {
            _watcher: Some(watcher),
        }))
    }
}

fn translate_event(volume_id: VolumeId, ev: notify::Event) -> Vec<FsEvent> {
    let mut out = Vec::new();
    match ev.kind {
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if ev.paths.len() >= 2 => {
            let old_path = ev.paths[0].to_string_lossy().into_owned();
            let new_path = &ev.paths[1];
            let (is_dir, flags, size, mtime_secs) = inspect_meta(new_path);
            out.push(FsEvent::Renamed {
                volume_id,
                old_path,
                new_path: new_path.to_string_lossy().into_owned(),
                is_dir,
                flags,
                size,
                mtime_secs,
                next_usn: None,
            });
        }
        EventKind::Remove(_) => {
            for p in ev.paths {
                out.push(FsEvent::Remove {
                    volume_id,
                    path: p.to_string_lossy().into_owned(),
                    is_dir: false,
                    next_usn: None,
                });
            }
        }
        EventKind::Create(_) | EventKind::Modify(_) => {
            for p in ev.paths {
                if !p.exists() {
                    out.push(FsEvent::Remove {
                        volume_id,
                        path: p.to_string_lossy().into_owned(),
                        is_dir: false,
                        next_usn: None,
                    });
                } else {
                    let (is_dir, flags, size, mtime_secs) = inspect_meta(&p);
                    out.push(FsEvent::Upsert {
                        volume_id,
                        path: p.to_string_lossy().into_owned(),
                        is_dir,
                        flags,
                        size,
                        mtime_secs,
                        next_usn: None,
                    });
                }
            }
        }
        _ => {}
    }
    out
}

fn inspect_meta(path: &Path) -> (bool, EntryFlags, u64, i64) {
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
    fn watches_real_macos_fsevents() {
        let dir = std::env::temp_dir().join(format!("ff_mac_watch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create watch dir");

        let watcher = MacosFsEventsWatcher::new(&dir, 0);
        let (tx, rx) = mpsc::channel();
        let mut handle = watcher.start(tx).expect("start FSEvents watcher");

        std::thread::sleep(Duration::from_millis(100));
        let f = dir.join("fsevent_test.txt");
        std::fs::write(&f, b"macos").expect("write test file");

        let deadline = Instant::now() + Duration::from_secs(4);
        let mut saw_file = false;
        while Instant::now() < deadline {
            if let Ok(batch) = rx.recv_timeout(Duration::from_millis(100)) {
                if batch
                    .iter()
                    .any(|e| matches!(e, FsEvent::Upsert { path, .. } if path.ends_with("fsevent_test.txt")))
                {
                    saw_file = true;
                    break;
                }
            }
        }

        handle.stop();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(saw_file, "expected FSEvents Upsert for fsevent_test.txt");
    }
}
