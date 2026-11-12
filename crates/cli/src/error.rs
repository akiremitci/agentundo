// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: error.rs
// Author: Ahmet Kiremitci
// Description: Error type for the command line interface

use std::error::Error;
use std::fmt;
use std::io;

use agentundo_core::CoreError;
use agentundo_storage::StorageError;

/// Errors reported by CLI commands.
///
/// The binary prints these and exits with a non-zero status; they are not part
/// of any cross-module contract.
#[derive(Debug)]
pub enum CliError {
    /// An I/O operation failed; `context` names the operation.
    Io {
        /// Short description of the failed operation.
        context: &'static str,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// The storage layer failed.
    Storage(StorageError),
    /// A core domain rule rejected the request.
    Core(CoreError),
}

impl CliError {
    /// Wraps an I/O error together with the operation that failed.
    pub fn io(context: &'static str, source: io::Error) -> Self {
        Self::Io { context, source }
    }
}

/// Convenience alias for CLI results.
pub type CliResult<T> = Result<T, CliError>;

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::Storage(error) => write!(f, "storage error: {error}"),
            Self::Core(error) => write!(f, "{error}"),
        }
    }
}

impl Error for CliError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Storage(error) => Some(error),
            Self::Core(error) => Some(error),
        }
    }
}

impl From<StorageError> for CliError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<CoreError> for CliError {
    fn from(error: CoreError) -> Self {
        Self::Core(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_io_errors_with_context() {
        let error = CliError::io(
            "read current directory",
            io::Error::new(io::ErrorKind::NotFound, "gone"),
        );
        assert!(error.to_string().starts_with("read current directory:"));
        assert!(error.source().is_some());
    }

    #[test]
    fn wraps_domain_errors() {
        let error = CliError::from(CoreError::invalid_input("bad name"));
        assert_eq!(error.to_string(), "invalid input: bad name");
    }
}
