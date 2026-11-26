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
    ///
    /// The value is part of [`PlanFingerprint`]: an approval binds the reviewed
    /// permissions as well as the reviewed content. A plan previewed with one
    /// value cannot be applied after the recorded bits change, because the
    /// fingerprint check fails and the plan must be previewed again.
    #[serde(default)]
    pub target_mode: Option<u32>,
    /// Whether the file already is in its target state.
    pub is_idempotent: bool,
    /// Hunk level merge that produced the target content, when the recorded
    /// state no longer matches the file exactly and some hunks still apply.
    ///
    /// A merged action restores only the selected hunks; every other line on
    /// disk stays exactly as it is, which is what keeps another agent's or a
    /// user's edit in the same file. The target hash already reflects the
    /// selected hunks, so the plan fingerprint binds the reviewed selection.
    #[serde(default)]
    pub merge: Option<HunkMerge>,
}

/// One selectable hunk of a hunk level merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HunkChoice {
    /// Index of the hunk in the recorded before/after diff.
    pub index: u32,
    /// Unified header such as `@@ -4,3 +4,4 @@`.
    pub header: String,
    /// Unified diff body of this hunk only.
    pub diff: String,
    /// Whether this hunk is part of the restored target.
    pub selected: bool,
    /// Whether the hunk can be located exactly and does not overlap another.
    pub safe: bool,
    /// Why the hunk cannot be selected; `None` when it is safe.
    pub reason: Option<String>,
}

/// How hunk level selection narrowed one file.
///
/// The file's `target_hash` is the hash of the merged content, not of a stored
/// snapshot, so apply recomputes the merge and refuses any result whose hash
/// differs from the reviewed one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HunkMerge {
    /// Snapshot hash of the recorded state the file was expected to be in.
    pub expected_snapshot: String,
    /// Snapshot hash of the recorded state the operation moves the file to.
    pub target_snapshot: String,
    /// Every recorded hunk with its safety and selection state.
    pub hunks: Vec<HunkChoice>,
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
/// by path, `(path, current_hash, target_hash, action, target_mode,
/// target_executable, is_redo)`. The target mode is encoded from the *masked*
/// value (`mode & 0o7777`) in a fixed four-digit octal form, so representation
/// differences cannot fork the hash: a recorded `0o4755` and a stray unmasked
/// `0o104755` both encode as `4755`, while `None` uses the same `-` sentinel as
/// missing hashes. The executable bit is a fixed `1`/`0`, so a file whose
/// recorded executable bit changes yields a different fingerprint and cannot
/// share an encoding with an adjacent field. A file scope is normalized first,
/// so `./src/a.rs` and `src/a.rs` produce the same scope hash. Re-planning
/// against unchanged files therefore yields an identical fingerprint, while any
/// content, permission, executable-bit or scope change yields a different one.
/// Apply binds its confirmation to this value through
/// [`ApplyOptions::expected_fingerprint`](crate::ApplyOptions::expected_fingerprint).
///
/// Backward compatibility: fingerprints persisted in
/// `recovery_operations.fingerprint` are historical audit records. They are
/// written from a plan computed in this process and are never recompared
/// against a freshly computed fingerprint, so widening the covered tuple needs
/// no migration. A plan previewed by an older build and applied by a build with
/// this encoder simply fails the fingerprint check and must be planned again;
/// that safe failure is intended.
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
            // Every field is followed by a NUL separator, so concatenating two
            // different tuples can never produce the same byte stream.
            let target_mode = target_mode_field(action.target_mode);
            let executable = executable_field(action.target_executable);
            for field in [
                path.as_str(),
                action.current_hash.as_deref().unwrap_or("-"),
                action.target_hash.as_deref().unwrap_or("-"),
                action.action.as_str(),
                target_mode.as_str(),
                executable.as_str(),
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

/// Encodes recorded permission bits into a stable fingerprint field.
///
/// The value is masked to `0o7777` again here, even though
/// [`FileAction::target_mode`] is documented as already masked, so a hand-built
/// plan or a future producer cannot fork the fingerprint by carrying stale
/// file-type bits. The textual form is fixed-width four-digit octal, so the
/// encoding depends only on the value and not on how it was written; `None`
/// uses the same `-` sentinel as a missing hash.
fn target_mode_field(mode: Option<u32>) -> String {
    match mode {
        Some(mode) => format!("{:04o}", mode & 0o7777),
        None => "-".to_string(),
    }
}

/// Encodes the recorded executable bit into a stable fingerprint field.
///
/// [`FileAction::target_executable`] is a mandatory `bool`, so the encoder maps
/// it to the single characters `1` and `0`. The field is fixed width, so the
/// encoding depends only on the value, and the NUL field separator keeps it from
/// colliding with the neighbouring fields.
fn executable_field(executable: bool) -> String {
    if executable { "1" } else { "0" }.to_string()
}

fn sha256_hex(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
        hasher.update([0u8]);
    }
    format!("{:x}", hasher.finalize())
}
