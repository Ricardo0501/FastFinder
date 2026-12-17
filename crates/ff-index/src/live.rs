//! Lock-free `LiveIndex` backed by `ArcSwap<LiveSnapshot>` for real-time
//! creates, renames, and deletes without blocking concurrent searches.

use crate::builder::IndexBuilder;
use crate::soa::FileIndex;
use arc_swap::ArcSwap;
use ff_core::{EntryFlags, EntryId, FfResult, FsEvent, ScannedRecord, VolumeId, VolumeInfo};
use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

/// Immutable snapshot read wait-free by search threads.
#[derive(Debug)]
pub struct LiveSnapshot {
    pub base: Arc<FileIndex>,
    pub overlay: Arc<FileIndex>,
    pub tombstones: Arc<FxHashSet<EntryId>>,
    pub removed_dir_prefixes: Arc<Vec<String>>,
    pub delta_count: u64,
}

#[derive(Clone, Debug)]
struct OverlayItem {
    volume_id: VolumeId,
    path: String,
    is_dir: bool,
    flags: EntryFlags,
    size: u64,
    mtime_secs: i64,
}

struct LiveWriterState {
    overlay_items: FxHashMap<String, OverlayItem>,
    tombstones: FxHashSet<EntryId>,
    removed_dir_prefixes: Vec<String>,
    delta_count: u64,
}

/// Thread-safe live index wrapping an immutable `base` (`Owned` or `Mapped`)
/// plus a compact delta overlay swapped atomically via `ArcSwap`.
pub struct LiveIndex {
    snapshot: ArcSwap<LiveSnapshot>,
    writer: Mutex<LiveWriterState>,
}

impl LiveIndex {
    /// Wraps `base` in a `LiveIndex` with an empty overlay.
    pub fn new(base: FileIndex) -> Self {
        let base_arc = Arc::new(base);
        let initial = Arc::new(LiveSnapshot {
            base: Arc::clone(&base_arc),
            overlay: Arc::new(empty_overlay_like(&base_arc)),
            tombstones: Arc::new(FxHashSet::default()),
            removed_dir_prefixes: Arc::new(Vec::new()),
            delta_count: 0,
        });
        Self {
            snapshot: ArcSwap::from(initial),
            writer: Mutex::new(LiveWriterState {
                overlay_items: FxHashMap::default(),
                tombstones: FxHashSet::default(),
                removed_dir_prefixes: Vec::new(),
                delta_count: 0,
            }),
        }
    }

    /// Returns a wait-free consistent handle to the current index snapshot.
    #[inline]
    pub fn snapshot(&self) -> Arc<LiveSnapshot> {
        self.snapshot.load_full()
    }

