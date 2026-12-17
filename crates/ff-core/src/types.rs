//! Compact primitive identifiers, flags, volume metadata, cursors, and filesystem events.

use serde::{Deserialize, Serialize};

/// Dense index into the Structure-of-Arrays (SoA) entry tables.
pub type EntryId = u32;

/// Sentinel parent ID indicating a root volume directory entry.
pub const ROOT_PARENT: EntryId = u32::MAX;

/// Compact volume index inside `FileIndex`.
pub type VolumeId = u16;

/// Interned file extension identifier (`0` means no extension).
pub type ExtId = u16;

/// Sentinel extension ID representing files without an extension (or directories).
pub const NO_EXT: ExtId = 0;

/// Bitmask describing filesystem attributes without heap allocations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(transparent)]
pub struct EntryFlags(u16);

impl EntryFlags {
    pub const NONE: Self = Self(0);
    pub const IS_DIR: u16 = 1 << 0;
    pub const IS_HIDDEN: u16 = 1 << 1;
    pub const IS_SYSTEM: u16 = 1 << 2;
    pub const IS_SYMLINK: u16 = 1 << 3;
    pub const HAS_NON_ASCII: u16 = 1 << 4;
    pub const IS_READONLY: u16 = 1 << 5;
    pub const IS_DELETED: u16 = 1 << 6;

    /// Creates flags from a raw `u16` bit pattern.
    #[inline]
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }

    /// Returns the raw `u16` bit pattern.
    #[inline]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Returns a copy with `flag` set.
    #[inline]
    pub const fn with(self, flag: u16) -> Self {
        Self(self.0 | flag)
    }

    /// Returns `true` if all bits in `flag` are set.
    #[inline]
    pub const fn contains(self, flag: u16) -> bool {
        (self.0 & flag) == flag
    }

    /// Returns `true` if the entry represents a directory.
    #[inline]
    pub const fn is_dir(self) -> bool {
        (self.0 & Self::IS_DIR) != 0
    }

    /// Returns `true` if the entry is hidden.
    #[inline]
    pub const fn is_hidden(self) -> bool {
        (self.0 & Self::IS_HIDDEN) != 0
    }

    /// Returns `true` if the entry is marked as an OS system file/folder.
    #[inline]
    pub const fn is_system(self) -> bool {
        (self.0 & Self::IS_SYSTEM) != 0
    }

    /// Returns `true` if the entry is a symlink or reparse point.
    #[inline]
    pub const fn is_symlink(self) -> bool {
        (self.0 & Self::IS_SYMLINK) != 0
    }

    /// Returns `true` if the basename contains non-ASCII UTF-8 bytes.
    #[inline]
    pub const fn has_non_ascii(self) -> bool {
        (self.0 & Self::HAS_NON_ASCII) != 0
    }

    /// Returns `true` if the entry is read-only.
    #[inline]
    pub const fn is_readonly(self) -> bool {
        (self.0 & Self::IS_READONLY) != 0
    }

    /// Returns `true` if the entry has been marked deleted.
    #[inline]
    pub const fn is_deleted(self) -> bool {
        (self.0 & Self::IS_DELETED) != 0
    }
}

/// Metadata describing an indexed storage volume or scan root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeInfo {
    pub id: VolumeId,
    pub root_path: String,
    pub label: String,
    pub fs_type: String,
    pub is_ntfs: bool,
}

/// Persistent journal catch-up cursor stored inside snapshots per volume.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeCursor {
    pub volume_id: VolumeId,
    pub usn_journal_id: u64,
    pub next_usn: i64,
    pub fs_event_id: u64,
}

/// Incremental real-time filesystem change event emitted by OS watchers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FsEvent {
    /// File or directory created or modified.
    Upsert {
        volume_id: VolumeId,
        path: String,
        is_dir: bool,
        flags: EntryFlags,
        size: u64,
        mtime_secs: i64,
        next_usn: Option<i64>,
    },
    /// File or directory deleted.
    Remove {
        volume_id: VolumeId,
        path: String,
        is_dir: bool,
        next_usn: Option<i64>,
    },
    /// File or directory renamed / moved.
    Renamed {
        volume_id: VolumeId,
        old_path: String,
        new_path: String,
        is_dir: bool,
        flags: EntryFlags,
        size: u64,
        mtime_secs: i64,
        next_usn: Option<i64>,
    },
    /// Journal wrapped or overflowed; volume requires background rescan.
    RescanRequired { volume_id: VolumeId, reason: String },
}

/// Borrowed record emitted by a platform scanner during indexing.
#[derive(Clone, Copy, Debug)]
pub struct ScannedRecord<'a> {
    pub volume_id: VolumeId,
    pub native_id: u64,
    pub native_parent_id: u64,
    pub name: &'a str,
    pub flags: EntryFlags,
    pub size: u64,
    pub mtime_secs: i64,
}

/// Streaming sink receiving scanned records without intermediate heap allocations.
pub trait ScanSink {
    /// Registers a volume or scan root and returns its assigned `VolumeId`.
    fn begin_volume(&mut self, info: VolumeInfo, root_native_id: u64) -> VolumeId;

    /// Appends a scanned file or directory record.
    fn on_record(&mut self, record: ScannedRecord<'_>);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_flags_roundtrip() {
        let flags = EntryFlags::NONE
            .with(EntryFlags::IS_DIR)
            .with(EntryFlags::IS_HIDDEN)
            .with(EntryFlags::HAS_NON_ASCII)
            .with(EntryFlags::IS_DELETED);

        assert!(flags.is_dir());
        assert!(flags.is_hidden());
        assert!(flags.has_non_ascii());
        assert!(flags.is_deleted());
        assert!(!flags.is_system());
        assert!(!flags.is_symlink());
        assert!(!flags.is_readonly());

        let raw = flags.bits();
        assert_eq!(EntryFlags::from_bits(raw), flags);
    }
}
