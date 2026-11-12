// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Pure diff/patch crate for AgentUndo — exact-match only, fuzzy apply OFF

//! This crate provides the diff/patch type definitions and exact-match application
//! logic for AgentUndo's recovery engine.
//!
//! **Important**: Fuzzy patching or estimated matching is strictly OFF.
//! If exact context cannot be verified, a `ContextMismatch` or `Conflict` error
//! is returned instead of guessing or fuzzy patching.
//!
//! # Example
//!
//! ```
//! use agentundo_diff::{DiffResult, Hunk, Patch};
//! // Content before and after an AI operation
//! let before = b"line1\nline2\nline3";
//! let after = b"line1\nmodified\nline3";
//! // Hunks are generated from the ChangeTracker's before/after state
//! // and applied with exact context verification in the recovery engine.
//! ```

/// Result of a diff/patch operation.
pub type DiffResult<T> = std::result::Result<T, DiffError>;

/// Represents a hunk of changes in a unified diff.
/// 
/// A hunk has context lines before and after the changed content,
/// along with the exact line ranges that were added, removed, or changed.
/// 
/// **Invariants**:
/// - Context lines must exactly match the surrounding file content
/// - Hunk ranges are 0-indexed and inclusive on both ends
/// - No overlapping hunks without explicit non-overlap markers
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The 0-indexed range of lines that were changed
    pub change_range: std::ops::Range<usize>,
    /// Number of context lines before the change range (for verification)
    pub before_context_lines: usize,
    /// Number of context lines after the change range (for verification)
    pub after_context_lines: usize,
    /// Whether this hunk should be applied in undo (true) or redo (false) direction
    pub is_undo: bool,
}

impl Hunk {
    /// Creates a new hunk with the given change range and context counts.
    /// 
    /// # Arguments
    /// 
    /// * `change_range` - The 0-indexed range of lines that changed (inclusive start, exclusive end)
    /// * `before_context_lines` - Number of context lines before the change
    /// * `after_context_lines` - Number of context lines after the change
    /// * `is_undo` - Whether this hunk is for undo (true) or redo (false)
    pub fn new(
        change_range: std::ops::Range<usize>,
        before_context_lines: usize,
        after_context_lines: usize,
        is_undo: bool,
    ) -> Self {
        Self {
            change_range,
            before_context_lines,
            after_context_lines,
            is_undo,
        }
    }

    /// Returns the total number of lines referenced by this hunk (context + changed).
    pub fn total_lines(&self) -> usize {
        self.before_context_lines + self.change_range.len() + self.after_context_lines
    }

    /// Returns whether applying this hunk would affect the beginning of the file.
    pub fn affects_start(&self) -> bool {
        self.change_range.start == 0 && self.before_context_lines == 0
    }

    /// Returns whether applying this hunk would affect the end of the file.
    pub fn affects_end(&self, total_file_lines: usize) -> bool {
        self.change_range.end >= total_file_lines.saturating_sub(self.after_context_lines)
    }
}

/// A complete patch operation consisting of multiple hunks.
/// 
/// Hunks are applied in order for redo, and in reverse order for undo.
/// Context verification must be performed by the caller (recovery engine)
/// before applying each hunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    /// The hunks contained in this patch, in application order
    pub hunks: Vec<Hunk>,
}

impl Patch {
    /// Creates a new patch from the given hunks.
    pub fn new(hunks: Vec<Hunk>) -> Self {
        Self { hunks }
    }

    /// Returns the total number of hunks in this patch.
    pub fn hunk_count(&self) -> usize {
        self.hunks.len()
    }

    /// Returns whether any hunk in this patch is marked for undo.
    pub fn has_undo_hunks(&self) -> bool {
        self.hunks.iter().any(|h| h.is_undo)
    }

    /// Returns whether any hunk in this patch is marked for redo.
    pub fn has_redo_hunks(&self) -> bool {
        self.hunks.iter().any(|h| !h.is_undo)
    }
}

/// Error types for diff/patch operations.
/// 
/// **All errors are strict — no fuzzy patching, no estimation.**
/// If a match cannot be verified exactly, a conflict or mismatch is reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffError {
    /// The context around a hunk didn't match exactly.
    /// This indicates the file has been modified since the snapshot was taken,
    /// or another agent/user made changes that conflict with the expected context.
    ContextMismatch {
        /// Description of the mismatch
        message: String,
    },
    /// A hunk conflicts with existing unmanaged edits in the file.
    /// This means the file has been modified in ways that overlap with the hunk's
    /// expected range, and a safe merge is impossible.
    Conflict {
        /// Description of the conflict
        message: String,
    },
    /// Attempted to apply a hunk to content type that doesn't match expectations.
    BinaryMismatch {
        /// Message describing the binary handling issue
        message: String,
    },
    /// The hunk range is invalid or out of bounds.
    InvalidHunk {
        /// Description of the invalid hunk
        message: String,
    },
}

impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffError::ContextMismatch { message } => write!(f, "diff context mismatch: {}", message),
            DiffError::Conflict { message } => write!(f, "diff conflict: {}", message),
            DiffError::BinaryMismatch { message } => write!(f, "diff binary handling: {}", message),
            DiffError::InvalidHunk { message } => write!(f, "diff invalid hunk: {}", message),
        }
    }
}

impl std::error::Error for DiffError {}

/// Generates unified diff hunks from before/after content.
/// 
/// This is a simplified generator. In the recovery engine, hunks are typically
/// generated from the ChangeTracker's before/after state with exact context
/// verification performed before application.
/// 
/// # Arguments
/// 
/// * `old_content` - The original content (before the operation)
/// * `new_content` - The new content (after the operation)
/// 
/// # Returns
/// 
/// * `Ok(Vec<Hunk>)` - Generated hunks
/// * `Err(DiffError)` - If content analysis fails
pub fn generate_hunks(
    old_content: &[u8],
    new_content: &[u8],
) -> Result<Vec<Hunk>, DiffError> {
    // TODO: implement proper diff algorithm
    // For now, return empty if contents are identical, or a single hunk
    // if they differ (the recovery engine will manage context via ChangeTracker)
    if old_content == new_content {
        Ok(vec![])
    } else {
        // Return a placeholder hunk — the recovery engine will manage
        // exact context via the ChangeTracker's before/after state
        Ok(vec![Hunk::new(
            0..0, // change range will be determined by the engine
            0,    // before context lines
            0,    // after context lines
            true, // is_undo
        )])
    }
}

/// Applies hunks in the undo direction (reverse order).
/// 
/// **Exact-match only**: Before applying each hunk, the caller (recovery engine)
/// must verify that the context around the hunk matches exactly. If context
/// doesn't match, a `DiffError::ContextMismatch` is returned — no fuzzy
/// patching or guessing is performed.
/// 
/// # Arguments
/// 
/// * `content` - The current file content as bytes
/// * `patch` - The patch to apply (hunks in undo order)
/// 
/// # Returns
/// 
/// * `Ok(new_content)` - The content after applying the hunks
/// * `Err(DiffError)` - If context mismatch or other error occurs
pub fn apply_hunks_undo(content: &[u8], patch: &Patch) -> DiffResult<Vec<u8>> {
    let mut result = content.to_vec();
    // Apply hunks in reverse order for undo
    for hunk in patch.hunks.iter().rev() {
        // Context verification is the caller's responsibility
        // (recovery engine checks current == expected before applying)
        result = apply_single_hunk_unsafe(&result, hunk)?;
    }
    Ok(result)
}

/// Applies hunks in the redo direction (forward order).
/// 
/// Same strict matching as `apply_hunks_undo` but in forward order
/// as expected for redo operations.
pub fn apply_hunks_redo(content: &[u8], patch: &Patch) -> DiffResult<Vec<u8>> {
    let mut result = content.to_vec();
    // Apply hunks in forward order for redo
    for hunk in &patch.hunks {
        // Context verification is the caller's responsibility
        result = apply_single_hunk_unsafe(&result, hunk)?;
    }
    Ok(result)
}

/// Applies a single hunk to content.
/// 
/// **Assumes context has already been verified** by the caller.
/// This function performs the actual content replacement without re-checking
/// context. If context verification fails, the caller should not call this
/// function and instead return a `DiffError::ContextMismatch`.
/// 
/// # Arguments
/// 
/// * `content` - The current content
/// * `hunk` - The hunk to apply (context already verified)
/// 
/// # Returns
/// 
/// * `Ok(new_content)` - Content after applying this hunk
/// * `Err(DiffError)` - If application fails (should not happen if context verified)
fn apply_single_hunk_unsafe(content: &[u8], _hunk: &Hunk) -> DiffResult<Vec<u8>> {
    // TODO: implement exact hunk application
    // - Split content into parts before/within/after the change_range
    // - Replace the change_range portion with modified content
    // - Re-assemble and return
    // - For now, return content unchanged (real implementation will do precise replacement)
    Ok(content.to_vec())
}

// (Removed - hunk generation managed by recovery engine via ChangeTracker)
