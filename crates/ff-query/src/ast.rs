//! Abstract syntax tree for FastFinder search queries.

use ff_core::FileCategory;

/// Parsed query composed of AND-ed `OrGroup`s, plus non-fatal parse warnings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub clauses: Vec<OrGroup>,
    pub warnings: Vec<String>,
}

impl Query {
    /// Returns `true` when the query contains no search clauses.
    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }
}

/// Group of alternative clauses combined with logical OR (`|`).
pub type OrGroup = Vec<Clause>;

/// Single potentially-negated search predicate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clause {
    pub negated: bool,
    pub term: Term,
}

/// Supported search predicates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    NameSubstring(String),
    Fuzzy(String),
    Ext(Vec<String>),
    Size(SizeFilter),
    Modified(TimeFilter),
    Category(FileCategory),
    OnlyFolders,
    OnlyFiles,
    PathContains(String),
    Content(String),
}

/// Byte-size comparison predicate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeFilter {
    Gt(u64),
    Gte(u64),
    Lt(u64),
    Lte(u64),
    Eq(u64),
    Range(u64, u64),
}

impl SizeFilter {
    /// Evaluates whether `size_bytes` satisfies the filter.
    #[inline]
    pub fn matches(self, size_bytes: u64) -> bool {
        match self {
            Self::Gt(v) => size_bytes > v,
            Self::Gte(v) => size_bytes >= v,
            Self::Lt(v) => size_bytes < v,
            Self::Lte(v) => size_bytes <= v,
            Self::Eq(v) => size_bytes == v,
            Self::Range(lo, hi) => size_bytes >= lo && size_bytes <= hi,
        }
    }
}

/// Modification-time filter predicate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeFilter {
    Today,
    Yesterday,
    LastDays(u32),
    Year(i32),
}
