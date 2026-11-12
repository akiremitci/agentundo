// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Recovery Engine for AgentUndo — selective undo/redo, journal, crash recovery

//! This crate provides the Recovery Engine module for AgentUndo.
//! It implements selective undo/redo operations with exact-match conflict detection,
//! crash recovery, journal-based atomic operations, and idempotent operation tracking.
//!
//! **Key Features**:
//! - `plan_undo` / `plan_redo` — dry-run, never writes to filesystem or database
//! - `apply_undo` / `apply_redo` — journal-based atomic operations with CAS verification
//! - Exact-match only: fuzzy patching strictly OFF; context mismatch → Conflict
//! - Selection model: Agent | Session | Operation | File | Hunks
//! - Crash recovery: engine open verifies state, never guesses
//! - `restore_anyway` requires explicit user confirmation with safety snapshot
//! - Idempotent operations: `current == after → no-op`; `current == before → already undone`

mod errors;
mod selection;
mod undo_plan;
mod apply_result;
mod journal;
mod engine;

// Re-export public API
pub use errors::RecoveryError;
pub use errors::RecoveryEngineError;
pub use journal::RecoveryJournal;
pub use selection::Selection;
pub use undo_plan::{ConflictOption, ConflictInfo, FileAction, FileActionType, PlanFingerprint, UndoPlan};
pub use apply_result::{ApplyResult, FileApplyResult};
pub use engine::{EngineConfig, RecoveryEngine};
