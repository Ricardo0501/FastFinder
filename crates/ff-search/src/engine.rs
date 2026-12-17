//! Parallel search execution with bounded top-K selection, live delta merging,
//! Frecency ranking, scoped `content:` scanning, and atomic cancellation.

use crate::compiled::{CompiledClause, CompiledQuery, CompiledTerm, ContentPredicate};
use crate::frecency::FrecencyStore;
use crate::scoring::{is_searchable_entry, score_match};
use ff_core::{EntryFlags, EntryId, FileCategory};
use ff_index::live::normalize_path_key;
use ff_index::{FileIndex, HotEntry, LiveSnapshot};
use ff_query::Query;
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering as CmpOrdering;
use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const CHUNK_SIZE: usize = 16_384;
const MAX_CONTENT_CANDIDATES: usize = 5_000;
const MAX_CONTENT_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_CONTENT_FILTER_SIZE: u64 = 4 * 1024 * 1024;

/// Result ordering mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortMode {
    #[default]
    Relevance,
    NameAsc,
    SizeDesc,
    ModifiedDesc,
}

/// Search execution parameters.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchOptions {
    pub offset: usize,
    pub limit: usize,
    pub sort: SortMode,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: 50,
            sort: SortMode::Relevance,
        }
    }
}

/// Single resolved hit ready for UI or CLI presentation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub entry_id: EntryId,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub mtime_secs: i64,
    pub is_dir: bool,
    pub score: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

/// Response returned by `SearchEngine::search` or `SearchEngine::search_live`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResponse {
    pub total_hits: usize,
    pub elapsed_us: u64,
    pub cancelled: bool,
    pub hits: Vec<SearchHit>,
}

#[derive(Clone, Copy, Debug)]
struct Candidate {
    entry_id: EntryId,
    from_overlay: bool,
    score: i32,
    size: u64,
    mtime: i64,
    name_len: u16,
}

struct ThreadScratch {
    matcher: Matcher,
    utf32_buf: Vec<char>,
    path_buf: String,
}

impl ThreadScratch {
    fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT),
            utf32_buf: Vec::with_capacity(128),
            path_buf: String::with_capacity(256),
        }
    }
}

struct ContentScratch {
    raw: Vec<u8>,
    folded: Vec<u8>,
}

impl ContentScratch {
    fn new() -> Self {
        Self {
            raw: Vec::with_capacity(64 * 1024),
            folded: Vec::with_capacity(64 * 1024),
        }
    }
}

struct TopKBuffer {
    items: Vec<Candidate>,
    keep: usize,
    sort: SortMode,
}

impl TopKBuffer {
    fn new(keep: usize, sort: SortMode) -> Self {
        Self {
            items: Vec::with_capacity((keep * 2).max(64)),
            keep,
            sort,
        }
    }

    #[inline]
    fn push(&mut self, c: Candidate, base: &FileIndex, overlay: Option<&FileIndex>) {
        if self.keep == 0 {
            return;
        }
        self.items.push(c);
        if self.items.len() >= (self.keep * 2).max(128) {
            self.compact(base, overlay);
        }
    }

    fn compact(&mut self, base: &FileIndex, overlay: Option<&FileIndex>) {
        if self.items.len() <= self.keep {
            self.sort_all(base, overlay);
            return;
        }
        let sort = self.sort;
        self.items.select_nth_unstable_by(self.keep, |a, b| {
            compare_candidates(a, b, sort, base, overlay)
        });
        self.items.truncate(self.keep);
        self.sort_all(base, overlay);
    }

    fn sort_all(&mut self, base: &FileIndex, overlay: Option<&FileIndex>) {
        let sort = self.sort;
        self.items
            .sort_unstable_by(|a, b| compare_candidates(a, b, sort, base, overlay));
    }
}

#[inline]
fn folded_for_candidate<'a>(
    c: &Candidate,
    base: &'a FileIndex,
    overlay: Option<&'a FileIndex>,
) -> &'a [u8] {
    if c.from_overlay {
        overlay.map(|o| o.folded_name(c.entry_id)).unwrap_or(&[])
    } else {
        base.folded_name(c.entry_id)
    }
}

