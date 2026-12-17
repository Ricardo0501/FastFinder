//! Runtime index state, snapshot bootstrap, and background watcher lifecycle.

use arc_swap::ArcSwap;
use ff_core::{FfError, FsEvent};
use ff_index::{FileIndex, IndexBuilder, LiveIndex};
#[cfg(target_os = "windows")]
use ff_platform::VolumeScanner;
use ff_platform::{create_directory_watcher, scan_directory_native, VolumeWatcher, WatcherHandle};
use ff_search::FrecencyStore;
use ff_service::{ServiceClient, DEFAULT_ENDPOINT};
use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Clone, Debug, Serialize)]
pub struct IndexStatusDto {
    pub total_entries: usize,
    pub directories: usize,
    pub files: usize,
    pub memory_bytes: usize,
    pub delta_count: u64,
    pub backend: String,
    pub root_path: String,
    pub indexing: bool,
    pub is_mmap: bool,
    pub is_remote_service: bool,
    pub error: Option<String>,
}

struct RuntimeMeta {
    backend: String,
    root_path: String,
    error: Option<String>,
}

pub struct AppState {
    pub live: ArcSwap<LiveIndex>,
    pub cancel_gen: Arc<AtomicU64>,
    pub indexing: Arc<AtomicBool>,
    pub remote_endpoint: Mutex<Option<String>>,
    meta: Mutex<RuntimeMeta>,
    watcher_stop: Mutex<Option<Box<dyn WatcherHandle>>>,
    pub snapshot_path: PathBuf,
    pub frecency: RwLock<FrecencyStore>,
    pub frecency_path: PathBuf,
}

impl AppState {
    pub fn new() -> Self {
        let empty = IndexBuilder::new().finish();
        let default_root = default_scan_root();
        let snapshot_path = default_snapshot_path();
        let frecency_path = snapshot_path.with_file_name("frecency.json");
        let frecency = FrecencyStore::load_from_file(&frecency_path);

        Self {
            live: ArcSwap::from_pointee(LiveIndex::new(empty)),
            cancel_gen: Arc::new(AtomicU64::new(0)),
            indexing: Arc::new(AtomicBool::new(true)),
            remote_endpoint: Mutex::new(None),
            meta: Mutex::new(RuntimeMeta {
                backend: "Iniciando...".into(),
                root_path: default_root.to_string_lossy().into_owned(),
                error: None,
            }),
            watcher_stop: Mutex::new(None),
            snapshot_path,
            frecency: RwLock::new(frecency),
            frecency_path,
        }
    }

    pub fn record_file_open(&self, path: &str) {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let snapshot_clone = {
            let mut guard = self.frecency.write();
            guard.record_open(path, now_secs);
            guard.clone()
        };
        let save_path = self.frecency_path.clone();
        let _ = std::thread::Builder::new()
            .name("ff-frecency-save".into())
            .spawn(move || {
                let _ = snapshot_clone.save_to_file(&save_path);
            });
    }

    pub fn status_dto(&self) -> IndexStatusDto {
        if let Some(ref ep) = *self.remote_endpoint.lock() {
            if let Ok(mut client) = ServiceClient::connect(ep) {
                if let Ok(st) = client.status() {
                    let meta = self.meta.lock();
                    return IndexStatusDto {
                        total_entries: st.total_entries,
                        directories: 0,
                        files: st.total_entries,
                        memory_bytes: st.memory_bytes,
                        delta_count: st.delta_count,
                        backend: st.backend,
                        root_path: meta.root_path.clone(),
                        indexing: false,
                        is_mmap: st.is_mmap,
                        is_remote_service: true,
                        error: None,
                    };
                }
            }
        }

        let live_arc = self.live.load_full();
        let snap = live_arc.snapshot();
        let stats = snap.base.stats();
        let meta = self.meta.lock();

        IndexStatusDto {
            total_entries: stats
                .total_entries
                .saturating_sub(snap.tombstones.len())
                .saturating_add(snap.overlay.len()),
            directories: stats.directories,
            files: stats.files,
            memory_bytes: snap.base.memory_usage_bytes() + snap.overlay.memory_usage_bytes(),
            delta_count: snap.delta_count,
            backend: meta.backend.clone(),
            root_path: meta.root_path.clone(),
            indexing: self.indexing.load(Ordering::Relaxed),
            is_mmap: snap.base.is_mmap(),
            is_remote_service: false,
            error: meta.error.clone(),
        }
    }

