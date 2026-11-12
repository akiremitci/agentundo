// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: journal.rs
// Author: Ahmet Kiremitci
// Description: Recovery Journal — transactional journal for crash recovery

//! `RecoveryJournal` tracks the state of recovery operations for crash recovery and idempotency.
//! 
//! Journal state machine:
//! - `planning` → `applying` → `applied` | `rolled_back` | `failed`
//! - On engine open: scan for 'applying' ops and verify current state
//! - Never guesses/auto-assumes — always verify current==target or current==expected

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

// Journal operation status states
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum JournalStatus {
    /// Initial state; plan has been computed, ready to apply
    #[default]
    Planned,
    /// Operation is currently being applied to files
    Applying,
    /// Operation completed successfully all files
    Applied,
    /// Operation was rolled back due to error
    RolledBack,
    /// Operation failed permanently
    Failed,
}

/// A single file action entry in the journal
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalFileAction {
    /// Project-relative path
    pub path: String,
    /// Action type: restore, delete
    pub action: String,
    /// Expected current hash before apply (nullable = file was absent)
    pub expected_current_hash: Option<String>,
    /// Target hash to restore to (nullable = delete)
    pub target_hash: Option<String>,
    /// Current status of this action
    pub status: JournalActionStatus,
    /// Conflict reason if status = conflict
    pub conflict_reason: Option<String>,
    /// Timestamp when action was applied (0 if not yet applied)
    pub applied_at: i64,
}

// Journal action status per file
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum JournalActionStatus {
    /// Action pending (not yet applied)
    #[default]
    Pending,
    /// Action applied successfully
    Applied,
    /// Action skipped (e.g., file no longer exists)
    Skipped,
    /// Action had a conflict
    Conflict,
    /// Action failed
    Failed,
}

/// The complete recovery journal for an operation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryJournal {
    /// Operation identifier
    pub operation_id: u64,
    /// Project ID
    pub project_id: u64,
    /// Operation kind: 'undo' or 'redo'
    pub kind: String,
    /// Selection scope (serialized)
    pub scope: String,
    /// Current journal status
    pub status: JournalStatus,
    /// Plan fingerprint for change detection
    pub fingerprint: String,
    /// Target change set ID (if applicable)
    pub target_change_set_id: Option<u64>,
    /// If this redo operation, the operation ID it redoes
    pub redo_of: Option<u64>,
    /// Per-file actions
    pub file_actions: BTreeMap<String, JournalFileAction>,
    /// Timestamps
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Error information if status is Failed or RolledBack
    pub error_message: Option<String>,
}

impl RecoveryJournal {
    /// Creates a new journal in 'planned' state
    pub fn new(
        operation_id: u64,
        project_id: u64,
        kind: String,
        scope: String,
    ) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        
        Self {
            operation_id,
            project_id,
            kind,
            scope,
            status: JournalStatus::Planned,
            fingerprint: "".to_string(),
            target_change_set_id: None,
            redo_of: None,
            file_actions: BTreeMap::new(),
            created_at: now,
            started_at: None,
            finished_at: None,
            error_message: None,
        }
    }

    /// Returns whether this operation can still be applied (status is Planned or Pending)
    pub fn can_apply(&self) -> bool {
        matches!(self.status, JournalStatus::Planned | JournalStatus::Applying)
    }

    /// Returns whether this operation is currently being applied
    pub fn is_applying(&self) -> bool {
        matches!(self.status, JournalStatus::Applying)
    }

    /// Returns whether this operation has been successfully applied
    pub fn is_applied(&self) -> bool {
        matches!(self.status, JournalStatus::Applied)
    }

    /// Returns whether this operation has been rolled back
    pub fn is_rolled_back(&self) -> bool {
        matches!(self.status, JournalStatus::RolledBack)
    }

    /// Returns whether this operation has failed
    pub fn is_failed(&self) -> bool {
        matches!(self.status, JournalStatus::Failed)
    }

    /// Mark the operation as starting (status: Planned → Applying)
    pub fn mark_starting(&mut self) {
        self.status = JournalStatus::Applying;
        self.started_at = Some(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64);
    }

    /// Mark the operation as applied (status: Applying → Applied)
    pub fn mark_applied(&mut self) {
        self.status = JournalStatus::Applied;
        self.finished_at = Some(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64);
    }

    /// Mark the operation as rolled back
    pub fn mark_rolled_back(&mut self, error: String) {
        self.status = JournalStatus::RolledBack;
        self.finished_at = Some(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64);
        self.error_message = Some(error);
    }

    /// Mark the operation as failed
    pub fn mark_failed(&mut self, error: String) {
        self.status = JournalStatus::Failed;
        self.finished_at = Some(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64);
        self.error_message = Some(error);
    }

    /// Get a file action by path
    pub fn get_file_action(&self, path: &str) -> Option<&JournalFileAction> {
        self.file_actions.get(path)
    }

    /// Get a mutable file action by path
    pub fn get_file_action_mut(&mut self, path: &str) -> Option<&mut JournalFileAction> {
        self.file_actions.get_mut(path)
    }
}

impl std::fmt::Display for RecoveryJournal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "RecoveryJournal #{}", self.operation_id)?;
        writeln!(f, "kind: {}", self.kind)?;
        writeln!(f, "status: {}", self.status)?;
        writeln!(f, "fingerprint: {}", self.fingerprint)?;
        writeln!(f, "file_actions: {}", self.file_actions.len())?;
        for (path, action) in &self.file_actions {
            writeln!(f, "  {}: {} (status={})", path, action.action, action.status)?;
        }
        writeln!(f, "created_at: {}", self.created_at)?;
        if let Some(started) = self.started_at {
            writeln!(f, "started_at: {}", started)?;
        }
        if let Some(finished) = self.finished_at {
            writeln!(f, "finished_at: {}", finished)?;
        }
        if let Some(error) = &self.error_message {
            writeln!(f, "error: {}", error)?;
        }
        writeln!(f, "target_change_set_id: {:?}", self.target_change_set_id)?;
        writeln!(f, "redo_of: {:?}", self.redo_of)
    }
}