    /// Applies a batch of incremental `FsEvent`s and publishes a new snapshot atomically.
    pub fn apply_events(&self, events: &[FsEvent]) -> usize {
        if events.is_empty() {
            return 0;
        }

        let current = self.snapshot.load();
        let base = Arc::clone(&current.base);
        let mut state = self.writer.lock();
        let mut path_buf = String::with_capacity(256);
        let mut applied = 0usize;

        for event in events {
            match event {
                FsEvent::Upsert {
                    volume_id,
                    path,
                    is_dir,
                    flags,
                    size,
                    mtime_secs,
                    ..
                } => {
                    let key = normalize_path_key(path);
                    for id in find_base_entries_by_path(&base, path, &mut path_buf) {
                        state.tombstones.insert(id);
                    }
                    let mut final_flags = *flags;
                    if *is_dir {
                        final_flags = final_flags.with(EntryFlags::IS_DIR);
                    }
                    state.overlay_items.insert(
                        key,
                        OverlayItem {
                            volume_id: *volume_id,
                            path: path.clone(),
                            is_dir: *is_dir,
                            flags: final_flags,
                            size: if *is_dir { 0 } else { *size },
                            mtime_secs: *mtime_secs,
                        },
                    );
                    applied += 1;
                }
                FsEvent::Remove { path, is_dir, .. } => {
                    let key = normalize_path_key(path);
                    for id in find_base_entries_by_path(&base, path, &mut path_buf) {
                        state.tombstones.insert(id);
                    }
                    state.overlay_items.remove(&key);
                    if *is_dir {
                        let prefix = ensure_trailing_sep(&key);
                        state
                            .overlay_items
                            .retain(|k, _| !k.starts_with(prefix.as_str()));
                        if !state.removed_dir_prefixes.contains(&prefix) {
                            state.removed_dir_prefixes.push(prefix);
                        }
                    }
                    applied += 1;
                }
                FsEvent::Renamed {
                    volume_id,
                    old_path,
                    new_path,
                    is_dir,
                    flags,
                    size,
                    mtime_secs,
                    ..
                } => {
                    let old_key = normalize_path_key(old_path);
                    for id in find_base_entries_by_path(&base, old_path, &mut path_buf) {
                        state.tombstones.insert(id);
                    }
                    state.overlay_items.remove(&old_key);
                    if *is_dir {
                        let old_prefix = ensure_trailing_sep(&old_key);
                        state
                            .overlay_items
                            .retain(|k, _| !k.starts_with(old_prefix.as_str()));
                        if !state.removed_dir_prefixes.contains(&old_prefix) {
                            state.removed_dir_prefixes.push(old_prefix);
                        }
                    }

                    let new_key = normalize_path_key(new_path);
                    for id in find_base_entries_by_path(&base, new_path, &mut path_buf) {
                        state.tombstones.insert(id);
                    }
                    let mut final_flags = *flags;
                    if *is_dir {
                        final_flags = final_flags.with(EntryFlags::IS_DIR);
                    }
                    state.overlay_items.insert(
                        new_key,
                        OverlayItem {
                            volume_id: *volume_id,
                            path: new_path.clone(),
                            is_dir: *is_dir,
                            flags: final_flags,
                            size: if *is_dir { 0 } else { *size },
                            mtime_secs: *mtime_secs,
                        },
                    );
                    applied += 1;
                }
                FsEvent::RescanRequired { .. } => {}
            }
        }

        if applied == 0 {
            return 0;
        }

        state.delta_count += applied as u64;
        let overlay = Arc::new(build_overlay(&base, &state.overlay_items));

        self.snapshot.store(Arc::new(LiveSnapshot {
            base,
            overlay,
            tombstones: Arc::new(state.tombstones.clone()),
            removed_dir_prefixes: Arc::new(state.removed_dir_prefixes.clone()),
            delta_count: state.delta_count,
        }));

        applied
    }

    /// Merges `base` (excluding tombstoned entries) and `overlay` into a clean unified `FileIndex`.
    pub fn compact(&self) -> FfResult<Arc<FileIndex>> {
        let mut state = self.writer.lock();
        let snap = self.snapshot.load_full();

        let estimated = snap
            .base
            .len()
            .saturating_sub(state.tombstones.len())
            .saturating_add(snap.overlay.len());
        let mut builder = IndexBuilder::with_capacity(estimated);

        for (vol_idx, vol) in snap.base.volumes().iter().enumerate() {
            let root_native = 1_000_000_000u64 + vol_idx as u64;
            builder.add_volume(vol.clone(), root_native);
        }
        if snap.base.volumes().is_empty() {
            builder.add_volume(default_volume(), 1_000_000_000u64);
        }

        let mut path_buf = String::with_capacity(256);

        // Copy non-tombstoned base entries.
        let base_entries = snap.base.entries();
        for (idx, entry) in base_entries.iter().enumerate() {
            let id = idx as EntryId;
            if entry.name_len == 0 && entry.parent_id == ff_core::ROOT_PARENT {
                continue;
            }
            if state.tombstones.contains(&id) {
                continue;
            }
            if !state.removed_dir_prefixes.is_empty() {
                snap.base.resolve_path(id, &mut path_buf);
                let norm = normalize_path_key(&path_buf);
                if state
                    .removed_dir_prefixes
                    .iter()
                    .any(|p| norm.starts_with(p.as_str()))
                {
                    continue;
                }
            }
            let parent_native = if entry.parent_id == ff_core::ROOT_PARENT
                || snap
                    .base
                    .get_hot(entry.parent_id)
                    .is_some_and(|p| p.name_len == 0 && p.parent_id == ff_core::ROOT_PARENT)
            {
                1_000_000_000u64 + entry.volume_id as u64
            } else {
                entry.parent_id as u64
            };
            builder.push_record(ScannedRecord {
                volume_id: entry.volume_id,
                native_id: id as u64,
                native_parent_id: parent_native,
                name: snap.base.name_for(entry),
                flags: EntryFlags::from_bits(entry.flags),
                size: snap.base.size(id),
                mtime_secs: snap.base.mtime(id),
            });
        }

        // Append non-synthetic overlay entries.
        let overlay_offset = (base_entries.len() as u64) + 10_000;
        let mut dir_ids: FxHashMap<(VolumeId, String), u64> = FxHashMap::default();
        let mut next_id = overlay_offset;

        // First register base directory paths? Even simpler: emit overlay items by path using
        // deterministic overlay synthetic parent anchors if parent isn't already known.
        let mut items: Vec<&OverlayItem> = state.overlay_items.values().collect();
        items.sort_by_key(|it| (!it.is_dir, it.path.len()));

        for item in items {
            emit_path_item(
                &mut builder,
                snap.base.volumes(),
                item,
                &mut dir_ids,
                &mut next_id,
                true,
            );
        }

        let new_base = Arc::new(builder.finish());
        state.overlay_items.clear();
        state.tombstones.clear();
        state.removed_dir_prefixes.clear();
        state.delta_count = 0;

        let new_snap = Arc::new(LiveSnapshot {
            base: Arc::clone(&new_base),
            overlay: Arc::new(empty_overlay_like(&new_base)),
            tombstones: Arc::new(FxHashSet::default()),
            removed_dir_prefixes: Arc::new(Vec::new()),
            delta_count: 0,
        });
        self.snapshot.store(new_snap);

        Ok(new_base)
    }
}

