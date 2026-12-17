//! Multi-threaded `ServiceHost` serving lock-free queries over `LiveIndex`
//! while consuming background filesystem watcher batches.

use crate::protocol::{read_frame, write_frame, ServiceRequest, ServiceResponse, ServiceStatus};
use crate::transport::{wake_listener, IpcListener, IpcStream};
use ff_core::{FfResult, FsEvent};
use ff_index::LiveIndex;
use ff_platform::{VolumeWatcher, WatcherHandle};
use ff_query::parse_query;
use ff_search::SearchEngine;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;

/// Background IPC host owning a `LiveIndex` and optional real-time watcher.
pub struct ServiceHost {
    endpoint: String,
    live: Arc<LiveIndex>,
    running: Arc<AtomicBool>,
    watcher_handle: Mutex<Option<Box<dyn WatcherHandle>>>,
    event_thread: Mutex<Option<JoinHandle<()>>>,
    server_thread: Mutex<Option<JoinHandle<()>>>,
}

impl ServiceHost {
    /// Starts listening on `endpoint` and optionally starts `watcher`.
    pub fn start(
        endpoint: impl Into<String>,
        live: Arc<LiveIndex>,
        backend_label: impl Into<String>,
        watcher: Option<&dyn VolumeWatcher>,
        snapshot_path: Option<PathBuf>,
    ) -> FfResult<Self> {
        let endpoint = endpoint.into();
        let backend_label = backend_label.into();
        let listener = IpcListener::bind(&endpoint)?;
        let running = Arc::new(AtomicBool::new(true));
        let cancel_gen = Arc::new(AtomicU64::new(0));

        let mut watcher_handle = None;
        let mut event_thread = None;

        if let Some(w) = watcher {
            let (tx, rx) = mpsc::channel::<Vec<FsEvent>>();
            let handle = w.start(tx)?;
            let live_bg = Arc::clone(&live);
            let running_bg = Arc::clone(&running);
            let t = std::thread::Builder::new()
                .name("ff-service-events".into())
                .spawn(move || {
                    while running_bg.load(Ordering::Relaxed) {
                        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                            Ok(batch) => {
                                live_bg.apply_events(&batch);
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                })?;
            watcher_handle = Some(handle);
            event_thread = Some(t);
        }

        let running_srv = Arc::clone(&running);
        let live_srv = Arc::clone(&live);
        let cancel_srv = Arc::clone(&cancel_gen);

        let server_thread = std::thread::Builder::new()
            .name("ff-service-ipc".into())
            .spawn(move || {
                while running_srv.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok(stream) => {
                            if !running_srv.load(Ordering::Relaxed) {
                                break;
                            }
                            handle_connection(
                                stream,
                                &live_srv,
                                &cancel_srv,
                                &running_srv,
                                &backend_label,
                                snapshot_path.as_deref(),
                            );
                        }
                        Err(_) => {
                            if !running_srv.load(Ordering::Relaxed) {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                    }
                }
            })?;

        Ok(Self {
            endpoint,
            live,
            running,
            watcher_handle: Mutex::new(watcher_handle),
            event_thread: Mutex::new(event_thread),
            server_thread: Mutex::new(Some(server_thread)),
        })
    }

    /// Returns the endpoint string this host is bound to.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Returns a reference to the underlying `LiveIndex`.
    pub fn live(&self) -> &Arc<LiveIndex> {
        &self.live
    }

    /// Blocks until the server stops (e.g., via `ServiceRequest::Shutdown`).
    pub fn wait(&self) {
        if let Some(t) = self.server_thread.lock().take() {
            let _ = t.join();
        }
        if let Some(mut h) = self.watcher_handle.lock().take() {
            h.stop();
        }
        if let Some(t) = self.event_thread.lock().take() {
            let _ = t.join();
        }
    }

    /// Cleanly stops the IPC listener, watcher, and background threads.
    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        wake_listener(&self.endpoint);
        if let Some(mut h) = self.watcher_handle.lock().take() {
            h.stop();
        }
        if let Some(t) = self.event_thread.lock().take() {
            let _ = t.join();
        }
        if let Some(t) = self.server_thread.lock().take() {
            let _ = t.join();
        }
    }
}

impl Drop for ServiceHost {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_connection(
    mut stream: IpcStream,
    live: &LiveIndex,
    cancel_gen: &AtomicU64,
    running: &AtomicBool,
    backend_label: &str,
    snapshot_path: Option<&std::path::Path>,
) {
    while let Ok(req) = read_frame::<ServiceRequest, _>(&mut stream) {
        let resp = match req {
            ServiceRequest::Ping => ServiceResponse::Pong,
            ServiceRequest::Status => {
                let snap = live.snapshot();
                ServiceResponse::Status(ServiceStatus {
                    total_entries: snap.base.len(),
                    overlay_entries: snap.overlay.len(),
                    tombstones: snap.tombstones.len(),
                    delta_count: snap.delta_count,
                    memory_bytes: snap.base.memory_usage_bytes()
                        + snap.overlay.memory_usage_bytes(),
                    is_mmap: snap.base.is_mmap(),
                    backend: backend_label.to_string(),
                })
            }
            ServiceRequest::Search {
                query,
                opts,
                generation,
            } => {
                // Advance cancel_gen monotonically so stale in-flight queries abort.
                cancel_gen.fetch_max(generation, Ordering::SeqCst);
                let current = cancel_gen.load(Ordering::Relaxed);
                let parsed = parse_query(&query);
                let snap = live.snapshot();
                let res = SearchEngine::search_live(
                    &snap,
                    &parsed,
                    &opts,
                    cancel_gen,
                    current.max(generation),
                );
                ServiceResponse::Search(res)
            }
            ServiceRequest::Shutdown => {
                if let Some(path) = snapshot_path {
                    if let Ok(compacted) = live.compact() {
                        let _ = compacted.save_snapshot(path);
                    }
                }
                running.store(false, Ordering::SeqCst);
                let _ = write_frame(&mut stream, &ServiceResponse::Ack);
                break;
            }
        };
        if write_frame(&mut stream, &resp).is_err() {
            break;
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use crate::client::ServiceClient;
    use ff_index::IndexBuilder;
    use ff_platform::walker::ParallelWalkerScanner;
    use ff_platform::windows::dir_watcher::WindowsDirWatcher;
    use ff_platform::VolumeScanner;
    use ff_search::SearchOptions;
    use std::time::{Duration, Instant};

    #[test]
    fn serves_live_watcher_updates_over_windows_named_pipe() {
        let pid = std::process::id();
        let watch_dir = std::env::temp_dir().join(format!("ff_svc_watch_{pid}"));
        let _ = std::fs::remove_dir_all(&watch_dir);
        std::fs::create_dir_all(&watch_dir).expect("create watch dir");

        let mut builder = IndexBuilder::new();
        ParallelWalkerScanner::new(&watch_dir)
            .scan(&mut builder)
            .expect("initial scan");
        let live = Arc::new(LiveIndex::new(builder.finish()));

        let pipe = format!(r"\\.\pipe\FastFinderTest_{pid}");
        let watcher = WindowsDirWatcher::new(&watch_dir, 0);
        let host = ServiceHost::start(
            &pipe,
            Arc::clone(&live),
            "WindowsDirWatcher",
            Some(&watcher),
            None,
        )
        .expect("start ServiceHost");

        let mut client = ServiceClient::connect(&pipe).expect("connect ServiceClient");
        client.ping().expect("ping succeeds");

        // Create a real file on disk while the service is running.
        let new_file = watch_dir.join("ipc_live_test.txt");
        std::fs::write(&new_file, b"hello pipe").expect("write live test file");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut found = false;
        while Instant::now() < deadline {
            let resp = client
                .search("ipc_live_test.txt", SearchOptions::default(), 1)
                .expect("search IPC succeeds");
            if resp.total_hits == 1 && resp.hits[0].name == "ipc_live_test.txt" {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            found,
            "expected newly created file to appear via Named Pipe search"
        );

        let status = client.status().expect("status IPC succeeds");
        assert!(status.delta_count >= 1);

        client.shutdown().expect("shutdown IPC succeeds");
        host.wait();
        let _ = std::fs::remove_dir_all(&watch_dir);
    }
}
