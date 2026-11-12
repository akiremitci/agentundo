// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: apply_result.rs
// Author: Ahmet Kiremitci
// Description: ApplyResult for recovery apply operations

/// The result of applying an undo or redo plan.
/// 
/// Each variant represents a different outcome of the apply operation:
/// - `Applied`: All files were successfully restored/changed
/// - `Conflict`: At least one file had a context mismatch — no changes applied
/// - `RolledBack`: Some files were applied, then an error occurred and a rollback was performed
/// - `Failed`: The operation completely failed — partial results may exist
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplyResult {
    /// All files were successfully applied; the operation completed
    Applied,
    /// At least one file had a context mismatch; no changes were applied (strict exact-match)
    Conflict,
    /// The operation was rollback'd due to an error during application
    RolledBack,
    /// The operation failed entirely
    Failed,
}

impl std::fmt::Display for ApplyResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyResult::Applied => write!(f, "Applied"),
            ApplyResult::Conflict => write!(f, "Conflict"),
            ApplyResult::RolledBack => write!(f, "RolledBack"),
            ApplyResult::Failed => write!(f, "Failed"),
        }
    }
}

/// Per-file application result
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileApplyResult {
    /// File was successfully applied
    Applied,
    /// File had a conflict — current content kept
    Conflict,
    /// File was skipped (e.g., no longer exists)
    Skipped,
    /// File application failed
    Failed,
}
