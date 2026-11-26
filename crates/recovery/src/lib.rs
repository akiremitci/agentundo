// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Recovery Engine for AgentUndo — selective undo/redo, journal, crash recovery

//! Recovery Engine for AgentUndo.
//!
//! The engine implements selective undo/redo on top of recorded change sets:
//!
//! - [`RecoveryEngine::plan_undo`] / [`RecoveryEngine::plan_redo`] compute a
//!   dry-run [`UndoPlan`]. Planning reads files and snapshots, but never writes
//!   to the filesystem or to the recovery journal.
//! - [`RecoveryEngine::apply_undo`] / [`RecoveryEngine::apply_redo`] journal the
//!   plan, take a cross-process project lock, verify every file with an exact
//!   compare-and-swap on its current content hash, then write atomically and
//!   roll the whole batch back if any file fails.
//! - [`RecoveryEngine::crash_recover`] reconciles operations left in the
//!   `applying` state after a crash. It holds the project lock for the whole
//!   reconciliation, never writes files and never guesses: a file is only
//!   considered applied when its on-disk hash equals the journaled target hash.
//!
//! Exact-match only: a plan carries the content hash recorded for the state it
//! starts from. If the file on disk matches neither that hash nor the target,
//! the plan marks a conflict. Conflicts are resolved per file with
//! [`ApplyOptions::overrides`]: keeping the current content skips that file
//! while the rest of the plan still applies, restoring anyway stores a safety
//! snapshot of the current content before it is overwritten, and aborting
//! refuses the whole plan. A delete conflict is never carried out, because
//! deleting content edited outside AgentUndo cannot be recovered.

// `unsafe` is allowed only in the anchored filesystem layer, where it wraps the
// POSIX `*at` syscalls and the Win32 handle calls. Every other module stays safe
// code: the anchored layer hands out ordinary `File`/`OwnedFd`/handle values.
#![deny(unsafe_code)]

mod anchor;
#[cfg(test)]
mod anchored_tests;
mod apply_result;
mod engine;
mod errors;
mod fs_ops;
mod selection;
mod undo_plan;

pub use apply_result::{ApplyOptions, ApplyOutcome, ApplyResult, FileApplyResult};
pub use engine::{EngineConfig, PlanOptions, RecoveryEngine, RecoveryStatusSummary};
pub use errors::{RecoveryError, RecoveryResult};
pub use selection::Selection;
pub use undo_plan::{
    ConflictInfo, ConflictOption, FileAction, FileActionType, HunkChoice, HunkMerge,
    PlanFingerprint, UndoPlan,
};
