// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: undo_plan.rs
// Author: Ahmet Kiremitci
// Description: UndoPlan — dry-run plan for undo/redo operations

//! `UndoPlan` represents a dry-run plan for undo or redo operations.
//! It is computed purely from the current state and contains:
//! - File-level actions (restore, delete, keep)
//! - Hunk-level selections
//! - Diff previews for each file
//! - Conflict list (where exact match fails)
//! - Fingerprint (content summary for change detection)
//! - Idempotency flags

use crate::errors::RecoveryResult;
use crate::selection::Selection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::fmt;

/// A single file's action plan for undo/redo.
/// 
/// Each file in the scope gets a FileAction, specifying what to do and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAction {
    /// Project-relative path of the file
    pub path: String,
    /// Action to take: restore (to target state), delete, or keep current
    pub action: FileActionType,
    /// Diff preview of what will change (for UI display)
    pub diff_preview: String,
    /// Whether this action has a conflict
    pub has_conflict: bool,
    /// Conflict reason if has_conflict is true
    pub conflict_reason: Option<String>,
    /// Current file hash (for CAS verification)
    pub current_hash: Option<String>,
    /// Expected after hash (target state hash)
    pub target_hash: Option<String>,
    /// Expected before hash (state before the operation being undone)
    pub before_hash: Option<String>,
    /// Whether this file is idempotent (already in target state)
    pub is_idempotent: bool,
}

/// The type of action to take for a file
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileActionType {
    /// Restore the file to its state before the operation being undone
    Restore,
    /// Delete the file (if it was created by the operation being undone)
    Delete,
    /// Keep the current content unchanged (conflict — user edited it)
    KeepCurrent,
    /// Restore anyway, even if there might be data loss (requires explicit user confirmation)
    RestoreAnyway,
}

/// The complete undo/redo plan.
/// 
/// This is the result of `plan_undo` or `plan_redo` — it is a dry-run plan.
/// No files are written or database entries modified during plan computation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoPlan {
    /// The selection scope that this plan applies to
    pub selection: Selection,
    /// Per-file actions
    pub file_actions: BTreeMap<String, FileAction>,
    /// List of conflicts detected (where exact match is impossible)
    pub conflicts: Vec<ConflictInfo>,
    /// Fingerprint of the plan summary (SHA-256 of key metadata)
    /// Used for change detection and idempotency checking
    pub fingerprint: PlanFingerprint,
    /// Whether the plan is a redo (true) or undo (false)
    pub is_redo: bool,
    /// Human-readable summary of the plan
    pub summary: String,
}

impl UndoPlan {
    /// Creates a new UndoPlan with the given selection
    pub fn new(selection: Selection, is_redo: bool) -> Self {
        Self {
            selection,
            file_actions: BTreeMap::new(),
            conflicts: Vec::new(),
            fingerprint: PlanFingerprint {
                scope_hash: "".to_string(),
                action_hash: "".to_string(),
                is_redo,
            },
            summary: "".to_string(),
        }
    }

    /// Returns the action for a specific file path, or None if not in scope
    pub fn get_action(&self, path: &str) -> Option<&FileAction> {
        self.file_actions.get(path)
    }

    /// Returns whether a file has a conflict
    pub fn has_conflict_for(&self, path: &str) -> bool {
        self.file_actions.get(path).map_or(false, |a| a.has_conflict)
    }
}

/// Conflict information for a file where exact match impossible
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictInfo {
    /// Project-relative path
    pub path: String,
    /// Why the conflict occurred
    pub reason: String,
    /// Available resolution options
    pub options: Vec<ConflictOption>,
}

/// Available conflict resolution options per file
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictOption {
    /// Keep the current content unchanged
    KeepCurrent,
    /// Restore the target content anyway (with safety snapshot preview)
    RestoreAnyway,
    /// Abort the entire operation
    Abort,
}

/// Plan fingerprint for idempotency and change detection.
/// 
/// This is a content hash of the plan's essential metadata — not the file contents themselves.
/// If the same plan is run again (same selection, same file states), the fingerprint will be identical,
/// enabling idempotency checks. If any file state has changed, the fingerprint will differ.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlanFingerprint {
    /// Hash of the selection scope
    pub scope_hash: String,
    /// Hash of the number of file actions and their types
    pub action_hash: String,
    /// Whether it's a redo operation
    pub is_redo: bool,
}

impl fmt::Display for PlanFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "scope:{},actions:{},redo:{}",
            self.scope_hash, self.action_hash, self.is_redo
        )
    }
}
