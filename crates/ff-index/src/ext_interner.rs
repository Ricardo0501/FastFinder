//! Extension interner mapping unique extensions to compact `u16` IDs
//! and precomputed semantic `FileCategory` tags.

use ff_core::{ExtId, FileCategory, NO_EXT};
use rustc_hash::FxHashMap;

/// Interns lowercased file extensions (`"rs"`, `"pdf"`) into `u16` IDs.
#[derive(Debug, Clone)]
pub struct ExtInterner {
    id_to_ext: Vec<Box<str>>,
    ext_to_id: FxHashMap<Box<str>, ExtId>,
    category_by_ext: Vec<FileCategory>,
}

impl Default for ExtInterner {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtInterner {
    /// Creates a new interner with `NO_EXT` (`0`) pre-populated as `""`.
    pub fn new() -> Self {
        let mut ext_to_id = FxHashMap::default();
        let empty: Box<str> = "".into();
        ext_to_id.insert(empty.clone(), NO_EXT);
        Self {
            id_to_ext: vec![empty],
            ext_to_id,
            category_by_ext: vec![FileCategory::Other],
        }
    }

    /// Interns `ext` (case-insensitively) and returns its compact `ExtId`.
    pub fn intern(&mut self, ext: &str) -> ExtId {
        if ext.is_empty() {
            return NO_EXT;
        }
        let lower = ext.to_ascii_lowercase();
        if let Some(&id) = self.ext_to_id.get(lower.as_str()) {
            return id;
        }
        let Ok(next_id) = ExtId::try_from(self.id_to_ext.len()) else {
            return NO_EXT;
        };
        let boxed: Box<str> = lower.into_boxed_str();
        let category = FileCategory::from_ext(&boxed);
        self.id_to_ext.push(boxed.clone());
        self.ext_to_id.insert(boxed, next_id);
        self.category_by_ext.push(category);
        next_id
    }

    /// Looks up an already-interned extension ID without mutating state.
    #[inline]
    pub fn lookup(&self, ext: &str) -> Option<ExtId> {
        if ext.is_empty() {
            return Some(NO_EXT);
        }
        if ext.bytes().all(|b| !b.is_ascii_uppercase()) {
            self.ext_to_id.get(ext).copied()
        } else {
            let lower = ext.to_ascii_lowercase();
            self.ext_to_id.get(lower.as_str()).copied()
        }
    }

    /// Returns the extension string for `id` (empty string for `NO_EXT`).
    #[inline]
    pub fn get(&self, id: ExtId) -> &str {
        self.id_to_ext
            .get(id as usize)
            .map(|s| s.as_ref())
            .unwrap_or("")
    }

    /// Returns the precomputed `FileCategory` for `id`.
    #[inline]
    pub fn category(&self, id: ExtId) -> FileCategory {
        self.category_by_ext
            .get(id as usize)
            .copied()
            .unwrap_or(FileCategory::Other)
    }

    /// Number of unique extensions stored (including `NO_EXT`).
    #[inline]
    pub fn len(&self) -> usize {
        self.id_to_ext.len()
    }

    /// Returns `true` if only `NO_EXT` is present.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.id_to_ext.len() <= 1
    }

    /// Releases excess capacity after index construction completes.
    pub fn shrink_to_fit(&mut self) {
        self.id_to_ext.shrink_to_fit();
        self.ext_to_id.shrink_to_fit();
        self.category_by_ext.shrink_to_fit();
    }

    /// Exports ordered extensions (`id_to_ext`) for snapshot serialization.
    pub fn export_ordered(&self) -> Vec<String> {
        self.id_to_ext.iter().map(|s| s.to_string()).collect()
    }

    /// Reconstructs an `ExtInterner` from an ordered list saved in a snapshot.
    pub fn from_ordered(exts: Vec<String>) -> Self {
        if exts.is_empty() {
            return Self::new();
        }
        let mut id_to_ext = Vec::with_capacity(exts.len());
        let mut ext_to_id = FxHashMap::default();
        ext_to_id.reserve(exts.len());
        let mut category_by_ext = Vec::with_capacity(exts.len());

        for (idx, ext) in exts.into_iter().enumerate() {
            let boxed: Box<str> = ext.into_boxed_str();
            let category = if idx == NO_EXT as usize || boxed.is_empty() {
                FileCategory::Other
            } else {
                FileCategory::from_ext(&boxed)
            };
            if let Ok(id) = ExtId::try_from(idx) {
                ext_to_id.insert(boxed.clone(), id);
            }
            id_to_ext.push(boxed);
            category_by_ext.push(category);
        }

        Self {
            id_to_ext,
            ext_to_id,
            category_by_ext,
        }
    }

    /// Approximate heap memory consumed by the interner in bytes.
    pub fn memory_usage_bytes(&self) -> usize {
        let vec_mem = self.id_to_ext.capacity() * std::mem::size_of::<Box<str>>()
            + self.category_by_ext.capacity() * std::mem::size_of::<FileCategory>();
        let str_bytes: usize = self.id_to_ext.iter().map(|s| s.len() * 2).sum();
        let map_mem = self.ext_to_id.capacity()
            * (std::mem::size_of::<Box<str>>() + std::mem::size_of::<ExtId>() + 8);
        vec_mem + str_bytes + map_mem
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interner_deduplicates_case_insensitively() {
        let mut interner = ExtInterner::new();
        assert_eq!(interner.intern(""), NO_EXT);
        let a = interner.intern("RS");
        let b = interner.intern("rs");
        assert_eq!(a, b);
        assert_ne!(a, NO_EXT);
        assert_eq!(interner.get(a), "rs");
        assert_eq!(interner.category(a), FileCategory::Code);
        assert_eq!(interner.lookup("Rs"), Some(a));
        assert_eq!(interner.lookup("unknown"), None);
    }
}
