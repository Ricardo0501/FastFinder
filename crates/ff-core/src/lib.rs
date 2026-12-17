//! Core domain types, error definitions, file categories, and scanner traits
//! shared across all FastFinder crates.

pub mod category;
pub mod error;
pub mod types;

pub use category::FileCategory;
pub use error::{FfError, FfResult};
pub use types::{
    EntryFlags, EntryId, ExtId, FsEvent, ScanSink, ScannedRecord, VolumeCursor, VolumeId,
    VolumeInfo, NO_EXT, ROOT_PARENT,
};
