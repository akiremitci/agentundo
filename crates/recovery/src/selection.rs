// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: selection.rs
// Author: Ahmet Kiremitci
// Description: Selection — agent/session/file/operation/change-set scope for recovery

//! Selection model for recovery operations.
//!
//! A [`Selection`] is resolved against the change repository into the newest
//! change sets that fall inside the scope. The selection is also serialized
//! into the recovery journal (`scope_json`) so history reports can explain
//! exactly what an operation targeted.

use std::path::Path;

use agentundo_core::path::{normalize_relative, to_portable_string};
use serde::{Deserialize, Serialize};

use crate::errors::{RecoveryError, RecoveryResult};

/// Scope of a recovery operation.
///
/// The variants are externally tagged in JSON, for example
/// `{"kind":"agent","name":"codex"}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Selection {
    /// Every change set produced by one agent name.
    Agent {
        /// Agent name recorded on the session.
        name: String,
    },
    /// Every change set of one session.
    Session {
        /// Session identifier.
        id: u64,
    },
    /// Every change set that touched one project-relative path.
    File {
        /// Project-relative path as stored by the change repository.
        path: String,
    },
    /// Every change set of one tracked operation.
    Operation {
        /// Operation identifier.
        id: u64,
    },
    /// Exactly one recorded change set.
    ChangeSet {
        /// Change set identifier.
        id: u64,
    },
}

impl Selection {
    /// Returns whether this selection is agent-scoped.
    pub fn is_agent(&self) -> bool {
        matches!(self, Self::Agent { .. })
    }

    /// Returns whether this selection is session-scoped.
    pub fn is_session(&self) -> bool {
        matches!(self, Self::Session { .. })
    }

    /// Returns whether this selection is file-scoped.
    pub fn is_file(&self) -> bool {
        matches!(self, Self::File { .. })
    }

    /// Returns whether this selection is operation-scoped.
    pub fn is_operation(&self) -> bool {
        matches!(self, Self::Operation { .. })
    }

    /// Returns whether this selection targets a single change set.
    pub fn is_change_set(&self) -> bool {
        matches!(self, Self::ChangeSet { .. })
    }

    /// Returns the change set identifier when the selection is a single set.
    pub fn change_set_id(&self) -> Option<u64> {
        match self {
            Self::ChangeSet { id } => Some(*id),
            _ => None,
        }
    }

    /// Returns the file path when the selection is file-scoped.
    pub fn file_path(&self) -> Option<&str> {
        match self {
            Self::File { path } => Some(path),
            _ => None,
        }
    }

    /// Builds a file-scoped selection from a path in normalized portable form.
    ///
    /// `./src/a.rs` and `src/a.rs` therefore describe the same scope, which
    /// yields the same `scope_json` and the same plan fingerprint. Paths that
    /// escape the project root are rejected with [`RecoveryError::PathEscape`].
    pub fn file_scope(path: impl AsRef<Path>) -> RecoveryResult<Self> {
        let normalized =
            normalize_relative(path.as_ref()).map_err(|_| RecoveryError::PathEscape {
                path: path.as_ref().to_string_lossy().into_owned(),
            })?;
        Ok(Self::File {
            path: to_portable_string(&normalized),
        })
    }

    /// Returns the file scope path in normalized portable form.
    ///
    /// Returns `None` when the selection is not file-scoped or when the path
    /// cannot be normalized (an absolute or escaping path).
    pub(crate) fn normalized_file_path(&self) -> Option<String> {
        self.file_path()
            .and_then(|path| normalize_relative(Path::new(path)).ok())
            .map(|path| to_portable_string(&path))
    }

    /// Serializes the selection into the canonical `scope_json` form.
    ///
    /// A file scope is normalized first so the same file always produces the
    /// same scope string, regardless of how the caller spelled the path.
    pub(crate) fn to_scope_json(&self) -> String {
        let canonical = match self.normalized_file_path() {
            Some(path) => Self::File { path },
            None => self.clone(),
        };
        serde_json::to_string(&canonical).unwrap_or_else(|_| "{}".to_string())
    }
}
