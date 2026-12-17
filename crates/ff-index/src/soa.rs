//! Structure-of-Arrays (SoA) resident index supporting both owned heap vectors
//! and zero-copy `memmap2::Mmap` backings.

use crate::ext_interner::ExtInterner;
use ff_core::{
    EntryFlags, EntryId, ExtId, FileCategory, VolumeCursor, VolumeId, VolumeInfo, ROOT_PARENT,
};
use memmap2::Mmap;

/// Hot per-entry metadata kept compact (16 bytes) for cache-friendly scanning.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct HotEntry {
    pub name_offset: u32,
    pub parent_id: EntryId,
    pub name_len: u16,
    pub ext_id: ExtId,
    pub flags: u16,
    pub volume_id: VolumeId,
}

const _: () = assert!(std::mem::size_of::<HotEntry>() == 16);
const _: () = assert!(std::mem::align_of::<HotEntry>() == 4);

/// Summary statistics for a built or mapped `FileIndex`.
#[derive(Clone, Debug)]
pub struct IndexStats {
    pub total_entries: usize,
    pub directories: usize,
    pub files: usize,
    pub unique_extensions: usize,
    pub memory_bytes: usize,
    pub bytes_per_entry: f64,
}

#[derive(Debug)]
pub(crate) struct ByteSpan {
    pub offset: usize,
    pub len: usize,
}

#[derive(Debug)]
pub(crate) struct MappedBacking {
    pub mmap: Mmap,
    pub entry_count: usize,
    pub entries_span: ByteSpan,
    pub name_pool_span: ByteSpan,
    pub name_fold_pool_span: ByteSpan,
    pub sizes_span: ByteSpan,
    pub mtimes_span: ByteSpan,
}

#[derive(Debug)]
pub(crate) enum IndexBacking {
    Owned {
        entries: Vec<HotEntry>,
        name_pool: Vec<u8>,
        name_fold_pool: Vec<u8>,
        sizes: Vec<u64>,
        mtimes: Vec<i64>,
    },
    Mapped(MappedBacking),
}

/// Immutable Structure-of-Arrays index holding filenames in contiguous UTF-8 pools.
#[derive(Debug)]
pub struct FileIndex {
    pub(crate) volumes: Vec<VolumeInfo>,
    pub(crate) cursors: Vec<VolumeCursor>,
    pub(crate) backing: IndexBacking,
    pub(crate) ext_interner: ExtInterner,
}

impl FileIndex {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_owned(
        volumes: Vec<VolumeInfo>,
        cursors: Vec<VolumeCursor>,
        entries: Vec<HotEntry>,
        name_pool: Vec<u8>,
        name_fold_pool: Vec<u8>,
        sizes: Vec<u64>,
        mtimes: Vec<i64>,
        ext_interner: ExtInterner,
    ) -> Self {
        Self {
            volumes,
            cursors,
            backing: IndexBacking::Owned {
                entries,
                name_pool,
                name_fold_pool,
                sizes,
                mtimes,
            },
            ext_interner,
        }
    }

    /// Returns `true` if this index is backed by a zero-copy memory-mapped file.
    #[inline]
    pub fn is_mmap(&self) -> bool {
        matches!(self.backing, IndexBacking::Mapped(_))
    }

    /// Total number of entries (files + directories + volume roots).
    #[inline]
    pub fn len(&self) -> usize {
        self.entries().len()
    }

    /// Returns `true` when the index contains no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }

    /// Returns the full slice of hot entries for vectorized/parallel iteration.
    #[inline]
    pub fn entries(&self) -> &[HotEntry] {
        match &self.backing {
            IndexBacking::Owned { entries, .. } => entries,
            IndexBacking::Mapped(m) => {
                if m.entry_count == 0 {
                    return &[];
                }
                let slice =
                    &m.mmap[m.entries_span.offset..m.entries_span.offset + m.entries_span.len];
                unsafe {
                    std::slice::from_raw_parts(slice.as_ptr().cast::<HotEntry>(), m.entry_count)
                }
            }
        }
    }

    /// Returns the original UTF-8 name pool byte slice.
    #[inline]
    pub fn name_pool(&self) -> &[u8] {
        match &self.backing {
            IndexBacking::Owned { name_pool, .. } => name_pool,
            IndexBacking::Mapped(m) => {
                &m.mmap[m.name_pool_span.offset..m.name_pool_span.offset + m.name_pool_span.len]
            }
        }
    }

