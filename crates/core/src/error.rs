// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: error.rs
// Author: Ahmet Kiremitci
// Description: Shared error type for the AgentUndo core contracts

use std::error::Error;
use std::fmt;
use std::io;

/// Error type shared by every core contract.
///
/// Storage backends implement the core traits and map their own failures into
/// [`CoreError::Store`] so that callers only need to handle one error type.
#[derive(Debug)]
pub enum CoreError {
    /// The caller supplied data that violates a domain rule.
    InvalidInput {
        /// Human readable explanation of the violated rule.
        message: String,
    },
    /// A requested entity does not exist.
    NotFound {
        /// Logical entity name, for example `project`.
        entity: &'static str,
        /// Identifier of the missing entity.
        id: String,
    },
    /// The request is valid but conflicts with existing state.
    Conflict {
        /// Human readable explanation of the conflict.
        message: String,
    },
    /// Stored data failed an integrity check.
    ///
    /// Kept distinct from [`CoreError::Store`] so callers can surface tamper
    /// detection to the user instead of treating it as a generic backend error.
    Corrupted {
        /// Human readable explanation of the detected corruption.
        message: String,
    },
    /// The operation is not supported by the current implementation or phase.
    Unsupported {
        /// Human readable explanation of the limitation.
        message: String,
    },
    /// A backing store reported a failure.
    Store {
        /// Backend error rendered as text.
        message: String,
    },
    /// An I/O operation failed.
    Io {
        /// Underlying I/O error.
        source: io::Error,
    },
}

impl CoreError {
    /// Creates an [`CoreError::InvalidInput`].
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::InvalidInput {
            message: message.into(),
        }
    }

    /// Creates a [`CoreError::NotFound`].
    pub fn not_found(entity: &'static str, id: impl Into<String>) -> Self {
        Self::NotFound {
            entity,
            id: id.into(),
        }
    }

    /// Creates a [`CoreError::Conflict`].
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict {
            message: message.into(),
        }
    }

    /// Creates a [`CoreError::Corrupted`].
    pub fn corrupted(message: impl Into<String>) -> Self {
        Self::Corrupted {
            message: message.into(),
        }
    }

    /// Creates a [`CoreError::Unsupported`].
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::Unsupported {
            message: message.into(),
        }
    }

    /// Creates a [`CoreError::Store`].
    pub fn store(message: impl Into<String>) -> Self {
        Self::Store {
            message: message.into(),
        }
    }

    /// Returns `true` when the error represents a missing entity.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound { .. })
    }

    /// Returns `true` when stored data failed an integrity check.
    pub fn is_corrupted(&self) -> bool {
        matches!(self, Self::Corrupted { .. })
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput { message } => write!(f, "invalid input: {message}"),
            Self::NotFound { entity, id } => write!(f, "{entity} not found: {id}"),
            Self::Conflict { message } => write!(f, "conflict: {message}"),
            Self::Corrupted { message } => write!(f, "corrupted data: {message}"),
            Self::Unsupported { message } => write!(f, "unsupported: {message}"),
            Self::Store { message } => write!(f, "store failure: {message}"),
            Self::Io { source } => write!(f, "i/o error: {source}"),
        }
    }
}

impl Error for CoreError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source } => Some(source),
            _ => None,
        }
    }
}

impl From<io::Error> for CoreError {
    fn from(source: io::Error) -> Self {
        Self::Io { source }
    }
}

/// Convenience alias for results produced by core contracts.
pub type CoreResult<T> = Result<T, CoreError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_is_human_readable() {
        assert_eq!(
            CoreError::invalid_input("name is empty").to_string(),
            "invalid input: name is empty"
        );
        assert_eq!(
            CoreError::not_found("project", "7").to_string(),
            "project not found: 7"
        );
        assert_eq!(
            CoreError::conflict("already registered").to_string(),
            "conflict: already registered"
        );
        assert_eq!(
            CoreError::corrupted("hash mismatch").to_string(),
            "corrupted data: hash mismatch"
        );
        assert_eq!(
            CoreError::unsupported("symlinks").to_string(),
            "unsupported: symlinks"
        );
        assert_eq!(
            CoreError::store("database closed").to_string(),
            "store failure: database closed"
        );
    }

    #[test]
    fn io_errors_are_wrapped_and_exposed_as_source() {
        let error = CoreError::from(io::Error::new(io::ErrorKind::NotFound, "gone"));
        assert!(matches!(error, CoreError::Io { .. }));
        assert!(error.source().is_some());
        assert!(error.to_string().contains("gone"));
    }

    #[test]
    fn not_found_predicate_matches_only_missing_entities() {
        assert!(CoreError::not_found("project", "1").is_not_found());
        assert!(!CoreError::invalid_input("nope").is_not_found());
    }

    #[test]
    fn corruption_is_distinguishable_from_backend_failures() {
        let corrupted = CoreError::corrupted("snapshot hash mismatch");
        assert!(corrupted.is_corrupted());
        assert!(!corrupted.is_not_found());
        assert!(!CoreError::store("database closed").is_corrupted());
    }
}