#[inline]
fn compare_candidates(
    a: &Candidate,
    b: &Candidate,
    sort: SortMode,
    base: &FileIndex,
    overlay: Option<&FileIndex>,
) -> CmpOrdering {
    match sort {
        SortMode::Relevance => b
            .score
            .cmp(&a.score)
            .then_with(|| a.name_len.cmp(&b.name_len))
            .then_with(|| a.from_overlay.cmp(&b.from_overlay))
            .then_with(|| a.entry_id.cmp(&b.entry_id)),
        SortMode::NameAsc => folded_for_candidate(a, base, overlay)
            .cmp(folded_for_candidate(b, base, overlay))
            .then_with(|| a.entry_id.cmp(&b.entry_id)),
        SortMode::SizeDesc => b
            .size
            .cmp(&a.size)
            .then_with(|| b.score.cmp(&a.score))
            .then_with(|| a.entry_id.cmp(&b.entry_id)),
        SortMode::ModifiedDesc => b
            .mtime
            .cmp(&a.mtime)
            .then_with(|| b.score.cmp(&a.score))
            .then_with(|| a.entry_id.cmp(&b.entry_id)),
    }
}

/// Stateless search runner operating on immutable `FileIndex` or `LiveSnapshot` handles.
pub struct SearchEngine;

impl SearchEngine {
    /// Executes `query` in parallel across `index`, aborting promptly if `cancel_gen != my_gen`.
    pub fn search(
        index: &FileIndex,
        query: &Query,
        opts: &SearchOptions,
        cancel_gen: &AtomicU64,
        my_gen: u64,
    ) -> SearchResponse {
        Self::search_inner(index, None, None, query, opts, cancel_gen, my_gen, None)
    }

    /// Executes `query` across a live snapshot (`base` minus tombstones/deleted dirs + `overlay`).
    pub fn search_live(
        live: &LiveSnapshot,
        query: &Query,
        opts: &SearchOptions,
        cancel_gen: &AtomicU64,
        my_gen: u64,
    ) -> SearchResponse {
        Self::search_live_with_frecency(live, query, opts, cancel_gen, my_gen, None)
    }