    /// Returns the ASCII-folded UTF-8 name pool byte slice.
    #[inline]
    pub fn name_fold_pool(&self) -> &[u8] {
        match &self.backing {
            IndexBacking::Owned { name_fold_pool, .. } => name_fold_pool,
            IndexBacking::Mapped(m) => {
                &m.mmap[m.name_fold_pool_span.offset
                    ..m.name_fold_pool_span.offset + m.name_fold_pool_span.len]
            }
        }
    }

    /// Returns the cold `sizes` slice.
    #[inline]
    pub fn sizes(&self) -> &[u64] {
        match &self.backing {
            IndexBacking::Owned { sizes, .. } => sizes,
            IndexBacking::Mapped(m) => {
                if m.entry_count == 0 {
                    return &[];
                }
                let slice = &m.mmap[m.sizes_span.offset..m.sizes_span.offset + m.sizes_span.len];
                unsafe { std::slice::from_raw_parts(slice.as_ptr().cast::<u64>(), m.entry_count) }
            }
        }
    }

    /// Returns the cold `mtimes` slice.
    #[inline]
    pub fn mtimes(&self) -> &[i64] {
        match &self.backing {
            IndexBacking::Owned { mtimes, .. } => mtimes,
            IndexBacking::Mapped(m) => {
                if m.entry_count == 0 {
                    return &[];
                }
                let slice = &m.mmap[m.mtimes_span.offset..m.mtimes_span.offset + m.mtimes_span.len];
                unsafe { std::slice::from_raw_parts(slice.as_ptr().cast::<i64>(), m.entry_count) }
            }
        }
    }

    /// Returns the `HotEntry` record for `id`, or `None` if out of bounds.
    #[inline]
    pub fn get_hot(&self, id: EntryId) -> Option<&HotEntry> {
        self.entries().get(id as usize)
    }

    /// Returns the list of indexed volumes.
    #[inline]
    pub fn volumes(&self) -> &[VolumeInfo] {
        &self.volumes
    }

    /// Returns persisted volume journal cursors.
    #[inline]
    pub fn cursors(&self) -> &[VolumeCursor] {
        &self.cursors
    }

    /// Updates persisted volume cursors (used before saving a snapshot).
    pub fn set_cursors(&mut self, cursors: Vec<VolumeCursor>) {
        self.cursors = cursors;
    }

    /// Returns the extension interner for compiling extension queries.
    #[inline]
    pub fn ext_interner(&self) -> &ExtInterner {
        &self.ext_interner
    }

    /// Returns the original UTF-8 basename of `id`.
    #[inline]
    pub fn name(&self, id: EntryId) -> &str {
        let Some(entry) = self.entries().get(id as usize) else {
            return "";
        };
        self.name_for(entry)
    }

    /// Returns the ASCII-lowercased UTF-8 byte slice of `id`'s basename.
    #[inline]
    pub fn folded_name(&self, id: EntryId) -> &[u8] {
        let Some(entry) = self.entries().get(id as usize) else {
            return &[];
        };
        self.folded_name_for(entry)
    }

    /// Returns the raw slice inside `name_fold_pool` for a `HotEntry`.
    #[inline]
    pub fn folded_name_for(&self, entry: &HotEntry) -> &[u8] {
        let start = entry.name_offset as usize;
        let end = start.saturating_add(entry.name_len as usize);
        self.name_fold_pool().get(start..end).unwrap_or(&[])
    }

    /// Returns the raw original UTF-8 `&str` for a `HotEntry`.
    #[inline]
    pub fn name_for(&self, entry: &HotEntry) -> &str {
        let start = entry.name_offset as usize;
        let end = start.saturating_add(entry.name_len as usize);
        let Some(bytes) = self.name_pool().get(start..end) else {
            return "";
        };
        std::str::from_utf8(bytes).unwrap_or("")
    }

    /// Returns the byte size of `id` (0 for directories or unknown).
    #[inline]
    pub fn size(&self, id: EntryId) -> u64 {
        self.sizes().get(id as usize).copied().unwrap_or(0)
    }

