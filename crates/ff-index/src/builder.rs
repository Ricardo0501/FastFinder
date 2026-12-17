//! Streaming `IndexBuilder` resolving out-of-order parent IDs (NTFS MFT)
//! into an immutable SoA `FileIndex`.

use crate::ext_interner::ExtInterner;
use crate::soa::{FileIndex, HotEntry};
use ff_core::{
    EntryFlags, EntryId, ExtId, ScanSink, ScannedRecord, VolumeId, VolumeInfo, NO_EXT, ROOT_PARENT,
};
use rustc_hash::FxHashMap;

/// Accumulates `ScannedRecord` items and resolves parent trees on `finish()`.
pub struct IndexBuilder {
    volumes: Vec<VolumeInfo>,
    root_entries: Vec<EntryId>,
    entries: Vec<HotEntry>,
    name_pool: Vec<u8>,
    name_fold_pool: Vec<u8>,
    sizes: Vec<u64>,
    mtimes: Vec<i64>,
    ext_interner: ExtInterner,
    native_to_entry: FxHashMap<(VolumeId, u64), EntryId>,
    pending_parents: Vec<(VolumeId, u64)>,
}

impl Default for IndexBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl IndexBuilder {
    /// Creates an empty builder.
    pub fn new() -> Self {
        Self {
            volumes: Vec::new(),
            root_entries: Vec::new(),
            entries: Vec::new(),
            name_pool: Vec::new(),
            name_fold_pool: Vec::new(),
            sizes: Vec::new(),
            mtimes: Vec::new(),
            ext_interner: ExtInterner::new(),
            native_to_entry: FxHashMap::default(),
            pending_parents: Vec::new(),
        }
    }

    /// Pre-allocates backing buffers when an approximate entry count is known.
    pub fn with_capacity(estimated_entries: usize) -> Self {
        let mut builder = Self::new();
        builder.entries.reserve(estimated_entries);
        builder.name_pool.reserve(estimated_entries * 24);
        builder.name_fold_pool.reserve(estimated_entries * 24);
        builder.sizes.reserve(estimated_entries);
        builder.mtimes.reserve(estimated_entries);
        builder.pending_parents.reserve(estimated_entries);
        builder.native_to_entry.reserve(estimated_entries);
        builder
    }

    /// Registers a volume and inserts its synthetic root directory entry.
    pub fn add_volume(&mut self, mut info: VolumeInfo, root_native_id: u64) -> VolumeId {
        let vol_id = self.volumes.len() as VolumeId;
        info.id = vol_id;

        let root_entry_id = self.entries.len() as EntryId;
        self.volumes.push(info);
        self.root_entries.push(root_entry_id);

        let name_offset = self.name_pool.len() as u32;
        self.entries.push(HotEntry {
            name_offset,
            parent_id: ROOT_PARENT,
            name_len: 0,
            ext_id: NO_EXT,
            flags: EntryFlags::IS_DIR,
            volume_id: vol_id,
        });
        self.sizes.push(0);
        self.mtimes.push(0);
        self.pending_parents.push((vol_id, u64::MAX));
        self.native_to_entry
            .insert((vol_id, root_native_id), root_entry_id);

        vol_id
    }

    /// Appends a single scanned record. Out-of-order parents are resolved in `finish()`.
    pub fn push_record(&mut self, rec: ScannedRecord<'_>) {
        // Avoid duplicating the volume root if the scanner emits it explicitly.
        if self
            .native_to_entry
            .contains_key(&(rec.volume_id, rec.native_id))
        {
            return;
        }
        let Ok(entry_id) = EntryId::try_from(self.entries.len()) else {
            return;
        };
        if self.name_pool.len() + rec.name.len() > u32::MAX as usize {
            return;
        }

        let name_bytes = rec.name.as_bytes();
        let clamped_len = name_bytes.len().min(u16::MAX as usize);
        let safe_bytes = &name_bytes[..clamped_len];
        let name_offset = self.name_pool.len() as u32;

        self.name_pool.extend_from_slice(safe_bytes);
        let mut has_non_ascii = false;
        for &b in safe_bytes {
            if b >= 0x80 {
                has_non_ascii = true;
            }
            self.name_fold_pool.push(b.to_ascii_lowercase());
        }

        let mut flags = rec.flags;
        if has_non_ascii {
            flags = flags.with(EntryFlags::HAS_NON_ASCII);
        }

        let ext_id = if flags.is_dir() {
            NO_EXT
        } else {
            extract_ext_id(rec.name, &mut self.ext_interner)
        };

        self.entries.push(HotEntry {
            name_offset,
            parent_id: ROOT_PARENT,
            name_len: clamped_len as u16,
            ext_id,
            flags: flags.bits(),
            volume_id: rec.volume_id,
        });
        self.sizes.push(rec.size);
        self.mtimes.push(rec.mtime_secs);
        self.pending_parents
            .push((rec.volume_id, rec.native_parent_id));
        self.native_to_entry
            .insert((rec.volume_id, rec.native_id), entry_id);
    }

