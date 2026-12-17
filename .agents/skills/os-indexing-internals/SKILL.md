---
name: os-indexing-internals
description: >-
  Guides native filesystem scanning, incremental kernel watchers, privilege
  boundaries, and OS shell integrations across Windows (NTFS MFT/USN), macOS
  (getattrlistbulk/FSEvents), and Linux (getdents64/fanotify/inotify). Use when
  working on ff-platform or ff-service.
---

# OS Indexing Internals Skill

## When to Activate
- Implementing or debugging volume discovery, initial full scans, or real-time delta watchers in `crates/ff-platform` or `crates/ff-service`.
- Handling elevation, services/daemons, symlink/hardlink deduplication, or OS permission prompts.

## 1. Windows Backend (`crates/ff-platform/src/windows/`)
- **Primary NTFS Scanner:**
  - Open volume handle (`\\.\C:`) with `CreateFileW` (`FILE_READ_ATTRIBUTES | SYNCHRONIZE` / `GENERIC_READ` via service).
  - Query `FSCTL_GET_NTFS_VOLUME_DATA` and enumerate records using `FSCTL_ENUM_USN_DATA` (`USN_RECORD_V2` / `V3`) into a pre-allocated aligned 64 KB–256 KB buffer.
  - Capture `FileReferenceNumber` (`u64`) and `ParentFileReferenceNumber` (`u64`) to build the parent tree without slow `FindFirstFileW` recursion.
- **Real-Time Delta Watcher:**
  - Persist `(volume_guid, usn_journal_id, next_usn)` in the snapshot header.
  - On startup, catch up via `FSCTL_READ_USN_JOURNAL`; if `ERROR_JOURNAL_ENTRY_DELETED` or journal ID changed, trigger a clean background rescan for that volume.
- **Service / Privilege Architecture:**
  - Keep the Desktop UI **unprivileged** (avoids UAC prompts and prevents Windows UIPI from blocking Explorer drag-and-drop).
  - Run `ff-service` as a lightweight Windows Service (`LocalSystem`) communicating over a hardened **Named Pipe** (`\\.\pipe\FastFinderIndexV1`) with strict DACL & read-only query/stream contracts.
- **Non-NTFS Fallback (FAT32, exFAT, ReFS, SMB):** Parallel directory walker + `ReadDirectoryChangesW`.

## 2. macOS Backend (`crates/ff-platform/src/macos/`)
- **Fast Initial Scanner:** Use `getattrlistbulk` (1 syscall per ~64 KB batch of entries returning name, type, inode, parent, size, mtime) combined with work-stealing directory queue.
- **Real-Time Watcher:** Use `FSEvents` (`kFSEventStreamCreateFlagFileEvents`) persisting the last `FSEventStreamEventId` to catch missed changes after restarts.
- **APFS & Permissions Pitfalls:**
  - Handle APFS firmlinks and `/System/Volumes/Data` deduplication so files never appear twice.
  - Detect missing **Full Disk Access (TCC)** gracefully (`EPERM`/`EACCES`) and surface a clear one-click Settings link in UI without crashing.

## 3. Linux Backend (`crates/ff-platform/src/linux/`)
- **Fast Initial Scanner:** Direct `getdents64` + `statx` (and optional `io_uring` batched stats when kernel >= 5.6 supports it).
- **Virtual & Bind-Mount Safety:**
  - Exclude virtual pseudo-filesystems (`proc`, `sysfs`, `devtmpfs`, `tmpfs` where appropriate, `/run`, `/snap` loop noise configurable).
  - Deduplicate `(st_dev, st_ino)` pairs for directories to prevent infinite loops or duplicate results on bind mounts.
- **Real-Time Watcher:**
  - **Preferred:** `fanotify` with `FAN_MARK_FILESYSTEM` (O(1) kernel watches for entire mounts) via optional privileged `systemd` helper daemon.
  - **Unprivileged Fallback:** `inotify` reading `/proc/sys/fs/inotify/max_user_watches` and warning the user clearly if limits are approached.

## 4. Verification Rule
Every platform module MUST sit behind `#[cfg(target_os = "...")]` and implement the shared `VolumeBackend` trait so orchestration logic can be unit-tested deterministically on any host via `MockVolumeBackend`.
