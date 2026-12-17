//! Cross-platform filesystem volume discovery, ultra-fast scanners, real-time
//! watchers, and deterministic mock backends for testing across Windows, macOS, and Linux.

pub mod mock;
pub mod ntfs_parser;
pub mod walker;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "linux")]
pub mod linux;

use ff_core::{FfResult, FsEvent, ScanSink, VolumeInfo};
use std::sync::mpsc::Sender;

/// Summary metrics emitted after a volume or directory scan completes.
#[derive(Clone, Debug)]
pub struct ScanStats {
    pub entries_scanned: u64,
    pub dirs_scanned: u64,
    pub elapsed_ms: u64,
    pub backend: &'static str,
    pub usn_journal_id: Option<u64>,
    pub next_usn: Option<i64>,
}

/// Unified scanner interface implemented by native OS backends, parallel walkers,
/// and deterministic test mocks.
pub trait VolumeScanner: Send + Sync {
    fn scan(&self, sink: &mut dyn ScanSink) -> FfResult<ScanStats>;
}

/// Handle controlling a running background filesystem watcher.
pub trait WatcherHandle: Send {
    fn stop(&mut self);
}

/// Real-time incremental filesystem watcher trait implemented per OS.
pub trait VolumeWatcher: Send + Sync {
    fn start(&self, tx: Sender<Vec<FsEvent>>) -> FfResult<Box<dyn WatcherHandle>>;
}

/// Lists mounted storage volumes for the current operating system.
pub fn list_volumes() -> FfResult<Vec<VolumeInfo>> {
    #[cfg(target_os = "windows")]
    {
        windows::volumes::list_volumes()
    }
    #[cfg(target_os = "macos")]
    {
        macos::list_volumes()
    }
    #[cfg(target_os = "linux")]
    {
        linux::list_volumes()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Ok(Vec::new())
    }
}