    /// Resolves parent links, frees temporary build maps, shrinks buffers, and returns `FileIndex`.
    pub fn finish(mut self) -> FileIndex {
        for (idx, &(vol_id, native_parent)) in self.pending_parents.iter().enumerate() {
            if self.entries[idx].parent_id == ROOT_PARENT && native_parent == u64::MAX {
                continue;
            }
            let root_fallback = self
                .root_entries
                .get(vol_id as usize)
                .copied()
                .unwrap_or(ROOT_PARENT);
            let resolved = self
                .native_to_entry
                .get(&(vol_id, native_parent))
                .copied()
                .unwrap_or(root_fallback);

            // Prevent self-referential cycle.
            self.entries[idx].parent_id = if resolved as usize == idx {
                root_fallback
            } else {
                resolved
            };
        }

        drop(self.native_to_entry);
        drop(self.pending_parents);

        self.entries.shrink_to_fit();
        self.name_pool.shrink_to_fit();
        self.name_fold_pool.shrink_to_fit();
        self.sizes.shrink_to_fit();
        self.mtimes.shrink_to_fit();
        self.volumes.shrink_to_fit();
        self.ext_interner.shrink_to_fit();

        FileIndex::from_owned(
            self.volumes,
            Vec::new(),
            self.entries,
            self.name_pool,
            self.name_fold_pool,
            self.sizes,
            self.mtimes,
            self.ext_interner,
        )
    }
}

impl ScanSink for IndexBuilder {
    #[inline]
    fn begin_volume(&mut self, info: VolumeInfo, root_native_id: u64) -> VolumeId {
        self.add_volume(info, root_native_id)
    }

    #[inline]
    fn on_record(&mut self, record: ScannedRecord<'_>) {
        self.push_record(record);
    }
}

fn extract_ext_id(name: &str, interner: &mut ExtInterner) -> ExtId {
    let Some(dot) = name.rfind('.') else {
        return NO_EXT;
    };
    // Dotfiles like `.gitignore` have no extension unless they have a second dot.
    if dot == 0 || dot + 1 >= name.len() {
        return NO_EXT;
    }
    let ext = &name[dot + 1..];
    if ext.len() > 16 || ext.contains(char::is_whitespace) {
        return NO_EXT;
    }
    interner.intern(ext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::FileCategory;

    #[test]
    fn resolves_out_of_order_parents_and_paths() {
        let mut builder = IndexBuilder::new();
        let vol = builder.add_volume(
            VolumeInfo {
                id: 0,
                root_path: "C:\\".to_string(),
                label: "System".to_string(),
                fs_type: "NTFS".to_string(),
                is_ntfs: true,
            },
            5,
        );

        // Child emitted BEFORE parent (just like NTFS MFT sequential scan)
        builder.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 100,
            native_parent_id: 50,
            name: "Factura_Año_2026.PDF",
            flags: EntryFlags::NONE,
            size: 1024,
            mtime_secs: 1_700_000_000,
        });

        builder.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 50,
            native_parent_id: 5,
            name: "Documentos",
            flags: EntryFlags::NONE.with(EntryFlags::IS_DIR),
            size: 0,
            mtime_secs: 1_700_000_000,
        });

        // Dotfile without extension
        builder.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 101,
            native_parent_id: 50,
            name: ".gitignore",
            flags: EntryFlags::NONE,
            size: 42,
            mtime_secs: 1_700_000_000,
        });

        let index = builder.finish();
        assert_eq!(index.len(), 4);

        let mut path = String::new();
        index.resolve_path(1, &mut path);
        assert_eq!(path, "C:\\Documentos\\Factura_Año_2026.PDF");
        assert_eq!(index.category(1), FileCategory::Document);
        assert!(EntryFlags::from_bits(index.entries()[1].flags).has_non_ascii());
        assert_eq!(index.folded_name(1), "factura_año_2026.pdf".as_bytes());

        index.resolve_path(3, &mut path);
        assert_eq!(path, "C:\\Documentos\\.gitignore");
        assert_eq!(index.entries()[3].ext_id, NO_EXT);
    }

    #[test]
    fn resolves_unix_paths_cleanly() {
        let mut builder = IndexBuilder::new();
        let vol = builder.add_volume(
            VolumeInfo {
                id: 0,
                root_path: "/".to_string(),
                label: "Root".to_string(),
                fs_type: "ext4".to_string(),
                is_ntfs: false,
            },
            2,
        );
        builder.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 10,
            native_parent_id: 2,
            name: "home",
            flags: EntryFlags::NONE.with(EntryFlags::IS_DIR),
            size: 0,
            mtime_secs: 0,
        });
        builder.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 11,
            native_parent_id: 10,
            name: "main.rs",
            flags: EntryFlags::NONE,
            size: 512,
            mtime_secs: 0,
        });

        let index = builder.finish();
        let mut path = String::new();
        index.resolve_path(2, &mut path);
        assert_eq!(path, "/home/main.rs");
    }
}