    pub fn set_meta(
        &self,
        backend: impl Into<String>,
        root_path: impl Into<String>,
        error: Option<String>,
    ) {
        let mut meta = self.meta.lock();
        meta.backend = backend.into();
        meta.root_path = root_path.into();
        meta.error = error;
    }

    pub fn replace_watcher(&self, handle: Option<Box<dyn WatcherHandle>>) {
        let prev = {
            let mut guard = self.watcher_stop.lock();
            std::mem::replace(&mut *guard, handle)
        };
        if let Some(mut old) = prev {
            old.stop();
        }
    }

    pub fn emit_status(&self, app: &AppHandle) {
        let _ = app.emit("ff://index-status", self.status_dto());
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

pub fn bootstrap_index(app: AppHandle, state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("ff-desktop-bootstrap".into())
        .spawn(move || {
            // 1. Prefer live background `ff-service` if already running.
            if let Ok(mut client) = ServiceClient::connect(DEFAULT_ENDPOINT) {
                if client.ping().is_ok() {
                    *state.remote_endpoint.lock() = Some(DEFAULT_ENDPOINT.to_string());
                    state.set_meta("ff-service (Named Pipe)", "Servicio del sistema", None);
                    state.indexing.store(false, Ordering::SeqCst);
                    state.emit_status(&app);
                    return;
                }
            }

            // 2. Fast cold start from verified mmap snapshot if present.
            if state.snapshot_path.exists() {
                if let Ok(mapped) = FileIndex::load_mmap(&state.snapshot_path, true) {
                    let root = mapped
                        .volumes()
                        .first()
                        .map(|v| v.root_path.clone())
                        .unwrap_or_else(|| default_scan_root().to_string_lossy().into_owned());
                    let live = Arc::new(LiveIndex::new(mapped));
                    state.live.store(Arc::clone(&live));
                    state.set_meta("mmap + BLAKE3 (Portable)", &root, None);
                    state.indexing.store(false, Ordering::SeqCst);
                    start_folder_watcher(&app, &state, Path::new(&root), live);
                    state.emit_status(&app);
                    return;
                }
            }

            // 3. First run: scan user profile directory cleanly without UAC.
            let root = default_scan_root();
            run_scan_and_watch(&app, &state, Some(root), None);
        })
        .ok();
}

pub fn trigger_rescan(
    app: AppHandle,
    state: Arc<AppState>,
    path: Option<PathBuf>,
    drive: Option<char>,
) {
    state.indexing.store(true, Ordering::SeqCst);
    *state.remote_endpoint.lock() = None;
    state.replace_watcher(None);
    state.emit_status(&app);

    let _ = std::thread::Builder::new()
        .name("ff-desktop-rescan".into())
        .spawn(move || {
            run_scan_and_watch(&app, &state, path, drive);
        });
}

fn run_scan_and_watch(
    app: &AppHandle,
    state: &Arc<AppState>,
    opt_path: Option<PathBuf>,
    opt_drive: Option<char>,
) {
    let mut builder = IndexBuilder::new();
    #[allow(unused_mut)]
    let mut backend_label = "ParallelWalker + LiveWatcher".to_string();
    #[allow(unused_mut)]
    let mut note: Option<String> = None;
    #[allow(unused_mut)]
    let mut usn_cursor: Option<(char, u64, i64)> = None;
    let mut effective_root: PathBuf;

    let scan_ok: Result<(), FfError> = match (opt_drive, opt_path) {
        #[cfg(target_os = "windows")]
        (Some(letter), fallback_path) => {
            let upper = letter.to_ascii_uppercase();
            effective_root = PathBuf::from(format!("{upper}:\\"));
            let mft = ff_platform::windows::ntfs_mft::NtfsMftScanner::new(upper);
            match mft.scan(&mut builder) {
                Ok(stats) => {
                    backend_label = "NTFS $MFT + USN Journal".into();
                    if let (Some(jid), Some(nusn)) = (stats.usn_journal_id, stats.next_usn) {
                        usn_cursor = Some((upper, jid, nusn));
                    }
                    Ok(())
                }
                Err(FfError::AccessDenied { .. }) => {
                    let target =
                        fallback_path.unwrap_or_else(|| PathBuf::from(format!("{upper}:\\")));
                    effective_root = target.clone();
                    note = Some(
                        "Sin privilegios MFT ($MFT requiere Admin/ff-service). Usando ParallelWalker."
                            .into(),
                    );
                    let stats = scan_directory_native(&target, &mut builder);
                    if let Ok(ref s) = stats {
                        backend_label = format!("{} + LiveWatcher", s.backend);
                    }
                    stats.map(|_| ())
                }
                Err(e) => Err(e),
            }
        }
        #[cfg(not(target_os = "windows"))]
        (Some(_), fallback_path) => {
            let target = fallback_path.unwrap_or_else(default_scan_root);
            effective_root = target.clone();
            let stats = scan_directory_native(&target, &mut builder);
            if let Ok(ref s) = stats {
                backend_label = format!("{} + LiveWatcher", s.backend);
            }
            stats.map(|_| ())
        }
        (None, Some(p)) => {
            effective_root = p.clone();
            let stats = scan_directory_native(&p, &mut builder);
            if let Ok(ref s) = stats {
                backend_label = format!("{} + LiveWatcher", s.backend);
            }
            stats.map(|_| ())
        }
        (None, None) => {
            let target = default_scan_root();
            effective_root = target.clone();
            let stats = scan_directory_native(&target, &mut builder);
            if let Ok(ref s) = stats {
                backend_label = format!("{} + LiveWatcher", s.backend);
            }
            stats.map(|_| ())
        }
    };

    if let Err(err) = scan_ok {
        state.set_meta(
            backend_label,
            effective_root.to_string_lossy().into_owned(),
            Some(err.to_string()),
        );
        state.indexing.store(false, Ordering::SeqCst);
        state.emit_status(app);
        return;
    }

    let index = builder.finish();
    let snap_target = state.snapshot_path.clone();
    let live = Arc::new(LiveIndex::new(index));
    state.live.store(Arc::clone(&live));
    state.set_meta(
        backend_label,
        effective_root.to_string_lossy().into_owned(),
        note,
    );
    state.indexing.store(false, Ordering::SeqCst);

    if let Some((letter, jid, next_usn)) = usn_cursor {
        start_usn_watcher(app, state, letter, jid, next_usn, Arc::clone(&live));
    } else {
        start_folder_watcher(app, state, &effective_root, Arc::clone(&live));
    }

    state.emit_status(app);

    // Save `.ffidx` snapshot in background for <50ms next launch.
    let live_snap = live.snapshot();
    let _ = live_snap.base.save_snapshot(&snap_target);
}

fn start_folder_watcher(app: &AppHandle, state: &Arc<AppState>, root: &Path, live: Arc<LiveIndex>) {
    if !root.exists() {
        return;
    }
    if let Some(watcher) = create_directory_watcher(root, 0) {
        attach_watcher(app, state, watcher.as_ref(), live);
    }
}

fn start_usn_watcher(
    app: &AppHandle,
    state: &Arc<AppState>,
    drive: char,
    journal_id: u64,
    next_usn: i64,
    live: Arc<LiveIndex>,
) {
    #[cfg(target_os = "windows")]
    {
        let watcher =
            ff_platform::windows::usn_watcher::NtfsUsnWatcher::new(drive, 0, journal_id, next_usn);
        attach_watcher(app, state, &watcher, live);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, state, drive, journal_id, next_usn, live);
    }
}

fn attach_watcher(
    app: &AppHandle,
    state: &Arc<AppState>,
    watcher: &dyn VolumeWatcher,
    live: Arc<LiveIndex>,
) {
    let (tx, rx) = mpsc::channel::<Vec<FsEvent>>();
    let Ok(handle) = watcher.start(tx) else {
        return;
    };
    state.replace_watcher(Some(handle));

    let app_bg = app.clone();
    let state_bg = Arc::clone(state);
    let _ = std::thread::Builder::new()
        .name("ff-desktop-events".into())
        .spawn(move || {
            while let Ok(batch) = rx.recv() {
                let applied = live.apply_events(&batch);
                if applied > 0 {
                    state_bg.emit_status(&app_bg);
                }
            }
        });
}

pub fn default_scan_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let p = PathBuf::from(profile);
            if p.exists() {
                return p;
            }
        }
        PathBuf::from("C:\\")
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let p = PathBuf::from(home);
            if p.exists() {
                return p;
            }
        }
        PathBuf::from("/")
    }
}

fn default_snapshot_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("FastFinder").join("index.ffidx")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".cache"))
            .unwrap_or_else(std::env::temp_dir);
        base.join("fastfinder").join("index.ffidx")
    }
}
