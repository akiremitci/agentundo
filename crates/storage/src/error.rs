// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: error.rs
// Author: Ahmet Kiremitci
// Description: Storage layer error type and conversion into core errors

use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use agentundo_core::CoreError;

/// Errors produced by the storage layer.
#[derive(Debug)]
pub enum StorageError {
    /// An I/O operation failed; `context` names the operation that failed.
    Io {
        /// Short description of the failed operation.
        context: &'static str,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// SQLite reported an error.
    Database {
        /// Underlying SQLite error.
        source: rusqlite::Error,
    },
    /// A schema migration failed.
    Migration {
        /// Migration version that failed.
        version: u32,
        /// Human readable explanation.
        message: String,
    },
    /// A path is unusable for safety or format reasons.
    InvalidPath {
        /// Rejected path.
        path: PathBuf,
        /// Reason the path was rejected.
        reason: &'static str,
    },
    /// The requested entity does not exist.
    NotFound {
        /// Logical entity name, for example `snapshot`.
        entity: &'static str,
        /// Identifier of the missing entity.
        id: String,
    },
    /// A request conflicts with existing stored state.
    Conflict {
        /// Human readable explanation.
        message: String,
    },
    /// The caller supplied data that violates a validation rule.
    InvalidInput {
        /// Human readable explanation of the violated rule.
        message: String,
    },
    /// Stored data failed an integrity check.
    Corrupted {
        /// Human readable explanation.
        message: String,
    },
    /// The request is not supported.
    Unsupported {
        /// Human readable explanation.
        message: String,
    },
    /// The shared database connection mutex was poisoned by a panic.
    LockPoisoned,
    /// A core-level error occurred while serving a contract method.
    Core(CoreError),
}

impl StorageError {
    /// Wraps an I/O error together with the operation that failed.
    pub fn io(context: &'static str, source: io::Error) -> Self {
        Self::Io { context, source }
    }
}

/// Convenience alias for storage results.
pub type StorageResult<T> = Result<T, StorageError>;

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::Database { source } => write!(f, "database error: {source}"),
            Self::Migration { version, message } => {
                write!(f, "migration {version} failed: {message}")
            }
            Self::InvalidPath { path, reason } => {
                write!(f, "invalid path {}: {reason}", path.display())
            }
            Self::NotFound { entity, id } => write!(f, "{entity} not found: {id}"),
            Self::Conflict { message } => write!(f, "conflict: {message}"),
            Self::InvalidInput { message } => write!(f, "invalid input: {message}"),
            Self::Corrupted { message } => write!(f, "corrupted storage: {message}"),
            Self::Unsupported { message } => write!(f, "unsupported: {message}"),
            Self::LockPoisoned => write!(f, "database connection lock poisoned"),
            Self::Core(error) => write!(f, "{error}"),
        }
    }
}

impl Error for StorageError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Database { source } => Some(source),
            Self::Core(error) => Some(error),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(source: rusqlite::Error) -> Self {
        Self::Database { source }
    }
}

impl From<io::Error> for StorageError {
    fn from(source: io::Error) -> Self {
        Self::Io {
            context: "i/o operation failed",
            source,
        }
    }
}

impl From<CoreError> for StorageError {
    fn from(error: CoreError) -> Self {
        Self::Core(error)
    }
}

/// Maps storage failures onto the domain error type used by core contracts.
///
/// Backend-specific detail is preserved in the message so that callers can log
/// a useful diagnostic without depending on `rusqlite`.
impl From<StorageError> for CoreError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::NotFound { entity, id } => CoreError::not_found(entity, id),
            StorageError::Conflict { message } => CoreError::conflict(message),
            StorageError::InvalidInput { message } => CoreError::invalid_input(message),
            StorageError::Unsupported { message } => CoreError::unsupported(message),
            StorageError::Corrupted { message } => CoreError::corrupted(message),
            StorageError::InvalidPath { path, reason } => {
                CoreError::invalid_input(format!("invalid path {}: {reason}", path.display()))
            }
            StorageError::Core(core) => core,
            other => CoreError::store(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_context_rich_messages() {
        let error = StorageError::io(
            "create snapshot directory",
            io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        );
        assert_eq!(error.to_string(), "create snapshot directory: denied");
        assert!(error.source().is_some());

        let error = StorageError::InvalidPath {
            path: PathBuf::from("/tmp/x"),
            reason: "must be absolute",
        };
        assert!(error.to_string().contains("/tmp/x"));
    }

    #[test]
    fn maps_domain_relevant_variants_onto_core_errors() {
        let missing = CoreError::from(StorageError::NotFound {
            entity: "snapshot",
            id: "abc".to_string(),
        });
        assert!(missing.is_not_found());

        let conflict = CoreError::from(StorageError::Conflict {
            message: "already registered".to_string(),
        });
        assert!(matches!(conflict, CoreError::Conflict { .. }));

        let backend = CoreError::from(StorageError::LockPoisoned);
        assert!(matches!(backend, CoreError::Store { .. }));

        let corrupted = CoreError::from(StorageError::Corrupted {
            message: "hash mismatch".to_string(),
        });
        assert!(corrupted.is_corrupted());
    }
}
