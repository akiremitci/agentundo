// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: errors.rs
// Author: Ahmet Kiremitci
// Description: Recovery Engine error types

//! Strict error types for the Recovery Engine.
//! No fuzzy patching, no estimation. If a match cannot be verified exactly,
//! a Conflict or Mismatch error is returned.

use thiserror::Error;

/// Recovery engine operation errors.
#[derive(Debug, thiserror::Error)]
pub enum RecoveryError {
    /// The context around a hunk didn't match exactly.
    /// Indicates the file has been modified since the snapshot was taken,
    /// or another agent/user made changes that conflict with the expected context.
    ContextMismatch {
        /// Description of the mismatch
        message: String,
    },
    /// A hunk conflicts with existing unmanaged edits in the file.
    /// Safe merge is impossible; the file has been modified in overlapping ways.
    Conflict {
        /// Description of the conflict
        message: String,
    },
    /// Attempted operation cannot be applied because the target state is ambiguous.
    AmbiguousState {
        /// Description of why the state is ambiguous
        message: String,
    },
    /// The operation was rollback'd due to an error during application
    RolledBack {
        /// What was rolled back
        message: String,
    },
    /// The operation failed and cannot be automatically recovered
    Failed {
        /// Error description
        message: String,
    },
    /// Attempted to apply a hunk to binary content without proper handling
    BinaryMismatch {
        /// Message describing the binary handling issue
        message: String,
    },
    /// The hunk range is invalid or out of bounds
    InvalidHunk {
        /// Description of the invalid hunk
        message: String,
    },
    /// Journal operation failed — database corruption or concurrent modification
    JournalError {
        /// Journal error description
        message: String,
    },
    /// Required path is outside the project root (path traversal attempt)
    PathEscape {
        /// Path that escaped the root
        path: String,
    },
    /// Symlink swap detected — target file is a symlink
    SymlinkDetected {
        /// Path where symlink was detected
        path: String,
    },
    /// File permission cannot be preserved or restored
    PermissionError {
        /// Permission description
        message: String,
    },
    /// File size exceeds the allowed threshold for the operation
    OversizedFile {
        /// Actual file size
        size: u64,
        /// Allowed maximum size
        max: u64,
    },
}

/// Result type alias for recovery operations
pub type RecoveryResult<T> = std::result::Result<T, RecoveryError>;

/// Apply result as specified in the Phase 2 plan
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyResult {
    /// Operation applied successfully
    Applied,
    /// Operation resulted in conflict — no changes applied
    Conflict,
    /// Operation was rollback'd due to error during application
    RolledBack,
    /// Operation failed — cannot be automatically recovered
    Failed,
}

impl std::fmt::Display for RecoveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RecoveryError::ContextMismatch { message } => write!(f, "context mismatch: {}", message),
            RecoveryError::Conflict { message } => write!(f, "conflict: {}", message),
            RecoveryError::AmbiguousState { message } => write!(f, "ambiguous state: {}", message),
            RecoveryError::RolledBack { message } => write!(f, "rolled back: {}", message),
            RecoveryError::Failed { message } => write!(f, "failed: {}", message),
            RecoveryError::BinaryMismatch { message } => write!(f, "binary mismatch: {}", message),
            RecoveryError::InvalidHunk { message } => write!(f, "invalid hunk: {}", message),
            RecoveryError::JournalError { message } => write!(f, "journal error: {}", message),
            RecoveryError::PathEscape { path } => write!(f, "path escape: {}", path),
            RecoveryError::SymlinkDetected { path } => write!(f, "symlink detected: {}", path),
            RecoveryError::PermissionError { message } => write!(f, "permission error: {}", message),
            RecoveryError::OversizedFile { size, max } => {
                write!(f, "oversized file: {} bytes (max: {})", size, max)
            }
        }
    }
}

impl std::error::Error for RecoveryError {}
