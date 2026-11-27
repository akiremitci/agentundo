// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: Code improvement context building, prompting, parsing and execution

//! Code improvement proposals.
//!
//! The module turns a selected scope into bounded file batches, asks one
//! explicitly selected provider/model for structured proposals, validates every
//! path and hunk against the exact base content it sent, and returns drafts that
//! can be previewed and applied later through the recovery engine.
//!
//! The pieces are deliberately independent:
//! - [`context`] builds and batches the base content,
//! - [`prompt`] isolates untrusted code and instructions,
//! - [`response`] parses and validates proposals,
//! - [`engine`] owns cancellation, timeout, retry and partial results.

pub mod context;
pub mod engine;
pub mod prompt;
pub mod response;

pub use context::{
    build_improvement_file, file_tokens, plan_batches, render_file, ImprovementBatch,
    ImprovementContext, ImprovementFileInput, ImprovementFinding, ImprovementLimits,
    OmittedContext, MAX_FILE_BYTES,
};
pub use engine::{
    run_improvement, ImprovementEngineConfig, ImprovementOutcome, ImprovementProgress,
    ImprovementRunStatus,
};
pub use prompt::{build_messages, system_message, ImprovementPromptInput};
pub use response::{
    content_hash, parse_answer, ParseOutcome, ProposalDraft, IMPROVEMENT_CATEGORIES, RISK_LEVELS,
};
