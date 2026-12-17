//! Hyper-compact Structure-of-Arrays (SoA) file index with contiguous UTF-8
//! string pools, zero-copy `mmap` snapshots, lock-free `LiveIndex` deltas, and
//! instant O(N) storage analytics.

pub mod analytics;
pub mod builder;
pub mod ext_interner;
pub mod live;
pub mod snapshot;
pub mod soa;

pub use analytics::{analyze_storage, CategoryUsage, FolderUsage, LargeFile, StorageReport};
pub use builder::IndexBuilder;
pub use ext_interner::ExtInterner;
pub use live::{LiveIndex, LiveSnapshot};
pub use soa::{FileIndex, HotEntry, IndexStats};
