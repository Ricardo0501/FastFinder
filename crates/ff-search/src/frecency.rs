//! Persistent Frecency (Frequency + Recency) ranking store with O(1) basename gating.

use ff_index::live::normalize_path_key;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

const MAX_ENTRIES: usize = 2_000;
const PRUNE_TARGET: usize = 1_600;
const HALF_LIFE_SECS: f64 = 7.0 * 86_400.0;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct FrecencyEntry {
    pub opens: u32,
    pub last_opened_secs: i64,
}

/// Tracks recently/frequently opened file paths and provides zero-allocation basename gating.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FrecencyStore {
    entries: FxHashMap<String, FrecencyEntry>,
    #[serde(skip)]
    hot_basenames: FxHashSet<Vec<u8>>,
}

impl FrecencyStore {
    /// Creates an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if no entries have been recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Loads persisted frecency data from `path`, returning an empty store if missing or invalid.
    pub fn load_from_file(path: &Path) -> Self {
        let Ok(file) = File::open(path) else {
            return Self::new();
        };
        let Ok(mut store) = serde_json::from_reader::<_, Self>(file) else {
            return Self::new();
        };
        store.rebuild_hot_basenames();
        store
    }

    /// Persists frecency data atomically via a `.tmp` sibling file.
    pub fn save_to_file(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let tmp = path.with_extension("json.tmp");
        {
            let file = File::create(&tmp)?;
            let writer = BufWriter::new(file);
            serde_json::to_writer(writer, self).map_err(std::io::Error::other)?;
        }
        if let Err(err) = fs::rename(&tmp, path) {
            if path.exists() {
                fs::remove_file(path)?;
                fs::rename(&tmp, path)?;
            } else {
                return Err(err);
            }
        }
        Ok(())
    }

    /// Records a file/folder open event at `now_secs` Unix timestamp.
    pub fn record_open(&mut self, path: &str, now_secs: i64) {
        let key = normalize_path_key(path);
        if key.is_empty() {
            return;
        }
        let entry = self.entries.entry(key.clone()).or_insert(FrecencyEntry {
            opens: 0,
            last_opened_secs: now_secs,
        });
        entry.opens = entry.opens.saturating_add(1);
        entry.last_opened_secs = now_secs.max(entry.last_opened_secs);

        if self.entries.len() > MAX_ENTRIES {
            let mut ranked: Vec<(String, i64)> = self
                .entries
                .iter()
                .map(|(k, v)| (k.clone(), v.last_opened_secs))
                .collect();
            ranked.sort_unstable_by_key(|a| std::cmp::Reverse(a.1));
            ranked.truncate(PRUNE_TARGET);
            let keep: FxHashSet<String> = ranked.into_iter().map(|(k, _)| k).collect();
            self.entries.retain(|k, _| keep.contains(k));
            self.rebuild_hot_basenames();
        } else {
            insert_basename(&mut self.hot_basenames, &key);
        }
    }

    /// Fast O(1) gate checked in the search hot-loop before ever resolving a full path.
    #[inline]
    pub fn might_match_basename(&self, folded_name: &[u8]) -> bool {
        self.hot_basenames.contains(folded_name)
    }

    /// Computes a clamped `0..=800` relevance score boost with 7-day half-life decay.
    pub fn boost_for_path(&self, path: &str, now_secs: i64) -> i32 {
        let key = normalize_path_key(path);
        let Some(entry) = self.entries.get(&key) else {
            return 0;
        };
        let age_secs = (now_secs - entry.last_opened_secs).max(0) as f64;
        let decay = 0.5_f64.powf(age_secs / HALF_LIFE_SECS);
        let raw = (entry.opens as f64) * 120.0 * decay;
        (raw.round() as i32).clamp(0, 800)
    }

    fn rebuild_hot_basenames(&mut self) {
        self.hot_basenames.clear();
        for key in self.entries.keys() {
            insert_basename(&mut self.hot_basenames, key);
        }
    }
}

fn insert_basename(set: &mut FxHashSet<Vec<u8>>, norm_path: &str) {
    let base = norm_path.rsplit(['\\', '/']).next().unwrap_or(norm_path);
    if !base.is_empty() {
        let folded: Vec<u8> = base
            .as_bytes()
            .iter()
            .map(|b| b.to_ascii_lowercase())
            .collect();
        set.insert(folded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frecency_decays_gates_basenames_and_persists() {
        let mut store = FrecencyStore::new();
        let now = 1_770_000_000i64;
        store.record_open("C:\\Proyectos\\FastFinder\\README.md", now);
        store.record_open("C:\\Proyectos\\FastFinder\\README.md", now + 10);
        store.record_open("C:\\Temp\\old.md", now - 21 * 86_400);

        assert!(store.might_match_basename(b"readme.md"));
        assert!(!store.might_match_basename(b"unrelated.txt"));

        let b_recent = store.boost_for_path("c:/proyectos/fastfinder/README.md", now + 20);
        let b_old = store.boost_for_path("C:\\Temp\\old.md", now + 20);
        assert!(b_recent > b_old);
        assert!(b_recent >= 200);

        let path = std::env::temp_dir().join(format!("ff_frecency_{}.json", std::process::id()));
        store.save_to_file(&path).expect("save frecency");
        let loaded = FrecencyStore::load_from_file(&path);
        assert!(loaded.might_match_basename(b"readme.md"));
        assert_eq!(
            loaded.boost_for_path("C:\\Proyectos\\FastFinder\\README.md", now + 20),
            b_recent
        );
        let _ = fs::remove_file(&path);
    }
}
