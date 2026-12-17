//! Windows native volume discovery, NTFS `$MFT` scanner, `USN Journal`
//! watcher, and unprivileged `ReadDirectoryChangesW` directory watcher.

pub mod dir_watcher;
pub mod ntfs_mft;
pub mod usn_watcher;
pub mod volumes;
