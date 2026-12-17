//! Error types for FastFinder using `thiserror` with contextual messages.

use thiserror::Error;

/// Unified error type returned across FastFinder crates.
#[derive(Debug, Error)]
pub enum FfError {
    /// Underlying I/O failure from standard library or OS APIs.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Insufficient privileges to access a volume or protected path.
    #[error("access denied for '{target}'")]
    AccessDenied { target: String },

    /// Volume filesystem or target does not support the requested fast backend.
    #[error("unsupported volume '{target}': {reason}")]
    UnsupportedVolume { target: String, reason: String },

    /// Query parsing or compilation failure.
    #[error("invalid query: {0}")]
    InvalidQuery(String),

    /// Snapshot or internal index structural corruption.
    #[error("corrupted index: {0}")]
    IndexCorrupted(String),

    /// Platform-specific error with context.
    #[error("platform error: {0}")]
    Platform(String),
}

/// Convenient result alias for FastFinder operations.
pub type FfResult<T> = Result<T, FfError>;
