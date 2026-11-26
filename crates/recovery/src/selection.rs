// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: selection.rs
// Author: Ahmet Kiremitci
// Description: Selection — agent/session/tree/task/file/operation/change-set scope

//! Selection model for recovery operations.
//!
//! A [`Selection`] is resolved against the change repository into the newest
//! change sets that fall inside the scope. The selection is also serialized
//! into the recovery journal (`scope_json`) so history reports can explain
//! exactly what an operation targeted.
//!
//! Two scopes describe an agent run rather than a single identifier:
//! [`Selection::SessionTree`] covers a root session and every sub-agent session
//! below it, and [`Selection::Task`] covers every session that carries the same
//! task reference inside one project.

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
    /// All change sets from a root session and its recursive descendants
    /// (sub-agents) within the same project.
    SessionTree {
        /// Root session ID (the orchestrator/main session).
        root_session_id: u64,
    },
    /// All change sets from sessions of one project that carry this task_ref.
    Task {
        /// Task reference recorded on sessions.
        task_ref: String,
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

    /// Returns whether this selection covers a session tree.
    pub fn is_session_tree(&self) -> bool {
        matches!(self, Self::SessionTree { .. })
    }

    /// Returns whether this selection covers a task reference.
    pub fn is_task(&self) -> bool {
        matches!(self, Self::Task { .. })
    }

    /// Returns the stable kind name of the selection.
    ///
    /// The value is the same `kind` tag [`Selection::to_scope_json`] writes, so
    /// a preview can name the resolved scope without inspecting the JSON.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Agent { .. } => "agent",
            Self::Session { .. } => "session",
            Self::File { .. } => "file",
            Self::Operation { .. } => "operation",
            Self::ChangeSet { .. } => "change_set",
            Self::SessionTree { .. } => "session_tree",
            Self::Task { .. } => "task",
        }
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
    /// same scope string, regardless of how the caller spelled the path. A task
    /// scope is trimmed, matching how the storage query compares task
    /// references, so `" AG-1 "` and `"AG-1"` share a scope, a fingerprint and
    /// the redo history recorded under either spelling.
    pub(crate) fn to_scope_json(&self) -> String {
        let canonical = match self {
            Self::File { .. } => match self.normalized_file_path() {
                Some(path) => Self::File { path },
                None => self.clone(),
            },
            Self::Task { task_ref } => Self::Task {
                task_ref: task_ref.trim().to_string(),
            },
            _ => self.clone(),
        };
        serde_json::to_string(&canonical).unwrap_or_else(|_| "{}".to_string())
    }

    /// Parses a stored `scope_json` value back into a selection.
    ///
    /// Every kind written by [`Selection::to_scope_json`] round-trips: agent,
    /// session, file, operation and change-set scopes stored by older builds
    /// keep parsing unchanged, and the session-tree and task kinds are read the
    /// same way. A malformed or unknown value is reported instead of being
    /// guessed, because a wrong scope would resolve to the wrong history.
    pub fn from_scope_json(scope_json: &str) -> RecoveryResult<Self> {
        serde_json::from_str(scope_json).map_err(|error| RecoveryError::Failed {
            message: format!("invalid recovery scope {scope_json:?}: {error}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_tree_scope_round_trips() {
        let selection = Selection::SessionTree {
            root_session_id: 123,
        };

        assert_eq!(
            selection.to_scope_json(),
            r#"{"kind":"session_tree","root_session_id":123}"#
        );
        assert_eq!(
            Selection::from_scope_json(&selection.to_scope_json()).expect("parses"),
            selection
        );
        assert!(selection.is_session_tree());
        assert!(!selection.is_task());
        assert_eq!(selection.kind(), "session_tree");
    }

    #[test]
    fn task_scope_round_trips() {
        let selection = Selection::Task {
            task_ref: "AG-1".to_string(),
        };

        assert_eq!(
            selection.to_scope_json(),
            r#"{"kind":"task","task_ref":"AG-1"}"#
        );
        assert_eq!(
            Selection::from_scope_json(&selection.to_scope_json()).expect("parses"),
            selection
        );
        assert!(selection.is_task());
        assert!(!selection.is_session_tree());
        assert_eq!(selection.kind(), "task");
    }

    #[test]
    fn task_scope_is_trimmed_like_the_storage_query() {
        let padded = Selection::Task {
            task_ref: "  AG-1  ".to_string(),
        };
        let plain = Selection::Task {
            task_ref: "AG-1".to_string(),
        };

        assert_eq!(padded.to_scope_json(), plain.to_scope_json());
    }

    #[test]
    fn older_scope_kinds_still_parse() {
        let cases = [
            (
                r#"{"kind":"agent","name":"codex"}"#,
                Selection::Agent {
                    name: "codex".to_string(),
                },
            ),
            (r#"{"kind":"session","id":7}"#, Selection::Session { id: 7 }),
            (
                r#"{"kind":"file","path":"src/a.rs"}"#,
                Selection::File {
                    path: "src/a.rs".to_string(),
                },
            ),
            (
                r#"{"kind":"operation","id":9}"#,
                Selection::Operation { id: 9 },
            ),
            (
                r#"{"kind":"change_set","id":11}"#,
                Selection::ChangeSet { id: 11 },
            ),
        ];

        for (json, expected) in cases {
            assert_eq!(Selection::from_scope_json(json).expect("parses"), expected);
        }
    }

    #[test]
    fn unknown_scope_kind_is_reported() {
        let error = Selection::from_scope_json(r#"{"kind":"mystery"}"#)
            .expect_err("an unknown scope must not be guessed");
        assert!(error.to_string().contains("invalid recovery scope"));
    }

    #[test]
    fn scope_predicates_match_their_variant() {
        let cases = [
            (Selection::Agent { name: "a".into() }, "agent"),
            (Selection::Session { id: 1 }, "session"),
            (Selection::File { path: "a".into() }, "file"),
            (Selection::Operation { id: 1 }, "operation"),
            (Selection::ChangeSet { id: 1 }, "change_set"),
            (
                Selection::SessionTree { root_session_id: 1 },
                "session_tree",
            ),
            (
                Selection::Task {
                    task_ref: "AG-1".into(),
                },
                "task",
            ),
        ];

        for (selection, kind) in cases {
            assert_eq!(selection.kind(), kind);
            assert_eq!(selection.is_agent(), kind == "agent");
            assert_eq!(selection.is_session(), kind == "session");
            assert_eq!(selection.is_file(), kind == "file");
            assert_eq!(selection.is_operation(), kind == "operation");
            assert_eq!(selection.is_change_set(), kind == "change_set");
            assert_eq!(selection.is_session_tree(), kind == "session_tree");
            assert_eq!(selection.is_task(), kind == "task");
        }
    }
}
