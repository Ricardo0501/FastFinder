//! Cross-platform filesystem volume discovery, ultra-fast scanners, real-time
//! watchers, and deterministic mock backends for testing across Windows, macOS, and Linux.

pub mod mock;
pub mod ntfs_parser;
pub mod unix_common;
pub mod walker;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "linux")]
pub mod linux;

use ff_core::{FfResult, FsEvent, ScanSink, VolumeId, VolumeInfo};
use std::path::Path;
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

/// Scans `path` using the fastest native directory scanner for the current OS.
pub fn scan_directory_native(path: &Path, sink: &mut dyn ScanSink) -> FfResult<ScanStats> {
    #[cfg(target_os = "macos")]
    {
        macos::scanner::MacosBulkScanner::new(path).scan(sink)
    }
    #[cfg(target_os = "linux")]
    {
        linux::scanner::LinuxFastScanner::new(path).scan(sink)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        walker::ParallelWalkerScanner::new(path).scan(sink)
    }
}

/// Creates a real-time subtree watcher for `path` using the current OS's native backend.
pub fn create_directory_watcher(
    path: &Path,
    volume_id: VolumeId,
) -> Option<Box<dyn VolumeWatcher>> {
    #[cfg(target_os = "windows")]
    {
        Some(Box::new(windows::dir_watcher::WindowsDirWatcher::new(
            path, volume_id,
        )))
    }
    #[cfg(target_os = "macos")]
    {
        Some(Box::new(macos::watcher::MacosFsEventsWatcher::new(
            path, volume_id,
        )))
    }
    #[cfg(target_os = "linux")]
    {
        Some(Box::new(linux::watcher::LinuxInotifyWatcher::new(
            path, volume_id,
        )))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (path, volume_id);
        None
    }
}
