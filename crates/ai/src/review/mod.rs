// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: AI review context building, prompting, parsing and execution

//! Read-only AI code review.
//!
//! The module turns recorded change sets into bounded diff batches, asks one
//! explicitly selected provider/model for findings, validates every reference
//! against the sent selection, and returns structured findings. It never edits
//! a file, never applies a suggested fix and never falls back to another model.
//!
//! The pieces are deliberately independent:
//! - [`context`] builds and batches the diff,
//! - [`secret`] redacts recognised sensitive values,
//! - [`prompt`] isolates untrusted code from the instructions,
//! - [`response`] parses and validates the answer,
//! - [`engine`] owns cancellation, timeout, retry and partial results.

pub mod context;
pub mod engine;
pub mod prompt;
pub mod response;
pub mod secret;

pub use tokio_util::sync::CancellationToken;

pub use context::{
    build_file, estimate_tokens, language_for_path, plan_batches, selection_fingerprint,
    ContextLimits, OmittedContext, ReviewAttribution, ReviewBatch, ReviewChangeKind, ReviewContext,
    ReviewFileInput, ReviewHunk, MAX_DECODED_FILE_BYTES,
};
pub use engine::{run_review, ReviewEngineConfig, ReviewOutcome, ReviewProgress, ReviewRunStatus};
pub use prompt::{build_messages, ReviewPromptInput};
pub use response::{
    parse_answer, ParseOutcome, ReferenceStatus, ReviewFinding, CATEGORIES, SEVERITIES,
};
pub use secret::{detected_kinds, redact, RedactionReport, SecretHit, SecretKind};