    /// Returns the modification time (Unix seconds) of `id`.
    #[inline]
    pub fn mtime(&self, id: EntryId) -> i64 {
        self.mtimes().get(id as usize).copied().unwrap_or(0)
    }

    /// Returns the semantic category of `id`.
    #[inline]
    pub fn category(&self, id: EntryId) -> FileCategory {
        let Some(entry) = self.entries().get(id as usize) else {
            return FileCategory::Other;
        };
        if EntryFlags::from_bits(entry.flags).is_dir() {
            FileCategory::Folder
        } else {
            self.ext_interner.category(entry.ext_id)
        }
    }

    /// Reconstructs the full filesystem path lazily into `out` by walking `parent_id`.
    pub fn resolve_path(&self, id: EntryId, out: &mut String) {
        out.clear();
        let entries = self.entries();
        let Some(start_entry) = entries.get(id as usize) else {
            return;
        };

        let mut stack_chain = [0u32; 64];
        let mut stack_len = 0usize;
        let mut overflow_chain: Option<Vec<EntryId>> = None;

        let mut curr = id;
        let mut steps = 0usize;
        const MAX_DEPTH: usize = 256;

        while curr != ROOT_PARENT && steps < MAX_DEPTH {
            let Some(entry) = entries.get(curr as usize) else {
                break;
            };
            if let Some(ref mut vec) = overflow_chain {
                vec.push(curr);
            } else if stack_len < stack_chain.len() {
                stack_chain[stack_len] = curr;
                stack_len += 1;
            } else {
                let mut vec = Vec::with_capacity(96);
                vec.extend_from_slice(&stack_chain);
                vec.push(curr);
                overflow_chain = Some(vec);
            }

            if entry.parent_id == curr {
                break;
            }
            curr = entry.parent_id;
            steps += 1;
        }

        let root_path = self
            .volumes
            .get(start_entry.volume_id as usize)
            .map(|v| v.root_path.as_str())
            .unwrap_or("");
        let sep = if root_path.contains('\\') || root_path.as_bytes().get(1) == Some(&b':') {
            '\\'
        } else {
            '/'
        };

        out.push_str(root_path);

        let chain: &[EntryId] = match overflow_chain {
            Some(ref v) => v.as_slice(),
            None => &stack_chain[..stack_len],
        };

        for &node_id in chain.iter().rev() {
            let part = self.name(node_id);
            if part.is_empty() {
                continue;
            }
            if !out.is_empty() && !out.ends_with('\\') && !out.ends_with('/') {
                out.push(sep);
            }
            out.push_str(part);
        }
    }

    /// Computes resident memory / mapped byte footprint across backing arrays.
    pub fn memory_usage_bytes(&self) -> usize {
        let backing_bytes = match &self.backing {
            IndexBacking::Owned {
                entries,
                name_pool,
                name_fold_pool,
                sizes,
                mtimes,
            } => {
                entries.capacity() * std::mem::size_of::<HotEntry>()
                    + name_pool.capacity()
                    + name_fold_pool.capacity()
                    + sizes.capacity() * std::mem::size_of::<u64>()
                    + mtimes.capacity() * std::mem::size_of::<i64>()
            }
            IndexBacking::Mapped(m) => m.mmap.len(),
        };
        let volumes_bytes = self.volumes.capacity() * std::mem::size_of::<VolumeInfo>()
            + self
                .volumes
                .iter()
                .map(|v| v.root_path.capacity() + v.label.capacity() + v.fs_type.capacity())
                .sum::<usize>();
        backing_bytes + volumes_bytes + self.ext_interner.memory_usage_bytes()
    }

    /// Returns high-level statistics about entries and memory efficiency.
    pub fn stats(&self) -> IndexStats {
        let entries = self.entries();
        let total = entries.len();
        let dirs = entries
            .iter()
            .filter(|e| EntryFlags::from_bits(e.flags).is_dir())
            .count();
        let files = total.saturating_sub(dirs);
        let mem = self.memory_usage_bytes();
        let bpe = if total > 0 {
            mem as f64 / total as f64
        } else {
            0.0
        };
        IndexStats {
            total_entries: total,
            directories: dirs,
            files,
            unique_extensions: self.ext_interner.len(),
            memory_bytes: mem,
            bytes_per_entry: bpe,
        }
    }
}