    /// Executes `query` across a live snapshot with optional Frecency boost.
    pub fn search_live_with_frecency(
        live: &LiveSnapshot,
        query: &Query,
        opts: &SearchOptions,
        cancel_gen: &AtomicU64,
        my_gen: u64,
        frecency: Option<&FrecencyStore>,
    ) -> SearchResponse {
        if live.overlay.is_empty()
            && live.tombstones.is_empty()
            && live.removed_dir_prefixes.is_empty()
        {
            return Self::search_inner(
                &live.base, None, None, query, opts, cancel_gen, my_gen, frecency,
            );
        }
        Self::search_inner(
            &live.base,
            Some(live),
            Some(&live.overlay),
            query,
            opts,
            cancel_gen,
            my_gen,
            frecency,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn search_inner(
        base: &FileIndex,
        live: Option<&LiveSnapshot>,
        overlay: Option<&FileIndex>,
        query: &Query,
        opts: &SearchOptions,
        cancel_gen: &AtomicU64,
        my_gen: u64,
        frecency: Option<&FrecencyStore>,
    ) -> SearchResponse {
        let start = Instant::now();
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        if cancel_gen.load(Ordering::Relaxed) != my_gen {
            return cancelled_response(start);
        }

        let compiled_base = CompiledQuery::compile(query, base, now_secs);
        let has_content = !compiled_base.content_terms.is_empty();
        let first_sub_folded = extract_first_substring(&compiled_base);
        let keep_k = if has_content {
            MAX_CONTENT_CANDIDATES
        } else {
            opts.offset.saturating_add(opts.limit)
        };
        let total_entries = base.len();
        let cancelled = AtomicBool::new(false);
        let active_frecency = frecency.filter(|f| !f.is_empty());

        let chunk_starts: Vec<usize> = (0..total_entries).step_by(CHUNK_SIZE).collect();

        let partial = chunk_starts
            .into_par_iter()
            .map_init(ThreadScratch::new, |scratch, chunk_start| {
                if cancelled.load(Ordering::Relaxed) || cancel_gen.load(Ordering::Relaxed) != my_gen
                {
                    cancelled.store(true, Ordering::Relaxed);
                    return (0usize, Vec::new());
                }

                let chunk_end = (chunk_start + CHUNK_SIZE).min(total_entries);
                let entries = base.entries();
                let mut count = 0usize;
                let mut top = TopKBuffer::new(keep_k, opts.sort);

                for (rel_idx, entry) in entries[chunk_start..chunk_end].iter().enumerate() {
                    let entry_id = (chunk_start + rel_idx) as EntryId;
                    if !is_searchable_entry(entry_id, entry) {
                        continue;
                    }
                    if has_content {
                        let flags = EntryFlags::from_bits(entry.flags);
                        if flags.is_dir() || base.size(entry_id) > MAX_CONTENT_FILTER_SIZE {
                            continue;
                        }
                    }
                    if let Some(ls) = live {
                        if ls.tombstones.contains(&entry_id) {
                            continue;
                        }
                    }

                    if let Some((match_pos, fuzzy_score)) =
                        eval_compiled(&compiled_base, base, entry_id, entry, scratch)
                    {
                        if let Some(ls) = live {
                            if !ls.removed_dir_prefixes.is_empty() {
                                base.resolve_path(entry_id, &mut scratch.path_buf);
                                let norm = normalize_path_key(&scratch.path_buf);
                                if ls
                                    .removed_dir_prefixes
                                    .iter()
                                    .any(|p| norm.starts_with(p.as_str()))
                                {
                                    continue;
                                }
                            }
                        }

                        count += 1;
                        if keep_k > 0 {
                            let mut score = score_match(
                                base,
                                entry,
                                first_sub_folded,
                                match_pos,
                                fuzzy_score,
                                compiled_base.query_mentions_noise,
                            );
                            if let Some(fstore) = active_frecency {
                                if fstore.might_match_basename(base.folded_name_for(entry)) {
                                    base.resolve_path(entry_id, &mut scratch.path_buf);
                                    score += fstore.boost_for_path(&scratch.path_buf, now_secs);
                                }
                            }
                            top.push(
                                Candidate {
                                    entry_id,
                                    from_overlay: false,
                                    score,
                                    size: base.size(entry_id),
                                    mtime: base.mtime(entry_id),
                                    name_len: entry.name_len,
                                },
                                base,
                                overlay,
                            );
                        }
                    }
                }

                top.compact(base, overlay);
                (count, top.items)
            })
            .collect::<Vec<_>>();

        if cancelled.load(Ordering::Relaxed) || cancel_gen.load(Ordering::Relaxed) != my_gen {
            return cancelled_response(start);
        }

        let mut total_hits = 0usize;
        let mut merged = TopKBuffer::new(keep_k, opts.sort);
        for (count, items) in partial {
            total_hits += count;
            for item in items {
                merged.push(item, base, overlay);
            }
        }

        if let Some(ov) = overlay {
            if !ov.is_empty() {
                let compiled_ov = CompiledQuery::compile(query, ov, now_secs);
                let first_sub_ov = extract_first_substring(&compiled_ov);
                let mut scratch = ThreadScratch::new();
                for (idx, entry) in ov.entries().iter().enumerate() {
                    let entry_id = idx as EntryId;
                    if !is_searchable_entry(entry_id, entry) {
                        continue;
                    }
                    if has_content {
                        let flags = EntryFlags::from_bits(entry.flags);
                        if flags.is_dir() || ov.size(entry_id) > MAX_CONTENT_FILTER_SIZE {
                            continue;
                        }
                    }
                    if let Some((match_pos, fuzzy_score)) =
                        eval_compiled(&compiled_ov, ov, entry_id, entry, &mut scratch)
                    {
                        total_hits += 1;
                        if keep_k > 0 {
                            let mut score = score_match(
                                ov,
                                entry,
                                first_sub_ov,
                                match_pos,
                                fuzzy_score,
                                compiled_ov.query_mentions_noise,
                            );
                            if let Some(fstore) = active_frecency {
                                if fstore.might_match_basename(ov.folded_name_for(entry)) {
                                    ov.resolve_path(entry_id, &mut scratch.path_buf);
                                    score += fstore.boost_for_path(&scratch.path_buf, now_secs);
                                }
                            }
                            merged.push(
                                Candidate {
                                    entry_id,
                                    from_overlay: true,
                                    score,
                                    size: ov.size(entry_id),
                                    mtime: ov.mtime(entry_id),
                                    name_len: entry.name_len,
                                },
                                base,
                                overlay,
                            );
                        }
                    }
                }
            }
        }

        merged.compact(base, overlay);

        if has_content {
            return run_content_stage(
                base,
                overlay,
                merged.items,
                &compiled_base.content_terms,
                opts,
                cancel_gen,
                my_gen,
                start,
            );
        }

        let mut path_buf = String::with_capacity(256);
        let hits = merged
            .items
            .into_iter()
            .skip(opts.offset)
            .take(opts.limit)
            .map(|c| {
                let src = if c.from_overlay {
                    overlay.unwrap_or(base)
                } else {
                    base
                };
                src.resolve_path(c.entry_id, &mut path_buf);
                let flags = src
                    .get_hot(c.entry_id)
                    .map(|e| EntryFlags::from_bits(e.flags))
                    .unwrap_or(EntryFlags::NONE);
                SearchHit {
                    entry_id: c.entry_id,
                    name: src.name(c.entry_id).to_string(),
                    path: path_buf.clone(),
                    size: c.size,
                    mtime_secs: c.mtime,
                    is_dir: flags.is_dir(),
                    score: c.score,
                    snippet: None,
                }
            })
            .collect();

        SearchResponse {
            total_hits,
            elapsed_us: start.elapsed().as_micros() as u64,
            cancelled: false,
            hits,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_content_stage(
    base: &FileIndex,
    overlay: Option<&FileIndex>,
    candidates: Vec<Candidate>,
    content_terms: &[ContentPredicate],
    opts: &SearchOptions,
    cancel_gen: &AtomicU64,
    my_gen: u64,
    start: Instant,
) -> SearchResponse {
    let mut path_buf = String::with_capacity(256);
    let resolved: Vec<(Candidate, String, String)> = candidates
        .into_iter()
        .map(|c| {
            let src = if c.from_overlay {
                overlay.unwrap_or(base)
            } else {
                base
            };
            src.resolve_path(c.entry_id, &mut path_buf);
            let name = src.name(c.entry_id).to_string();
            (c, name, path_buf.clone())
        })
        .collect();

    let cancelled = AtomicBool::new(false);
    let mut matched_hits: Vec<SearchHit> = resolved
        .into_par_iter()
        .map_init(ContentScratch::new, |scratch, (c, name, path)| {
            if cancelled.load(Ordering::Relaxed) || cancel_gen.load(Ordering::Relaxed) != my_gen {
                cancelled.store(true, Ordering::Relaxed);
                return None;
            }
            let snippet = match_file_content(&path, content_terms, scratch)?;
            Some(SearchHit {
                entry_id: c.entry_id,
                name,
                path,
                size: c.size,
                mtime_secs: c.mtime,
                is_dir: false,
                score: c.score + 50,
                snippet: Some(snippet),
            })
        })
        .flatten()
        .collect();

    if cancelled.load(Ordering::Relaxed) || cancel_gen.load(Ordering::Relaxed) != my_gen {
        return cancelled_response(start);
    }

    match opts.sort {
        SortMode::Relevance => matched_hits.sort_unstable_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.name.len().cmp(&b.name.len()))
        }),
        SortMode::NameAsc => matched_hits.sort_unstable_by_key(|a| a.name.to_lowercase()),
        SortMode::SizeDesc => matched_hits.sort_unstable_by_key(|a| std::cmp::Reverse(a.size)),
        SortMode::ModifiedDesc => {
            matched_hits.sort_unstable_by_key(|a| std::cmp::Reverse(a.mtime_secs))
        }
    }

    let total_hits = matched_hits.len();
    let hits = matched_hits
        .into_iter()
        .skip(opts.offset)
        .take(opts.limit)
        .collect();

    SearchResponse {
        total_hits,
        elapsed_us: start.elapsed().as_micros() as u64,
        cancelled: false,
        hits,
    }
}

fn match_file_content(
    path: &str,
    predicates: &[ContentPredicate],
    scratch: &mut ContentScratch,
) -> Option<String> {
    let mut file = File::open(path).ok()?;
    scratch.raw.clear();
    let mut limited = (&mut file).take(MAX_CONTENT_FILE_BYTES as u64);
    limited.read_to_end(&mut scratch.raw).ok()?;

    if scratch.raw.is_empty() {
        return None;
    }
    let sniff = &scratch.raw[..scratch.raw.len().min(4096)];
    if sniff.contains(&0) {
        return None;
    }

    scratch.folded.clear();
    scratch.folded.reserve(scratch.raw.len());
    for &b in &scratch.raw {
        scratch.folded.push(b.to_ascii_lowercase());
    }

    let mut first_pos: Option<usize> = None;
    for pred in predicates {
        let found = pred.finder.find(&scratch.folded);
        if pred.negated {
            if found.is_some() {
                return None;
            }
        } else {
            let pos = found?;
            if first_pos.is_none() {
                first_pos = Some(pos);
            }
        }
    }

    let pos = first_pos.unwrap_or(0);
    Some(extract_line_snippet(&scratch.raw, pos))
}

fn extract_line_snippet(raw: &[u8], byte_pos: usize) -> String {
    let safe_pos = byte_pos.min(raw.len());
    let line_num = raw[..safe_pos].iter().filter(|&&b| b == b'\n').count() + 1;
    let line_start = raw[..safe_pos]
        .iter()
        .rposition(|&b| b == b'\n')
        .map(|i| i + 1)
        .unwrap_or(0);
    let line_end = raw[safe_pos..]
        .iter()
        .position(|&b| b == b'\n')
        .map(|i| safe_pos + i)
        .unwrap_or(raw.len());

    let line_str = String::from_utf8_lossy(&raw[line_start..line_end]);
    let trimmed = line_str.trim();
    let truncated: String = trimmed.chars().take(120).collect();
    if trimmed.chars().count() > 120 {
        format!("L{line_num}: {truncated}…")
    } else {
        format!("L{line_num}: {truncated}")
    }
}

fn cancelled_response(start: Instant) -> SearchResponse {
    SearchResponse {
        total_hits: 0,
        elapsed_us: start.elapsed().as_micros() as u64,
        cancelled: true,
        hits: Vec::new(),
    }
}

fn extract_first_substring(compiled: &CompiledQuery) -> Option<&[u8]> {
    for group in &compiled.groups {
        if group.len() == 1 && !group[0].negated {
            if let CompiledTerm::Substring { ref folded, .. } = group[0].term {
                return Some(folded.as_slice());
            }
        }
    }
    None
}

#[inline]
fn eval_compiled(
    compiled: &CompiledQuery,
    index: &FileIndex,
    entry_id: EntryId,
    entry: &HotEntry,
    scratch: &mut ThreadScratch,
) -> Option<(Option<usize>, Option<u16>)> {
    if compiled.is_empty() {
        return Some((None, None));
    }

    let mut path_resolved = false;
    let mut best_pos: Option<usize> = None;
    let mut best_fuzzy: Option<u16> = None;

    for or_group in &compiled.groups {
        let mut group_matched = false;
        for clause in or_group {
            let (matched, pos, fuzz) =
                eval_clause(clause, index, entry_id, entry, scratch, &mut path_resolved);
            if matched {
                group_matched = true;
                if best_pos.is_none() {
                    best_pos = pos;
                }
                if best_fuzzy.is_none() {
                    best_fuzzy = fuzz;
                }
                break;
            }
        }
        if !group_matched {
            return None;
        }
    }

    Some((best_pos, best_fuzzy))
}

#[inline]
fn eval_clause(
    clause: &CompiledClause,
    index: &FileIndex,
    entry_id: EntryId,
    entry: &HotEntry,
    scratch: &mut ThreadScratch,
    path_resolved: &mut bool,
) -> (bool, Option<usize>, Option<u16>) {
    let (raw_match, pos, fuzz) = match &clause.term {
        CompiledTerm::OnlyFolders => (EntryFlags::from_bits(entry.flags).is_dir(), None, None),
        CompiledTerm::OnlyFiles => (!EntryFlags::from_bits(entry.flags).is_dir(), None, None),
        CompiledTerm::ExtIds(ids) => (ids.contains(&entry.ext_id), None, None),
        CompiledTerm::Category(cat) => {
            if *cat == FileCategory::All {
                (true, None, None)
            } else {
                (index.category(entry_id) == *cat, None, None)
            }
        }
        CompiledTerm::Size(sf) => {
            if EntryFlags::from_bits(entry.flags).is_dir() {
                (false, None, None)
            } else {
                (sf.matches(index.size(entry_id)), None, None)
            }
        }
        CompiledTerm::TimeRange {
            min_inclusive,
            max_exclusive,
        } => {
            let mt = index.mtime(entry_id);
            (mt >= *min_inclusive && mt < *max_exclusive, None, None)
        }
        CompiledTerm::Substring {
            finder,
            is_ascii,
            raw_lower,
            ..
        } => {
            if *is_ascii || !EntryFlags::from_bits(entry.flags).has_non_ascii() {
                let hay = index.folded_name_for(entry);
                let found = finder.find(hay);
                (found.is_some(), found, None)
            } else {
                let hay_lower = index.name_for(entry).to_lowercase();
                let found = hay_lower.find(raw_lower.as_str());
                (found.is_some(), found, None)
            }
        }
        CompiledTerm::Fuzzy { pattern } => {
            let name = index.name_for(entry);
            let hay = Utf32Str::new(name, &mut scratch.utf32_buf);
            let score = pattern.score(hay, &mut scratch.matcher);
            match score {
                Some(s) => (true, None, Some(s.min(u16::MAX as u32) as u16)),
                None => (false, None, None),
            }
        }
        CompiledTerm::PathContains { needle_lower } => {
            if !*path_resolved {
                index.resolve_path(entry_id, &mut scratch.path_buf);
                *path_resolved = true;
            }
            let matched = scratch
                .path_buf
                .to_lowercase()
                .contains(needle_lower.as_str());
            (matched, None, None)
        }
        CompiledTerm::AlwaysTrue => (true, None, None),
    };

    if clause.negated {
        (!raw_match, None, None)
    } else {
        (raw_match, pos, fuzz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::{FsEvent, ScannedRecord, VolumeInfo};
    use ff_index::{IndexBuilder, LiveIndex};
    use ff_query::parse_query;

    fn sample_index() -> FileIndex {
        let mut b = IndexBuilder::new();
        let vol = b.add_volume(
            VolumeInfo {
                id: 0,
                root_path: "C:\\".to_string(),
                label: "Sys".to_string(),
                fs_type: "NTFS".to_string(),
                is_ntfs: true,
            },
            1,
        );

        let rows: &[(u64, u64, &str, bool, u64, i64)] = &[
            (2, 1, "Proyectos", true, 0, 1_770_000_000),
            (3, 2, "fastfinder_main.rs", false, 4_096, 1_770_000_100),
            (4, 2, "node_modules", true, 0, 1_770_000_000),
            (5, 4, "fastfinder_main.rs", false, 2_048, 1_770_000_000),
            (6, 2, "Factura_2026.PDF", false, 60_000_000, 1_770_000_200),
            (7, 2, "logo.png", false, 120_000, 1_770_000_300),
            (8, 2, "Año_Nuevo.txt", false, 512, 1_770_000_400),
            (
                9,
                2,
                "fastfinder_backup_2026.rs",
                false,
                3_000,
                1_770_000_150,
            ),
        ];

        for &(id, parent, name, is_dir, size, mtime) in rows {
            b.push_record(ScannedRecord {
                volume_id: vol,
                native_id: id,
                native_parent_id: parent,
                name,
                flags: if is_dir {
                    EntryFlags::NONE.with(EntryFlags::IS_DIR)
                } else {
                    EntryFlags::NONE
                },
                size,
                mtime_secs: mtime,
            });
        }
        b.finish()
    }

    #[test]
    fn searches_substrings_extensions_noise_and_fuzzy() {
        let index = sample_index();
        let gen = AtomicU64::new(1);

        let q = parse_query("fastfinder");
        let resp = SearchEngine::search(&index, &q, &SearchOptions::default(), &gen, 1);
        assert!(!resp.cancelled);
        assert_eq!(resp.total_hits, 3);
        assert_eq!(resp.hits[0].path, "C:\\Proyectos\\fastfinder_main.rs");

        let q2 = parse_query("ext:pdf size:>10mb");
        let resp2 = SearchEngine::search(&index, &q2, &SearchOptions::default(), &gen, 1);
        assert_eq!(resp2.total_hits, 1);
        assert_eq!(resp2.hits[0].name, "Factura_2026.PDF");

        let q3 = parse_query("año");
        let resp3 = SearchEngine::search(&index, &q3, &SearchOptions::default(), &gen, 1);
        assert_eq!(resp3.total_hits, 1);
        assert_eq!(resp3.hits[0].name, "Año_Nuevo.txt");

        let q4 = parse_query("~ffmr !path:node_modules");
        let resp4 = SearchEngine::search(&index, &q4, &SearchOptions::default(), &gen, 1);
        assert_eq!(resp4.total_hits, 1);
        assert_eq!(resp4.hits[0].path, "C:\\Proyectos\\fastfinder_main.rs");
    }

    #[test]
    fn frecency_boosts_frequently_opened_file_to_top() {
        let live = LiveIndex::new(sample_index());
        let snap = live.snapshot();
        let gen = AtomicU64::new(1);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let mut frecency = FrecencyStore::new();
        // Open the longer filename multiple times -> should overtake `fastfinder_main.rs`!
        frecency.record_open("C:\\Proyectos\\fastfinder_backup_2026.rs", now);
        frecency.record_open("C:\\Proyectos\\fastfinder_backup_2026.rs", now);
        frecency.record_open("C:\\Proyectos\\fastfinder_backup_2026.rs", now);

        let resp = SearchEngine::search_live_with_frecency(
            &snap,
            &parse_query("fastfinder"),
            &SearchOptions::default(),
            &gen,
            1,
            Some(&frecency),
        );
        assert_eq!(
            resp.hits[0].path,
            "C:\\Proyectos\\fastfinder_backup_2026.rs"
        );
    }

    #[test]
    fn searches_scoped_file_content_with_line_snippets_and_skips_binary() {
        let dir = std::env::temp_dir().join(format!("ff_content_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp content dir");

        std::fs::write(
            dir.join("alpha.rs"),
            "fn init() {}\nfn magic_token_42() { println!(\"ok\"); }\n",
        )
        .expect("write alpha.rs");
        std::fs::write(dir.join("beta.rs"), "fn other() {}\n").expect("write beta.rs");
        std::fs::write(dir.join("binary.rs"), b"\x00\x01\x02magic_token_42\x00")
            .expect("write binary.rs");

        let mut b = IndexBuilder::new();
        let vol = b.add_volume(
            VolumeInfo {
                id: 0,
                root_path: dir.to_string_lossy().into_owned(),
                label: "Tmp".into(),
                fs_type: "FS".into(),
                is_ntfs: false,
            },
            1,
        );
        for (idx, name) in ["alpha.rs", "beta.rs", "binary.rs"].iter().enumerate() {
            let p = dir.join(name);
            let sz = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            b.push_record(ScannedRecord {
                volume_id: vol,
                native_id: (idx + 2) as u64,
                native_parent_id: 1,
                name,
                flags: EntryFlags::NONE,
                size: sz,
                mtime_secs: 1_770_000_000,
            });
        }
        let live = LiveIndex::new(b.finish());
        let snap = live.snapshot();
        let gen = AtomicU64::new(1);

        let q = parse_query(r#"ext:rs content:"magic_token_42""#);
        let resp = SearchEngine::search_live(&snap, &q, &SearchOptions::default(), &gen, 1);
        assert_eq!(resp.total_hits, 1);
        assert_eq!(resp.hits[0].name, "alpha.rs");
        let snip = resp.hits[0].snippet.as_deref().unwrap_or("");
        assert!(snip.starts_with("L2:"), "unexpected snippet: {snip}");
        assert!(snip.contains("magic_token_42"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn searches_live_deltas_and_hides_tombstones() {
        let live = LiveIndex::new(sample_index());
        live.apply_events(&[
            FsEvent::Upsert {
                volume_id: 0,
                path: "C:\\Proyectos\\extra_live.rs".into(),
                is_dir: false,
                flags: EntryFlags::NONE,
                size: 999,
                mtime_secs: 1_770_000_500,
                next_usn: None,
            },
            FsEvent::Remove {
                volume_id: 0,
                path: "C:\\Proyectos\\logo.png".into(),
                is_dir: false,
                next_usn: None,
            },
        ]);

        let snap = live.snapshot();
        let gen = AtomicU64::new(1);

        let r1 = SearchEngine::search_live(
            &snap,
            &parse_query("extra_live"),
            &SearchOptions::default(),
            &gen,
            1,
        );
        assert_eq!(r1.total_hits, 1);
        assert_eq!(r1.hits[0].path, "C:\\Proyectos\\extra_live.rs");

        let r2 = SearchEngine::search_live(
            &snap,
            &parse_query("logo.png"),
            &SearchOptions::default(),
            &gen,
            1,
        );
        assert_eq!(r2.total_hits, 0);
    }

    #[test]
    fn aborts_immediately_when_generation_changes() {
        let index = sample_index();
        let gen = AtomicU64::new(42);
        let q = parse_query("ext:rs");
        let resp = SearchEngine::search(&index, &q, &SearchOptions::default(), &gen, 41);
        assert!(resp.cancelled);
        assert!(resp.hits.is_empty());
    }
}
