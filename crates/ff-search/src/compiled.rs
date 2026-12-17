//! Compiled query representation pre-resolving `ExtId`s, SIMD `memmem::Finder`s,
//! fuzzy patterns, content matchers, and timestamp cutoffs once per search.

use ff_core::{ExtId, FileCategory};
use ff_index::FileIndex;
use ff_query::{Clause, Query, SizeFilter, Term, TimeFilter};
use memchr::memmem;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};

/// Compiled query ready for zero-allocation parallel evaluation.
pub struct CompiledQuery {
    pub groups: Vec<Vec<CompiledClause>>,
    pub content_terms: Vec<ContentPredicate>,
    pub query_mentions_noise: bool,
    pub needs_path: bool,
}

pub struct ContentPredicate {
    pub negated: bool,
    pub folded: Vec<u8>,
    pub finder: Box<memmem::Finder<'static>>,
}

pub struct CompiledClause {
    pub negated: bool,
    pub term: CompiledTerm,
}

pub enum CompiledTerm {
    Substring {
        folded: Vec<u8>,
        finder: Box<memmem::Finder<'static>>,
        is_ascii: bool,
        raw_lower: String,
    },
    Fuzzy {
        pattern: Pattern,
    },
    ExtIds(Vec<ExtId>),
    Size(SizeFilter),
    TimeRange {
        min_inclusive: i64,
        max_exclusive: i64,
    },
    Category(FileCategory),
    OnlyFolders,
    OnlyFiles,
    PathContains {
        needle_lower: String,
    },
    AlwaysTrue,
}

const NOISE_TERMS: &[&str] = &["node_modules", ".git", "target", "__pycache__", "appdata"];

impl CompiledQuery {
    /// Compiles a parsed `Query` against `index`'s interned extensions and current timestamp.
    pub fn compile(query: &Query, index: &FileIndex, now_secs: i64) -> Self {
        let mut groups = Vec::with_capacity(query.clauses.len());
        let mut content_terms = Vec::new();
        let mut query_mentions_noise = false;
        let mut needs_path = false;

        for or_group in &query.clauses {
            let mut compiled_group = Vec::with_capacity(or_group.len());
            for clause in or_group {
                if let Term::Content(ref text) = clause.term {
                    if !text.is_empty() {
                        let folded: Vec<u8> = text
                            .as_bytes()
                            .iter()
                            .map(|b| b.to_ascii_lowercase())
                            .collect();
                        let finder = Box::new(memmem::Finder::new(&folded).into_owned());
                        content_terms.push(ContentPredicate {
                            negated: clause.negated,
                            folded,
                            finder,
                        });
                    }
                    continue;
                }

                if let Some(cc) = compile_clause(clause, index, now_secs) {
                    if let CompiledTerm::Substring { ref raw_lower, .. }
                    | CompiledTerm::PathContains {
                        needle_lower: ref raw_lower,
                    } = cc.term
                    {
                        if NOISE_TERMS.iter().any(|n| raw_lower.contains(n)) {
                            query_mentions_noise = true;
                        }
                    }
                    if matches!(cc.term, CompiledTerm::PathContains { .. }) {
                        needs_path = true;
                    }
                    compiled_group.push(cc);
                }
            }
            if !compiled_group.is_empty() {
                groups.push(compiled_group);
            }
        }

        Self {
            groups,
            content_terms,
            query_mentions_noise,
            needs_path,
        }
    }

    /// Returns `true` if there are no in-memory predicates (matches all non-root entries).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

fn compile_clause(clause: &Clause, index: &FileIndex, now_secs: i64) -> Option<CompiledClause> {
    let term = match &clause.term {
        Term::NameSubstring(s) => {
            if s.is_empty() {
                return None;
            }
            let is_ascii = s.is_ascii();
            let folded: Vec<u8> = s
                .as_bytes()
                .iter()
                .map(|b| b.to_ascii_lowercase())
                .collect();
            let finder = Box::new(memmem::Finder::new(&folded).into_owned());
            let raw_lower = if is_ascii {
                String::new()
            } else {
                s.to_lowercase()
            };
            CompiledTerm::Substring {
                folded,
                finder,
                is_ascii,
                raw_lower,
            }
        }
        Term::Fuzzy(s) => {
            if s.is_empty() {
                return None;
            }
            let pattern = Pattern::parse(s, CaseMatching::Smart, Normalization::Smart);
            CompiledTerm::Fuzzy { pattern }
        }
        Term::Ext(exts) => {
            let mut ids = Vec::with_capacity(exts.len());
            for ext in exts {
                if let Some(id) = index.ext_interner().lookup(ext) {
                    ids.push(id);
                }
            }
            CompiledTerm::ExtIds(ids)
        }
        Term::Size(sf) => CompiledTerm::Size(*sf),
        Term::Modified(tf) => {
            let (min_inclusive, max_exclusive) = resolve_time_range(*tf, now_secs);
            CompiledTerm::TimeRange {
                min_inclusive,
                max_exclusive,
            }
        }
        Term::Category(cat) => CompiledTerm::Category(*cat),
        Term::OnlyFolders => CompiledTerm::OnlyFolders,
        Term::OnlyFiles => CompiledTerm::OnlyFiles,
        Term::PathContains(p) => {
            if p.is_empty() {
                return None;
            }
            CompiledTerm::PathContains {
                needle_lower: p.to_lowercase(),
            }
        }
        Term::Content(_) => CompiledTerm::AlwaysTrue,
    };

    Some(CompiledClause {
        negated: clause.negated,
        term,
    })
}

fn resolve_time_range(tf: TimeFilter, now_secs: i64) -> (i64, i64) {
    const DAY: i64 = 86_400;
    let today_start = now_secs - now_secs.rem_euclid(DAY);
    match tf {
        TimeFilter::Today => (today_start, i64::MAX),
        TimeFilter::Yesterday => (today_start - DAY, today_start),
        TimeFilter::LastDays(d) => (now_secs - (d as i64) * DAY, i64::MAX),
        TimeFilter::Year(year) => (unix_year_start(year), unix_year_start(year + 1)),
    }
}

fn unix_year_start(year: i32) -> i64 {
    let mut days: i64 = 0;
    if year >= 1970 {
        for y in 1970..year {
            days += if is_leap(y) { 366 } else { 365 };
        }
    } else {
        for y in year..1970 {
            days -= if is_leap(y) { 366 } else { 365 };
        }
    }
    days * 86_400
}

#[inline]
fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}
