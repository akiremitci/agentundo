// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: errors.rs
// Author: Ahmet Kiremitci
// Description: Recovery Engine error types

//! Strict error types for the Recovery Engine.
//!
//! No fuzzy patching and no estimation: if a state cannot be verified exactly,
//! the engine reports a conflict or a mismatch instead of guessing.

use agentundo_core::CoreError;
use agentundo_storage::StorageError;
use thiserror::Error;

/// Errors produced by recovery planning and application.
#[derive(Debug, Error)]
pub enum RecoveryError {
    /// The context around a change no longer matches the file.
    #[error("context mismatch: {message}")]
    ContextMismatch {
        /// Description of the mismatch.
        message: String,
    },
    /// The operation conflicts with unmanaged edits.
    #[error("conflict: {message}")]
    Conflict {
        /// Description of the conflict.
        message: String,
    },
    /// The requested state is ambiguous and cannot be verified.
    #[error("ambiguous state: {message}")]
    AmbiguousState {
        /// Why the state is ambiguous.
        message: String,
    },
    /// The operation was rolled back after a failure.
    #[error("rolled back: {message}")]
    RolledBack {
        /// What was rolled back.
        message: String,
    },
    /// The operation failed and cannot be recovered automatically.
    #[error("failed: {message}")]
    Failed {
        /// Error description.
        message: String,
    },
    /// Binary content cannot be handled by the requested operation.
    #[error("binary mismatch: {message}")]
    BinaryMismatch {
        /// Description of the binary handling issue.
        message: String,
    },
    /// A change range is invalid.
    #[error("invalid hunk: {message}")]
    InvalidHunk {
        /// Description of the invalid hunk.
        message: String,
    },
    /// The recovery journal rejected the operation.
    #[error("journal error: {message}")]
    JournalError {
        /// Journal error description.
        message: String,
    },
    /// A path escapes the canonical project root.
    #[error("path escape: {path}")]
    PathEscape {
        /// Path that escaped the root.
        path: String,
    },
    /// A symlink was found in the path chain and was not followed.
    #[error("symlink detected: {path}")]
    SymlinkDetected {
        /// Path where the symlink was detected.
        path: String,
    },
    /// A file permission cannot be preserved or restored.
    #[error("permission error: {message}")]
    PermissionError {
        /// Permission description.
        message: String,
    },
    /// A file exceeds the configured size limit.
    #[error("oversized file: {size} bytes (max: {max})")]
    OversizedFile {
        /// Actual file size.
        size: u64,
        /// Allowed maximum size.
        max: u64,
    },
    /// A storage repository reported a failure.
    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
    /// A core contract reported a failure.
    #[error("core error: {0}")]
    Core(#[from] CoreError),
    /// A filesystem operation failed.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Result type alias for recovery operations.
pub type RecoveryResult<T> = std::result::Result<T, RecoveryError>;
