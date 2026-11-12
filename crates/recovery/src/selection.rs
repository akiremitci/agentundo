// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: selection.rs
// Author: Ahmet Kiremitci
// Description: Selection — agent/session/file selection model for recovery

//! Selection model: Agent | Session | Operation | File | Hunks

use crate::errors::RecoveryResult;
use crate::selection::Selection;

/// Selection scope for recovery operations
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// Agent-level selection
    Agent { name: String },
    /// Session-level selection
    Session { id: u64 },
    /// File-level selection
    File { path: String },
}

impl Selection {
    /// Check if this selection is for an agent
    pub fn is_agent(&self) -> bool {
        matches!(self, Selection::Agent { .. })
    }

    /// Check if this selection is for a session
    pub fn is_session(&self) -> bool {
        matches!(self, Selection::Session { .. })
    }

    /// Check if this selection is for a file
    pub fn is_file(&self) -> bool {
        matches!(self, Selection::File { .. })
    }
}
