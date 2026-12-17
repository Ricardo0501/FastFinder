//! Hyper-compact Structure-of-Arrays (SoA) file index with contiguous UTF-8
//! string pools, zero-copy `mmap` snapshots, and lock-free `LiveIndex` deltas.

pub mod builder;
pub mod ext_interner;
pub mod live;
pub mod snapshot;
pub mod soa;

pub use builder::IndexBuilder;
pub use ext_interner::ExtInterner;
pub use live::{LiveIndex, LiveSnapshot};
pub use soa::{FileIndex, HotEntry, IndexStats};