fn empty_overlay_like(base: &FileIndex) -> FileIndex {
    let mut builder = IndexBuilder::new();
    for (idx, vol) in base.volumes().iter().enumerate() {
        builder.add_volume(vol.clone(), 1 + idx as u64);
    }
    if base.volumes().is_empty() {
        builder.add_volume(default_volume(), 1);
    }
    builder.finish()
}

fn default_volume() -> VolumeInfo {
    VolumeInfo {
        id: 0,
        root_path: if cfg!(windows) {
            "C:\\".into()
        } else {
            "/".into()
        },
        label: "Local".into(),
        fs_type: "FS".into(),
        is_ntfs: false,
    }
}

fn build_overlay(base: &FileIndex, items_map: &FxHashMap<String, OverlayItem>) -> FileIndex {
    let mut builder = IndexBuilder::with_capacity(items_map.len() * 2 + 8);
    for (idx, vol) in base.volumes().iter().enumerate() {
        builder.add_volume(vol.clone(), 1 + idx as u64);
    }
    if base.volumes().is_empty() {
        builder.add_volume(default_volume(), 1);
    }

    let mut dir_ids: FxHashMap<(VolumeId, String), u64> = FxHashMap::default();
    let mut next_id = 100_000u64;

    let mut items: Vec<&OverlayItem> = items_map.values().collect();
    items.sort_by_key(|it| (!it.is_dir, it.path.len()));

    for item in items {
        emit_path_item(
            &mut builder,
            base.volumes(),
            item,
            &mut dir_ids,
            &mut next_id,
            false,
        );
    }

    builder.finish()
}

fn emit_path_item(
    builder: &mut IndexBuilder,
    volumes: &[VolumeInfo],
    item: &OverlayItem,
    dir_ids: &mut FxHashMap<(VolumeId, String), u64>,
    next_id: &mut u64,
    compacting: bool,
) {
    let root_native_base = if compacting { 1_000_000_000u64 } else { 1u64 };
    let (vol_id, rel) = split_volume_and_rel(volumes, item.volume_id, &item.path);
    let root_native = root_native_base + vol_id as u64;

    let parts: Vec<&str> = rel.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return;
    }

    let mut parent_native = root_native;
    let mut acc_path = String::new();

    for (idx, &part) in parts.iter().enumerate() {
        if !acc_path.is_empty() {
            acc_path.push('/');
        }
        acc_path.push_str(&part.to_lowercase());

        let is_last = idx + 1 == parts.len();
        if !is_last {
            if let Some(&existing_id) = dir_ids.get(&(vol_id, acc_path.clone())) {
                parent_native = existing_id;
            } else {
                let syn_id = *next_id;
                *next_id += 1;
                dir_ids.insert((vol_id, acc_path.clone()), syn_id);
                builder.push_record(ScannedRecord {
                    volume_id: vol_id,
                    native_id: syn_id,
                    native_parent_id: parent_native,
                    name: part,
                    flags: EntryFlags::NONE
                        .with(EntryFlags::IS_DIR)
                        .with(EntryFlags::IS_DELETED),
                    size: 0,
                    mtime_secs: 0,
                });
                parent_native = syn_id;
            }
        } else {
            let id = if item.is_dir {
                if let Some(&existing) = dir_ids.get(&(vol_id, acc_path.clone())) {
                    existing
                } else {
                    let nid = *next_id;
                    *next_id += 1;
                    dir_ids.insert((vol_id, acc_path.clone()), nid);
                    nid
                }
            } else {
                let nid = *next_id;
                *next_id += 1;
                nid
            };

            builder.push_record(ScannedRecord {
                volume_id: vol_id,
                native_id: id,
                native_parent_id: parent_native,
                name: part,
                flags: item.flags,
                size: item.size,
                mtime_secs: item.mtime_secs,
            });
        }
    }
}

