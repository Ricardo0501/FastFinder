//! Relevance scoring with prefix/word-boundary boosts and noise deprioritization.

use ff_core::{EntryFlags, EntryId, ROOT_PARENT};
use ff_index::{FileIndex, HotEntry};

const NOISE_DIRS: &[&[u8]] = &[
    b"node_modules",
    b".git",
    b"target",
    b"__pycache__",
    b"appdata",
];

/// Computes an integer relevance score for a matching entry.
#[inline]
pub fn score_match(
    index: &FileIndex,
    entry: &HotEntry,
    first_substring_folded: Option<&[u8]>,
    match_pos: Option<usize>,
    fuzzy_score: Option<u16>,
    query_mentions_noise: bool,
) -> i32 {
    let mut score: i32 = 100;
    let folded = index.folded_name_for(entry);

    if let Some(needle) = first_substring_folded {
        if folded == needle {
            score += 1000;
        } else if let Some(pos) = match_pos {
            if pos == 0 {
                score += 500;
            } else if is_word_boundary(folded, pos) {
                score += 250;
            } else {
                score += 100;
            }
        }
        // Shorter filenames matching the query are typically more relevant.
        let len_penalty = (folded.len().min(120) / 3) as i32;
        score -= len_penalty;
    } else if let Some(fs) = fuzzy_score {
        score += (fs as i32).min(900);
    }

    if EntryFlags::from_bits(entry.flags).is_dir() {
        score += 25;
    }

    if !query_mentions_noise && is_noisy_entry(index, entry, folded) {
        score -= 200;
    }

    score
}

#[inline]
fn is_word_boundary(folded: &[u8], pos: usize) -> bool {
    let Some(&prev) = pos.checked_sub(1).and_then(|i| folded.get(i)) else {
        return true;
    };
    matches!(prev, b'_' | b'-' | b'.' | b' ' | b'(' | b'[')
}

#[inline]
fn is_noisy_entry(index: &FileIndex, entry: &HotEntry, folded_name: &[u8]) -> bool {
    if NOISE_DIRS.contains(&folded_name) {
        return true;
    }
    if entry.parent_id != ROOT_PARENT {
        if let Some(parent) = index.get_hot(entry.parent_id) {
            let parent_name = index.folded_name_for(parent);
            if NOISE_DIRS.contains(&parent_name) {
                return true;
            }
        }
    }
    false
}

/// Helper to check whether `id` is a valid, non-deleted, non-root entry.
#[inline]
pub fn is_searchable_entry(id: EntryId, entry: &HotEntry) -> bool {
    let _ = id;
    let flags = EntryFlags::from_bits(entry.flags);
    !(entry.parent_id == ROOT_PARENT && entry.name_len == 0) && !flags.is_deleted()
}
