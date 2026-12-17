//! Parallel, SIMD-accelerated, atomically-cancelable search engine over `FileIndex`.

pub mod compiled;
pub mod engine;
pub mod scoring;

pub use engine::{SearchEngine, SearchHit, SearchOptions, SearchResponse, SortMode};