fn split_volume_and_rel<'a>(
    volumes: &[VolumeInfo],
    hint_vol: VolumeId,
    full_path: &'a str,
) -> (VolumeId, &'a str) {
    let norm_full = normalize_path_key(full_path);
    if let Some(v) = volumes.get(hint_vol as usize) {
        let norm_root = normalize_path_key(&v.root_path);
        if norm_full.starts_with(&norm_root) {
            if let Some(rest) = full_path.get(v.root_path.len()..) {
                return (hint_vol, rest);
            }
        }
    }
    for (idx, v) in volumes.iter().enumerate() {
        let norm_root = normalize_path_key(&v.root_path);
        if norm_full.starts_with(&norm_root) {
            if let Some(rest) = full_path.get(v.root_path.len()..) {
                return (idx as VolumeId, rest);
            }
        }
    }
    (
        hint_vol.min(volumes.len().saturating_sub(1) as VolumeId),
        full_path,
    )
}

fn find_base_entries_by_path(
    base: &FileIndex,
    target_path: &str,
    scratch: &mut String,
) -> Vec<EntryId> {
    let mut matches = Vec::new();
    let basename = target_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(target_path);
    if basename.is_empty() {
        return matches;
    }

    let base_folded: Vec<u8> = basename
        .as_bytes()
        .iter()
        .map(|b| b.to_ascii_lowercase())
        .collect();
    let target_norm = normalize_path_key(target_path);

    for (idx, entry) in base.entries().iter().enumerate() {
        if entry.name_len as usize != base_folded.len() {
            continue;
        }
        if base.folded_name_for(entry) != base_folded.as_slice() {
            continue;
        }
        let id = idx as EntryId;
        base.resolve_path(id, scratch);
        if normalize_path_key(scratch) == target_norm {
            matches.push(id);
        }
    }
    matches
}

/// Normalizes a path string for case-insensitive/separator-consistent lookup.
pub fn normalize_path_key(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch == '/' {
            out.push('\\');
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

fn ensure_trailing_sep(norm_key: &str) -> String {
    if norm_key.ends_with('\\') {
        norm_key.to_string()
    } else {
        format!("{norm_key}\\")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_live() -> LiveIndex {
        let mut b = IndexBuilder::new();
        let vol = b.add_volume(
            VolumeInfo {
                id: 0,
                root_path: "C:\\".into(),
                label: "Win".into(),
                fs_type: "NTFS".into(),
                is_ntfs: true,
            },
            5,
        );
        b.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 10,
            native_parent_id: 5,
            name: "Proyectos",
            flags: EntryFlags::NONE.with(EntryFlags::IS_DIR),
            size: 0,
            mtime_secs: 100,
        });
        b.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 11,
            native_parent_id: 10,
            name: "old_file.txt",
            flags: EntryFlags::NONE,
            size: 50,
            mtime_secs: 100,
        });
        LiveIndex::new(b.finish())
    }

    #[test]
    fn applies_upsert_rename_remove_and_compacts() {
        let live = sample_live();

        live.apply_events(&[
            FsEvent::Upsert {
                volume_id: 0,
                path: "C:\\Proyectos\\nuevo.rs".into(),
                is_dir: false,
                flags: EntryFlags::NONE,
                size: 1234,
                mtime_secs: 200,
                next_usn: Some(1),
            },
            FsEvent::Renamed {
                volume_id: 0,
                old_path: "C:\\Proyectos\\old_file.txt".into(),
                new_path: "C:\\Proyectos\\renamed.txt".into(),
                is_dir: false,
                flags: EntryFlags::NONE,
                size: 50,
                mtime_secs: 201,
                next_usn: Some(2),
            },
        ]);

        let snap = live.snapshot();
        assert_eq!(snap.tombstones.len(), 1);
        assert_eq!(snap.delta_count, 2);

        let compacted = live.compact().expect("compacts cleanly");
        let names: Vec<String> = (0..compacted.len() as EntryId)
            .map(|id| compacted.name(id).to_string())
            .collect();
        assert!(names.iter().any(|n| n == "nuevo.rs"));
        assert!(names.iter().any(|n| n == "renamed.txt"));
        assert!(!names.iter().any(|n| n == "old_file.txt"));
    }
}
