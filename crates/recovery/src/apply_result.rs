// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: apply_result.rs
// Author: Ahmet Kiremitci
// Description: Apply results, options and per-file outcomes for recovery operations

//! Outcome types returned by `apply_undo` / `apply_redo`.
//!
//! [`ApplyResult`] stays a small, comparable enum so callers can branch on the
//! outcome. The richer [`ApplyOutcome`] carries the human readable explanation,
//! per-file results and any conflicts or safety snapshots created during the
//! attempt.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::undo_plan::{ConflictInfo, ConflictOption};

/// High-level result of applying an undo or redo plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyResult {
    /// Every actionable file was written or removed successfully.
    Applied,
    /// The plan was refused because of drift or a conflict; nothing changed.
    Conflict,
    /// A file failed mid-batch and every applied file was restored.
    RolledBack,
    /// A file failed and the automatic rollback could not complete.
    Failed,
}

impl std::fmt::Display for ApplyResult {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Applied => formatter.write_str("applied"),
            Self::Conflict => formatter.write_str("conflict"),
            Self::RolledBack => formatter.write_str("rolled_back"),
            Self::Failed => formatter.write_str("failed"),
        }
    }
}

/// Options that modify how a plan is applied.
///
/// Per-file resolutions take precedence over the legacy global
/// [`ApplyOptions::allow_restore_anyway`] override, so a caller that offers the
/// user a "keep current" choice for one conflicted file never has that choice
/// widened by another file's "restore anyway". Once [`ApplyOptions::overrides`]
/// is non-empty it is authoritative: a conflicted file without an entry is kept
/// as it is, and the global fallback no longer applies to it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyOptions {
    /// Legacy global override: when no per-file override is supplied at all,
    /// conflicts without an explicit per-file entry are treated as
    /// RestoreAnyway.
    ///
    /// The override is ignored as soon as [`ApplyOptions::overrides`] contains
    /// any entry, so one file's explicit resolution can never silently widen the
    /// decision taken for another file; an unlisted conflicted file is then
    /// kept and reported as skipped.
    ///
    /// A conflicted file is only overwritten when its current content is
    /// readable and can be stored as a safety snapshot first. The snapshot hash
    /// is journaled before the file is replaced. A conflicted `Delete` is never
    /// carried out by this override: deleting content edited outside AgentUndo
    /// is not a recoverable action, so the file is kept and reported skipped.
    pub allow_restore_anyway: bool,
    /// Per-file resolutions keyed by the normalized project-relative path.
    ///
    /// A non-empty map switches the resolution into per-file mode: conflicted
    /// files with an entry follow it, and conflicted files without an entry are
    /// kept (`KeepCurrent`) regardless of
    /// [`ApplyOptions::allow_restore_anyway`].
    pub overrides: BTreeMap<String, ConflictOption>,
    /// Fingerprint of the plan the user reviewed; a mismatch must refuse to
    /// apply.
    ///
    /// `None` keeps the legacy behaviour of trusting the plan value handed in.
    pub expected_fingerprint: Option<String>,
}

/// Per-file application result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileApplyResult {
    /// The file was written or removed.
    Applied,
    /// The file was already in its target state or no longer needed a change.
    Skipped,
    /// The file conflicted with the planned state; it was left untouched.
    Conflict,
    /// The file operation failed.
    Failed,
}

/// Detailed outcome of an apply attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyOutcome {
    /// High-level result.
    pub result: ApplyResult,
    /// Journal operation created for this attempt, when one was created.
    pub operation_id: Option<u64>,
    /// Human readable explanation of the result.
    pub message: String,
    /// Per-file outcomes keyed by project-relative path.
    pub file_results: BTreeMap<String, FileApplyResult>,
    /// Conflicts that blocked the attempt, or that were explicitly overridden.
    pub conflicts: Vec<ConflictInfo>,
    /// Safety snapshots taken before a restore-anyway overwrite, keyed by path.
    pub safety_snapshots: BTreeMap<String, String>,
}

impl std::fmt::Display for ApplyOutcome {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.result, self.message)
    }
}
