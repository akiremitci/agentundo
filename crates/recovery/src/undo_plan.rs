// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: undo_plan.rs
// Author: Ahmet Kiremitci
// Description: UndoPlan — dry-run plan for undo/redo operations

//! Plan types returned by `plan_undo` / `plan_redo`.
//!
//! A plan is pure data: it contains the per-file target state, the expected
//! current state used for compare-and-swap verification, a unified-style diff
//! preview and a fingerprint. Building a plan never writes a file or a journal
//! row.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::selection::Selection;

/// A single file action inside a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAction {
    /// Project-relative, portable path.
    pub path: String,
    /// What the apply step will do with this file.
    pub action: FileActionType,
    /// Human readable unified-style preview of the content change.
    pub diff_preview: String,
    /// Whether the file conflicts with the recorded state.
    pub has_conflict: bool,
    /// Explanation of the conflict, when `has_conflict` is set.
    pub conflict_reason: Option<String>,
    /// Content hash observed on disk while planning; `None` means absent.
    pub current_hash: Option<String>,
    /// Content hash that the action restores; `None` means delete.
    pub target_hash: Option<String>,
    /// Content hash recorded for the state the operation starts from.
    ///
    /// For undo this is the recorded `after` state; for redo the recorded
    /// `before` state. A file whose current hash differs from both this hash and
    /// the target is reported as modified outside AgentUndo.
    pub expected_hash: Option<String>,
    /// Executable bit that the restored file must have.
    pub target_executable: bool,
    /// Permission bits recorded for the restored state, masked to `0o7777`.
    ///
    /// `None` marks a legacy change whose bits were never recorded. The apply
    /// step then keeps the current bits of an existing file, and falls back to a
    /// private default for an absent one.
    #[serde(default)]
    pub target_mode: Option<u32>,
    /// Whether the file already is in its target state.
    pub is_idempotent: bool,
}

/// The kind of action planned for a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileActionType {
    /// Restore the recorded target content.
    Restore,
    /// Remove the file because the target state is absent.
    Delete,
    /// Leave the file untouched (used for unrecoverable conflicts).
    KeepCurrent,
    /// Restore despite a conflict; only produced by an explicit user request.
    RestoreAnyway,
}

impl FileActionType {
    /// Stable text form used in fingerprints and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Restore => "restore",
            Self::Delete => "delete",
            Self::KeepCurrent => "keep_current",
            Self::RestoreAnyway => "restore_anyway",
        }
    }
}

impl fmt::Display for FileActionType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The complete undo/redo plan.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UndoPlan {
    /// Selection scope the plan was computed for.
    pub selection: Selection,
    /// Project identifier the plan belongs to.
    pub project_id: u64,
    /// Change sets included in the plan, in planning order.
    pub change_set_ids: Vec<u64>,
    /// Per-file actions keyed by portable path.
    pub file_actions: BTreeMap<String, FileAction>,
    /// Conflicts detected while planning.
    pub conflicts: Vec<ConflictInfo>,
    /// Fingerprint of the plan (see [`PlanFingerprint`]).
    pub fingerprint: PlanFingerprint,
    /// `true` for a redo plan, `false` for an undo plan.
    pub is_redo: bool,
    /// Human readable summary.
    pub summary: String,
}

impl UndoPlan {
    /// Creates an empty plan for a selection.
    pub fn new(selection: Selection, project_id: u64, is_redo: bool) -> Self {
        Self {
            selection,
            project_id,
            change_set_ids: Vec::new(),
            file_actions: BTreeMap::new(),
            conflicts: Vec::new(),
            fingerprint: PlanFingerprint {
                scope_hash: String::new(),
                action_hash: String::new(),
                is_redo,
            },
            is_redo,
            summary: String::new(),
        }
    }

    /// Returns the action for a path, when the path is in scope.
    pub fn get_action(&self, path: &str) -> Option<&FileAction> {
        self.file_actions.get(path)
    }

    /// Returns whether a specific path conflicts.
    pub fn has_conflict_for(&self, path: &str) -> bool {
        self.file_actions
            .get(path)
            .is_some_and(|action| action.has_conflict)
    }

    /// Returns whether any file conflicts.
    pub fn has_conflicts(&self) -> bool {
        !self.conflicts.is_empty()
    }

    /// Number of files that would actually be written or removed.
    pub fn actionable_count(&self) -> usize {
        self.file_actions
            .values()
            .filter(|action| !action.is_idempotent)
            .filter(|action| action.action != FileActionType::KeepCurrent)
            .count()
    }

    /// Number of files already in their target state.
    pub fn idempotent_count(&self) -> usize {
        self.file_actions
            .values()
            .filter(|action| action.is_idempotent)
            .count()
    }
}

/// Conflict information for one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictInfo {
    /// Project-relative path.
    pub path: String,
    /// Why the conflict occurred.
    pub reason: String,
    /// Resolution options offered to the caller.
    pub options: Vec<ConflictOption>,
}

/// Resolution options offered for a conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictOption {
    /// Keep the current content.
    KeepCurrent,
    /// Restore the target content after storing a safety snapshot.
    RestoreAnyway,
    /// Abort the operation.
    Abort,
}

/// SHA-256 fingerprint of a plan.
///
/// The fingerprint covers the serialized selection and, for every file sorted
/// by path, `(path, current_hash, target_hash, action, is_redo)`. A file scope is
/// normalized first, so `./src/a.rs` and `src/a.rs` produce the same scope hash.
/// Re-planning against unchanged files therefore yields an identical
/// fingerprint, while any content or scope change yields a different one. Apply
/// binds its confirmation to this value through
/// [`ApplyOptions::expected_fingerprint`](crate::ApplyOptions::expected_fingerprint).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlanFingerprint {
    /// SHA-256 of the serialized selection.
    pub scope_hash: String,
    /// SHA-256 of the sorted per-file action tuple.
    pub action_hash: String,
    /// Whether the plan is a redo plan.
    pub is_redo: bool,
}

impl PlanFingerprint {
    /// Computes a fingerprint from a selection and its planned file actions.
    pub fn compute(
        selection: &Selection,
        file_actions: &BTreeMap<String, FileAction>,
        is_redo: bool,
    ) -> Self {
        let scope_hash = sha256_hex(&[selection.to_scope_json().as_bytes()]);

        let mut hasher = Sha256::new();
        hasher.update([u8::from(is_redo)]);
        for (path, action) in file_actions {
            for field in [
                path.as_str(),
                action.current_hash.as_deref().unwrap_or("-"),
                action.target_hash.as_deref().unwrap_or("-"),
                action.action.as_str(),
            ] {
                hasher.update(field.as_bytes());
                hasher.update([0u8]);
            }
        }
        let action_hash = format!("{:x}", hasher.finalize());

        Self {
            scope_hash,
            action_hash,
            is_redo,
        }
    }

    /// Returns the full fingerprint as a single stable string.
    pub fn as_string(&self) -> String {
        format!(
            "sha256:{}{}",
            self.scope_hash,
            &self.action_hash[..self.action_hash.len().min(32)]
        )
    }
}
impl fmt::Display for PlanFingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "scope:{},actions:{},redo:{}",
            self.scope_hash, self.action_hash, self.is_redo
        )
    }
}

fn sha256_hex(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
        hasher.update([0u8]);
    }
    format!("{:x}", hasher.finalize())
}
