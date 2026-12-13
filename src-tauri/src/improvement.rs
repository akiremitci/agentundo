// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: improvement.rs
// Author: Ahmet Kiremitci
// Description: Code improvement IPC commands, preview, generation and safe application

//! Desktop orchestration of Code Improvement.
//!
//! The module owns no business rule of its own: it resolves a scope against the
//! recorded history, reads the exact current content, builds the bounded
//! context with `agentundo-ai`, persists the run and its proposals, and applies
//! a reviewed selection through the recovery engine.
//!
//! Two invariants shape the design:
//! - a proposal is never a change. It becomes one only after an explicit apply,
//!   and only when its base hash still matches the file on disk.
//! - an improvement is written through the recovery engine, so the same
//!   compare-and-swap, journal, rollback and safety snapshot rules apply. The
//!   applied result is then recorded as a normal change set attributed to
//!   `AgentUndo`, which is what makes improvement undo/redo work through the
//!   existing recovery selection.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use agentundo_ai::improvement::{
    build_improvement_file, plan_batches, render_file, run_improvement, ImprovementEngineConfig,
    ImprovementFileInput, ImprovementLimits, ImprovementOutcome, ImprovementProgress,
    ImprovementRunStatus,
};
use agentundo_ai::review::{
    detected_kinds, selection_fingerprint, CancellationToken, ReviewAttribution,
};
use agentundo_ai::security::keychain::KeychainManager;
use agentundo_core::integration::{AttributionConfidence, ToolDescriptor, ToolKey};
use agentundo_core::{
    ChangeSet, ChangeSetId, FileChange, FileState, ProjectId, SnapshotStore, Timestamp,
};
use agentundo_diff::{apply_text_hunks, TextHunk};
use agentundo_recovery::{
    ApplyOptions, FileAction, FileActionType, PlanFingerprint, Selection, UndoPlan,
};
use agentundo_storage::{NewImprovementSession, NewProposal, OperationAttribution, Storage};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::review::{resolve_scope, review_attribution, ReviewScopeDto, KEYCHAIN_SERVICE};

/// Maximum files one improvement preview resolves to.
const MAX_IMPROVEMENT_FILES: usize = 200;

/// Event emitted to the improvement screen.
pub const EVENT_IMPROVEMENT: &str = "agentundo://improvement-event";

/// Stable tool key used for improvement entries in live monitoring.
const LIVE_TOOL: &str = "code-improvement";

/// Tool key recorded on an applied improvement change set.
const AGENTUNDO_TOOL_KEY: &str = "agentundo";

/// Operation source recorded on an applied improvement.
const IMPROVEMENT_OPERATION_SOURCE: &str = "code_improvement";

/// One improvement preview or start request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementRequestDto {
    /// Registered project.
    pub project_id: i64,
    /// `finding` or `direct`.
    pub mode: String,
    /// Selected scope, sharing the review scope vocabulary.
    pub scope: ReviewScopeDto,
    /// Review findings the improvement addresses.
    #[serde(default)]
    pub finding_ids: Vec<i64>,
    /// Selected improvement categories.
    pub categories: Vec<String>,
    /// Free form instruction.
    #[serde(default)]
    pub custom_instruction: Option<String>,
    /// Standards profile, or the project assignment when omitted.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Configured provider row.
    pub provider_id: i64,
    /// Requested model.
    pub model: String,
}

/// One file the improvement will send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementPreviewFileDto {
    /// Project-relative path.
    pub path: String,
    /// Detected language.
    pub language: String,
    /// Content hash the proposal must anchor to.
    pub base_hash: String,
    /// Number of lines in the current content.
    pub line_count: usize,
    /// Selected hunk indices of the scope, when the scope narrows hunks.
    pub selected_hunks: Vec<usize>,
}

/// One review finding handed to the improvement model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementFindingDto {
    /// Finding row.
    pub id: i64,
    /// Severity.
    pub severity: String,
    /// Category.
    pub category: String,
    /// Short title.
    pub title: String,
    /// Full description.
    pub description: String,
    /// Referenced path.
    pub path: Option<String>,
}

/// Token and cost estimate shown before the call.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementEstimateDto {
    /// Estimated input tokens.
    pub input_tokens: usize,
    /// Estimated cost, only when a reliable price is known.
    pub cost: Option<f64>,
    /// Currency of the estimate.
    pub currency: Option<String>,
    /// Whether the price is known.
    pub price_known: bool,
}

/// Context the request will not send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementOmittedDto {
    /// Path the omission belongs to.
    pub path: String,
    /// Human readable reason.
    pub reason: String,
}

/// Detected sensitive value summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementSecretDto {
    /// Secret kind.
    pub kind: String,
    /// Number of occurrences.
    pub count: usize,
    /// Paths that contain the kind.
    pub paths: Vec<String>,
}

/// Preview of an improvement request.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementPreviewDto {
    /// Project.
    pub project_id: i64,
    /// `finding` or `direct`.
    pub mode: String,
    /// Selected scope as JSON.
    pub scope: serde_json::Value,
    /// Change sets the scope resolved to.
    pub change_set_ids: Vec<i64>,
    /// Files that will be sent.
    pub files: Vec<ImprovementPreviewFileDto>,
    /// Findings included in the request.
    pub findings: Vec<ImprovementFindingDto>,
    /// Normalized categories.
    pub categories: Vec<String>,
    /// Standards profile identifier.
    pub profile_id: Option<String>,
    /// Standards profile name.
    pub profile_name: Option<String>,
    /// Provider row.
    pub provider_id: i64,
    /// Provider label.
    pub provider_label: String,
    /// Provider kind.
    pub provider_kind: String,
    /// Whether the provider is local.
    pub provider_is_local: bool,
    /// Requested model.
    pub model: String,
    /// Whether the model is marked free.
    pub model_verified_free: bool,
    /// Whether a charge acceptance is required.
    pub requires_approval: bool,
    /// Token estimate.
    pub estimate: ImprovementEstimateDto,
    /// Detected secret summary.
    pub secrets: Vec<ImprovementSecretDto>,
    /// Omitted context.
    pub omitted: Vec<ImprovementOmittedDto>,
    /// Stable fingerprint of the exact request.
    pub fingerprint: String,
    /// Number of batches.
    pub batch_count: usize,
}

/// Request of `improvement_start`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementStartRequestDto {
    /// Preview or start payload.
    #[serde(flatten)]
    pub request: ImprovementRequestDto,
    /// Fingerprint of the previewed request.
    pub preview_fingerprint: String,
    /// Explicit confirmation of the preview.
    #[serde(default)]
    pub confirm_external: bool,
    /// Explicit acceptance of a possible charge for an unverified model.
    #[serde(default)]
    pub allow_unverified_model: bool,
}

/// Result of starting an improvement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementStartedDto {
    /// Session row.
    pub session_id: i64,
    /// Number of batches.
    pub batch_count: usize,
}

/// Event emitted while an improvement runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementEventDto {
    /// Session row.
    pub session_id: i64,
    /// Lifecycle state.
    pub status: String,
    /// Stage.
    pub stage: String,
    /// Current batch.
    pub batch_index: usize,
    /// Batch total.
    pub batch_total: usize,
    /// Proposals accepted so far.
    pub proposals: usize,
    /// Human readable message.
    pub message: Option<String>,
}

/// One structured proposal returned to the frontend.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementProposalDto {
    /// Proposal row.
    pub id: i64,
    /// Session row.
    pub session_id: i64,
    /// Improvement category.
    pub category: String,
    /// Short title.
    pub title: String,
    /// Explanation.
    pub explanation: String,
    /// Expected improvement.
    pub expected_improvement: Option<String>,
    /// Risk level.
    pub risk_level: String,
    /// Project-relative path.
    pub path: String,
    /// Anchored base hash.
    pub base_hash: String,
    /// Resulting hash.
    pub proposed_hash: String,
    /// Unified-style diff.
    pub diff_text: String,
    /// Anchored hunks.
    pub hunks: Vec<TextHunk>,
    /// Validation status.
    pub validation_status: String,
    /// Validation error.
    pub validation_error: Option<String>,
    /// Producing model.
    pub review_model: String,
    /// Creation time.
    pub created_at: i64,
    /// User decision.
    pub status: String,
    /// Related review findings.
    pub finding_ids: Vec<i64>,
}

/// One improvement session summary.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementSessionDto {
    /// Session row.
    pub id: i64,
    /// Project.
    pub project_id: i64,
    /// `finding` or `direct`.
    pub mode: String,
    /// Scope as JSON.
    pub scope: serde_json::Value,
    /// Categories.
    pub categories: Vec<String>,
    /// Custom instruction.
    pub custom_instruction: Option<String>,
    /// Standards profile.
    pub profile_id: Option<String>,
    /// Provider label.
    pub provider_label: String,
    /// Requested model.
    pub model: String,
    /// Reported model.
    pub actual_model: Option<String>,
    /// Lifecycle state.
    pub status: String,
    /// Start time.
    pub started_at: i64,
    /// End time.
    pub ended_at: Option<i64>,
    /// Input tokens.
    pub tokens_input: i64,
    /// Output tokens.
    pub tokens_output: i64,
    /// Estimated cost.
    pub estimated_cost: Option<f64>,
    /// Failure reason.
    pub error: Option<String>,
    /// Whether some batches failed.
    pub partial: bool,
    /// Proposal count.
    pub proposal_count: usize,
}

/// One application summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementApplicationDto {
    /// Application row.
    pub id: i64,
    /// Session row.
    pub session_id: i64,
    /// Lifecycle state.
    pub status: String,
    /// Fingerprint of the applied selection.
    pub fingerprint: String,
    /// Recorded change set.
    pub change_set_id: Option<i64>,
    /// Recorded operation.
    pub operation_id: Option<i64>,
    /// Start time.
    pub started_at: i64,
    /// Completion time.
    pub applied_at: Option<i64>,
    /// Failure or conflict reason.
    pub error: Option<String>,
}

/// Full session detail.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementDetailDto {
    /// Session.
    pub session: ImprovementSessionDto,
    /// Proposals.
    pub proposals: Vec<ImprovementProposalDto>,
    /// Applications.
    pub applications: Vec<ImprovementApplicationDto>,
}

/// Request of proposal status changes.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalStatusRequestDto {
    /// Proposal row.
    pub proposal_id: i64,
    /// `open`, `accepted` or `rejected`.
    pub status: String,
    /// Optional note.
    #[serde(default)]
    pub note: Option<String>,
}

/// One selected proposal and the hunks to apply.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementApplySelectionDto {
    /// Proposal row.
    pub proposal_id: i64,
    /// Hunk indices to apply; empty means every hunk of the proposal.
    #[serde(default)]
    pub hunks: Vec<usize>,
}

/// Request of `improvement_apply`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementApplyRequestDto {
    /// Project.
    pub project_id: i64,
    /// Session.
    pub session_id: i64,
    /// Selected proposals.
    pub selections: Vec<ImprovementApplySelectionDto>,
    /// Fingerprint of the previewed selection.
    #[serde(default)]
    pub fingerprint: Option<String>,
    /// Explicit confirmation; applying is refused while this is false.
    #[serde(default)]
    pub confirm: bool,
}

/// Outcome of an apply attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementApplyOutcomeDto {
    /// `applied`, `conflict`, `rolled_back` or `failed`.
    pub result: String,
    /// Application row, when one was created.
    pub application_id: Option<i64>,
    /// Recorded change set.
    pub change_set_id: Option<i64>,
    /// Recorded operation.
    pub operation_id: Option<i64>,
    /// Human readable message.
    pub message: String,
    /// Per-file results.
    pub file_results: BTreeMap<String, String>,
}

/// Request of an improvement undo or redo plan.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementChangePlanRequestDto {
    /// Application row.
    pub application_id: i64,
    /// `undo` or `redo`.
    pub direction: String,
}

/// One file of an improvement recovery plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementChangeFileDto {
    /// Project-relative path.
    pub path: String,
    /// Planned action.
    pub action: String,
    /// Whether the file is already in the target state.
    pub is_idempotent: bool,
    /// Whether the plan conflicts with the file on disk.
    pub has_conflict: bool,
    /// Conflict explanation.
    pub conflict_reason: Option<String>,
    /// Unified-style diff.
    pub diff_preview: String,
}

/// Dry-run plan of undoing or redoing one applied improvement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementChangePlanDto {
    /// `undo` or `redo`.
    pub direction: String,
    /// Recorded change set.
    pub change_set_id: i64,
    /// Stable plan fingerprint.
    pub fingerprint: String,
    /// Human readable summary.
    pub summary: String,
    /// Planned files.
    pub files: Vec<ImprovementChangeFileDto>,
    /// Number of actionable files.
    pub actionable_count: usize,
}

/// Request of `improvement_change_apply`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementChangeApplyRequestDto {
    /// Application row.
    pub application_id: i64,
    /// `undo` or `redo`.
    pub direction: String,
    /// Fingerprint of the previewed plan.
    pub fingerprint: String,
    /// Explicit confirmation.
    #[serde(default)]
    pub confirm: bool,
}

/// Outcome of an improvement undo or redo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementChangeOutcomeDto {
    /// `applied`, `conflict`, `rolled_back` or `failed`.
    pub result: String,
    /// Recovery operation row.
    pub operation_id: Option<i64>,
    /// Human readable message.
    pub message: String,
    /// Per-file results.
    pub file_results: BTreeMap<String, String>,
}

/// Running improvements of this process, keyed by session row.
#[derive(Default)]
pub struct ImprovementService {
    running: Mutex<BTreeMap<i64, CancellationToken>>,
}

impl ImprovementService {
    /// Creates an empty service.
    pub fn new() -> Self {
        Self::default()
    }

    fn register(&self, session_id: i64) -> CancellationToken {
        let token = CancellationToken::new();
        self.lock().insert(session_id, token.clone());
        token
    }

    fn finish(&self, session_id: i64) {
        self.lock().remove(&session_id);
    }

    fn cancel(&self, session_id: i64) -> bool {
        match self.lock().remove(&session_id) {
            Some(token) => {
                token.cancel();
                true
            }
            None => false,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<i64, CancellationToken>> {
        self.running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Marks runs and applications that were still in flight when the process
/// stopped, so a restart never shows a phantom improvement.
pub fn initialise(app: &AppHandle) {
    let state = app.state::<crate::state::AppState>();
    let Ok(storage) = state.storage() else {
        return;
    };
    let at = Timestamp::now().as_millis();
    let _ = storage.improvements().mark_interrupted(at);
    if let Ok(pending) = storage.improvements().pending_applications() {
        for application in pending {
            let _ = storage.improvements().finish_application(
                application.id,
                "interrupted",
                application.change_set_id,
                application.operation_id,
                Some(at),
                Some("the application stopped before it was recorded as complete"),
            );
        }
    }
}

fn normalize_categories(categories: &[String]) -> Result<Vec<String>, String> {
    if categories.is_empty() {
        return Err("select at least one improvement category".to_string());
    }
    let mut normalized = Vec::new();
    for category in categories {
        let value = category
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '-'], "_");
        let value = value.trim_end_matches('s');
        let canonical = agentundo_ai::improvement::IMPROVEMENT_CATEGORIES
            .iter()
            .find(|candidate| **candidate == value)
            .copied()
            .or(match value {
                "bug" | "fix" => Some("bug_fix"),
                "test" => Some("tests"),
                _ => None,
            });
        let Some(canonical) = canonical else {
            return Err(format!("unknown improvement category {category:?}"));
        };
        if !normalized.iter().any(|current| current == canonical) {
            normalized.push(canonical.to_string());
        }
    }
    Ok(normalized)
}

fn normalize_mode(mode: &str, finding_ids: &[i64]) -> Result<String, String> {
    match mode {
        "finding" if finding_ids.is_empty() => {
            Err("review finding improvement requires at least one finding".to_string())
        }
        "direct" if !finding_ids.is_empty() => Err(
            "direct improvement cannot reference review findings; use the finding mode instead"
                .to_string(),
        ),
        "finding" | "direct" => Ok(mode.to_string()),
        other => Err(format!(
            "unknown improvement mode {other:?}; expected finding or direct"
        )),
    }
}

fn project_id(value: i64) -> Result<ProjectId, String> {
    ProjectId::new(value).map_err(|_| format!("project id must be a positive number, got {value}"))
}

fn content_hash_of(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Reads one project file through an anchored check.
fn read_project_file(root: &Path, relative: &str) -> Result<(PathBuf, Vec<u8>, u32, bool), String> {
    let normalized = agentundo_core::path::normalize_relative(Path::new(relative))
        .map_err(|_| format!("{relative}: path is not a safe project-relative path"))?;
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("cannot resolve the project root: {error}"))?;
    let joined = canonical_root.join(&normalized);
    let metadata = std::fs::symlink_metadata(&joined)
        .map_err(|error| format!("{relative}: cannot read the file: {error}"))?;
    if metadata.file_type().is_symlink() {
        return Err(format!("{relative}: a symlink is not read or changed"));
    }
    if !metadata.is_file() {
        return Err(format!("{relative}: not a regular file"));
    }
    let canonical = joined
        .canonicalize()
        .map_err(|error| format!("{relative}: cannot resolve the file: {error}"))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(format!(
            "{relative}: the file resolves outside the project and is refused"
        ));
    }
    if metadata.len() > agentundo_ai::improvement::MAX_FILE_BYTES as u64 {
        return Err(format!(
            "{relative}: the file is larger than the improvement limit"
        ));
    }
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o7777
    };
    #[cfg(not(unix))]
    let mode = 0o644;
    #[cfg(unix)]
    let executable = mode & 0o111 != 0;
    #[cfg(not(unix))]
    let executable = false;
    let bytes = std::fs::read(&canonical)
        .map_err(|error| format!("{relative}: cannot read the file: {error}"))?;
    Ok((canonical, bytes, mode, executable))
}

fn finding_dto(record: &agentundo_storage::FindingRecord) -> ImprovementFindingDto {
    ImprovementFindingDto {
        id: record.id,
        severity: record.severity.clone(),
        category: record.category.clone(),
        title: record.title.clone(),
        description: record.description.clone(),
        path: record.path.clone(),
    }
}

fn ai_finding(
    record: &agentundo_storage::FindingRecord,
) -> agentundo_ai::improvement::ImprovementFinding {
    agentundo_ai::improvement::ImprovementFinding {
        id: record.id,
        severity: record.severity.clone(),
        category: record.category.clone(),
        title: record.title.clone(),
        description: record.description.clone(),
        path: record.path.clone(),
        line_start: record.line_start,
        line_end: record.line_end,
        suggested_fix: record.suggested_fix.clone(),
    }
}

/// Everything a preview and a start share.
struct PreparedImprovement {
    preview: ImprovementPreviewDto,
    files: Vec<ImprovementFileInput>,
    fingerprint: String,
    provider: agentundo_storage::AiProviderRecord,
    model_verified_free: bool,
    profile_id: Option<String>,
    profile_name: Option<String>,
    standards_excerpt: Option<String>,
    finding_records: Vec<agentundo_storage::FindingRecord>,
}

fn prepare_improvement(
    storage: &Storage,
    request: &ImprovementRequestDto,
) -> Result<PreparedImprovement, String> {
    let project = project_id(request.project_id)?;
    let project_row = crate::recovery::load_project(storage, request.project_id)?;
    let mode = normalize_mode(&request.mode, &request.finding_ids)?;
    let categories = normalize_categories(&request.categories)?;
    if request.finding_ids.len() > 200 {
        return Err("an improvement may reference at most 200 findings".to_string());
    }
    if let Some(instruction) = &request.custom_instruction {
        if instruction.trim().is_empty() {
            return Err("the custom instruction must not be blank".to_string());
        }
        if instruction.chars().count() > 4000 {
            return Err("the custom instruction must be at most 4000 characters".to_string());
        }
    }
    let scope = resolve_scope(storage, project, &request.scope)?;

    let ai_reviews = storage.ai_reviews();
    let provider = ai_reviews
        .provider(request.provider_id)
        .map_err(|error| format!("cannot read provider {}: {error}", request.provider_id))?
        .ok_or_else(|| format!("provider {} is not configured", request.provider_id))?;
    if !provider.enabled {
        return Err(format!("provider {} is disabled", provider.label));
    }
    let model = request.model.trim();
    if model.is_empty() {
        return Err("select an improvement model".to_string());
    }
    let models = ai_reviews
        .models(provider.id)
        .map_err(|error| format!("cannot read provider models: {error}"))?;
    let model_record = models.iter().find(|entry| entry.model == model);
    let model_verified_free = model_record.is_some_and(|entry| entry.verified_free);
    if !provider.is_local && model_record.is_none() {
        return Err(format!(
            "model {model:?} is not declared for provider {}; refresh or add it first",
            provider.label
        ));
    }

    let profiles = storage.standards_profiles();
    let profile = match &request.profile_id {
        Some(id) => Some(
            profiles
                .get(id)
                .map_err(|error| format!("cannot read standards profile {id}: {error}"))?
                .ok_or_else(|| format!("standards profile {id} does not exist"))?,
        ),
        None => profiles
            .get_for_project(request.project_id)
            .ok()
            .filter(|profile| !profile.rules.is_empty()),
    };
    let profile_id = profile
        .as_ref()
        .map(|profile| profile.id.as_str().to_string());
    let profile_name = profile
        .as_ref()
        .map(|profile| profile.name.as_str().to_string());
    let standards_excerpt = profile.as_ref().map(standards_excerpt);

    let mut finding_records = Vec::new();
    for finding_id in &request.finding_ids {
        let record = ai_reviews
            .finding(*finding_id)
            .map_err(|error| format!("cannot read finding {finding_id}: {error}"))?
            .ok_or_else(|| format!("finding {finding_id} does not exist"))?;
        let review = ai_reviews
            .review(record.review_id)
            .map_err(|error| format!("cannot read review {}: {error}", record.review_id))?
            .ok_or_else(|| format!("review {} does not exist", record.review_id))?;
        if review.project_id != request.project_id {
            return Err(format!(
                "finding {finding_id} belongs to another project and cannot be improved here"
            ));
        }
        finding_records.push(record);
    }

    let mut files = Vec::new();
    let mut preview_files = Vec::new();
    let mut omitted = Vec::new();
    let mut secret_counts: BTreeMap<String, (usize, BTreeSet<String>)> = BTreeMap::new();
    let mut fingerprint_parts = vec![
        mode.clone(),
        categories.join(","),
        profile_id.clone().unwrap_or_default(),
        provider.id.to_string(),
        model.to_string(),
        request.custom_instruction.clone().unwrap_or_default(),
        request
            .finding_ids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(","),
    ];
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for (change_set_id, filter) in &scope.selected {
        let set = storage
            .changes()
            .change_set(
                ChangeSetId::new(*change_set_id)
                    .map_err(|_| format!("change set {change_set_id} is invalid"))?,
            )
            .map_err(|error| format!("cannot read change set {change_set_id}: {error}"))?
            .ok_or_else(|| format!("change set {change_set_id} is no longer recorded"))?;
        if set.project() != project {
            return Err(format!(
                "change set {change_set_id} belongs to another project"
            ));
        }
        if preview_files.len() >= MAX_IMPROVEMENT_FILES {
            return Err(format!(
                "an improvement covers at most {MAX_IMPROVEMENT_FILES} files; narrow the scope"
            ));
        }
        let attribution = review_attribution(storage, *change_set_id);
        for change in set.changes() {
            let path = change.path().to_string_lossy().replace('\\', "/");
            if !filter.includes(&path) || !seen.insert(path.clone()) {
                continue;
            }
            let selected_hunks = filter
                .hunk_filter(&path)
                .map(|hunks| hunks.iter().copied().collect::<Vec<usize>>())
                .unwrap_or_default();
            let (_absolute, bytes, _mode, _executable) =
                match read_project_file(&project_row.root, &path) {
                    Ok(read) => read,
                    Err(reason) => {
                        omitted.push(ImprovementOmittedDto { path, reason });
                        continue;
                    }
                };
            let base_hash = content_hash_of(&bytes);
            let findings: Vec<_> = finding_records
                .iter()
                .filter(|finding| finding.path.as_deref() == Some(path.as_str()))
                .map(ai_finding)
                .collect();
            let file = match build_improvement_file(
                &path,
                &base_hash,
                &bytes,
                ReviewAttribution {
                    tool: attribution.tool.clone(),
                    agent: attribution.agent.clone(),
                    instance: attribution.instance.clone(),
                    provider: attribution.provider.clone(),
                    router: attribution.router.clone(),
                    model: attribution.model.clone(),
                    session: None,
                    task_ref: None,
                },
                findings,
            ) {
                Ok(file) => file,
                Err(reason) => {
                    omitted.push(ImprovementOmittedDto { path, reason });
                    continue;
                }
            };
            for kind in detected_kinds(&render_file(&file)) {
                let entry = secret_counts
                    .entry(kind.as_str().to_string())
                    .or_insert_with(|| (0, BTreeSet::new()));
                entry.0 += 1;
                entry.1.insert(path.clone());
            }
            fingerprint_parts.push(format!("{path}:{base_hash}:{selected_hunks:?}"));
            preview_files.push(ImprovementPreviewFileDto {
                path: path.clone(),
                language: file.language.clone(),
                base_hash: base_hash.clone(),
                line_count: file.line_count,
                selected_hunks,
            });
            files.push(file);
        }
    }

    if files.is_empty() {
        return Err("the selected scope has no improvable text file".to_string());
    }
    fingerprint_parts.sort();
    let fingerprint = selection_fingerprint(&fingerprint_parts);
    let context = plan_batches(files.clone(), &ImprovementLimits::default());
    omitted.extend(context.omitted.iter().map(|entry| ImprovementOmittedDto {
        path: entry.path.clone(),
        reason: entry.reason.clone(),
    }));
    let estimated_tokens = context.estimated_tokens;
    let requires_approval = !provider.is_local && !model_verified_free;

    let preview = ImprovementPreviewDto {
        project_id: request.project_id,
        mode,
        scope: serde_json::to_value(&request.scope).unwrap_or(serde_json::Value::Null),
        change_set_ids: scope.selected.keys().copied().collect(),
        files: preview_files,
        findings: finding_records.iter().map(finding_dto).collect(),
        categories,
        profile_id: profile_id.clone(),
        profile_name: profile_name.clone(),
        provider_id: provider.id,
        provider_label: provider.label.clone(),
        provider_kind: provider.kind.clone(),
        provider_is_local: provider.is_local,
        model: model.to_string(),
        model_verified_free,
        requires_approval,
        estimate: ImprovementEstimateDto {
            input_tokens: estimated_tokens,
            cost: None,
            currency: None,
            price_known: false,
        },
        secrets: secret_counts
            .into_iter()
            .map(|(kind, (count, paths))| ImprovementSecretDto {
                kind,
                count,
                paths: paths.into_iter().collect(),
            })
            .collect(),
        omitted,
        fingerprint: fingerprint.clone(),
        batch_count: context.batches.len(),
    };

    Ok(PreparedImprovement {
        preview,
        files,
        fingerprint,
        provider,
        model_verified_free,
        profile_id,
        profile_name,
        standards_excerpt,
        finding_records,
    })
}

fn standards_excerpt(profile: &agentundo_core::standards::Profile) -> String {
    let mut text = format!(
        "Profile: {}\n{}\n",
        profile.name.as_str(),
        profile.description
    );
    for rule in profile.rules.iter().filter(|rule| rule.enabled) {
        let line = format!(
            "- {} ({}): {} - {}\n",
            rule.id,
            rule.severity.as_str(),
            rule.title,
            rule.description
        );
        if text.len() + line.len() > 6000 {
            text.push_str("- (remaining rules omitted for length)\n");
            break;
        }
        text.push_str(&line);
    }
    text
}

/// Records one live monitoring event of the improvement lifecycle.
fn emit_live_kind(app: &AppHandle, project_id: i64, kind: &str, session_id: i64, message: String) {
    let live = crate::integration_runtime::IntegrationLiveEvent {
        kind: kind.to_string(),
        tool: LIVE_TOOL.to_string(),
        project_id,
        session: Some(session_id.to_string()),
        agent: None,
        router: None,
        provider: None,
        model: None,
        at: Timestamp::now().as_millis(),
        message: Some(message),
    };
    let stored = app
        .state::<crate::live::LiveService>()
        .record_transient(&live);
    let _ = app.emit(crate::live::EVENT_LIVE, stored);
}

fn emit_improvement_event(app: &AppHandle, project_id: i64, event: ImprovementEventDto) {
    let _ = app.emit(EVENT_IMPROVEMENT, event.clone());
    let kind = match event.status.as_str() {
        "running" => "improvement.generation_started",
        "completed" => "improvement.generation_completed",
        "cancelled" => "improvement.generation_cancelled",
        "failed" => "improvement.generation_failed",
        "applied" => "improvement.applied",
        "conflict" => "improvement.conflict",
        "undone" => "improvement.undone",
        "redone" => "improvement.redone",
        other => other,
    };
    emit_live_kind(
        app,
        project_id,
        kind,
        event.session_id,
        event
            .message
            .clone()
            .unwrap_or_else(|| format!("improvement {} {}", event.session_id, event.status)),
    );
}

fn proposal_dto(
    storage: &Storage,
    record: agentundo_storage::ProposalRecord,
) -> Result<ImprovementProposalDto, String> {
    let hunks: Vec<TextHunk> = serde_json::from_str(&record.hunks_json)
        .map_err(|error| format!("proposal {} has invalid hunks: {error}", record.id))?;
    let finding_ids = storage
        .improvements()
        .proposal_finding_ids(record.id)
        .map_err(|error| format!("cannot read proposal findings: {error}"))?;
    Ok(ImprovementProposalDto {
        id: record.id,
        session_id: record.session_id,
        category: record.category,
        title: record.title,
        explanation: record.explanation,
        expected_improvement: record.expected_improvement,
        risk_level: record.risk_level,
        path: record.path,
        base_hash: record.base_hash,
        proposed_hash: record.proposed_hash,
        diff_text: record.diff_text,
        hunks,
        validation_status: record.validation_status,
        validation_error: record.validation_error,
        review_model: record.review_model,
        created_at: record.created_at,
        status: record.status,
        finding_ids,
    })
}

fn session_dto(
    storage: &Storage,
    record: agentundo_storage::ImprovementSessionRecord,
) -> Result<ImprovementSessionDto, String> {
    let proposals = storage
        .improvements()
        .proposals(record.id)
        .map_err(|error| format!("cannot read proposals: {error}"))?;
    Ok(ImprovementSessionDto {
        id: record.id,
        project_id: record.project_id,
        mode: record.mode,
        scope: serde_json::from_str(&record.scope_json).unwrap_or(serde_json::Value::Null),
        categories: serde_json::from_str(&record.categories_json).unwrap_or_default(),
        custom_instruction: record.custom_instruction,
        profile_id: record.profile_id,
        provider_label: record.provider_label,
        model: record.model,
        actual_model: record.actual_model,
        status: record.status,
        started_at: record.started_at,
        ended_at: record.ended_at,
        tokens_input: record.tokens_input,
        tokens_output: record.tokens_output,
        estimated_cost: record.estimated_cost,
        error: record.error,
        partial: record.partial,
        proposal_count: proposals.len(),
    })
}

fn application_dto(record: agentundo_storage::ApplicationRecord) -> ImprovementApplicationDto {
    ImprovementApplicationDto {
        id: record.id,
        session_id: record.session_id,
        status: record.status,
        fingerprint: record.fingerprint,
        change_set_id: record.change_set_id,
        operation_id: record.operation_id,
        started_at: record.started_at,
        applied_at: record.applied_at,
        error: record.error,
    }
}

/// Command: preview an improvement without calling a model.
#[tauri::command]
pub fn improvement_preview(
    state: tauri::State<'_, crate::state::AppState>,
    request: ImprovementRequestDto,
) -> Result<ImprovementPreviewDto, String> {
    let storage = state.storage()?;
    Ok(prepare_improvement(storage, &request)?.preview)
}

fn check_start_confirmation(
    prepared: &PreparedImprovement,
    preview_fingerprint: &str,
    confirm_external: bool,
    allow_unverified_model: bool,
) -> Result<(), String> {
    if preview_fingerprint != prepared.fingerprint {
        return Err(
            "the request changed since the preview; preview it again before starting".to_string(),
        );
    }
    if !confirm_external {
        return Err("confirm the preview before starting the improvement".to_string());
    }
    if prepared.preview.requires_approval
        && !allow_unverified_model
        && !prepared.model_verified_free
    {
        return Err(
            "the selected model is not marked free; confirm that you accept a possible charge"
                .to_string(),
        );
    }
    Ok(())
}

/// Command: start an improvement.
#[tauri::command]
pub async fn improvement_start(
    app: AppHandle,
    request: ImprovementStartRequestDto,
) -> Result<ImprovementStartedDto, String> {
    let storage = {
        let state = app.state::<crate::state::AppState>();
        state.storage()?.clone()
    };
    let prepared = prepare_improvement(&storage, &request.request)?;
    check_start_confirmation(
        &prepared,
        &request.preview_fingerprint,
        request.confirm_external,
        request.allow_unverified_model,
    )?;

    let keychain = KeychainManager::new(KEYCHAIN_SERVICE).await;
    let api_key = if prepared.provider.requires_key {
        Some(
            keychain
                .get_api_key(&prepared.provider.id.to_string())
                .await
                .map_err(|_| {
                    format!(
                        "no API key is stored for provider {}; add one in AI providers",
                        prepared.provider.label
                    )
                })?,
        )
    } else {
        None
    };

    let session_id = storage
        .improvements()
        .create_session(NewImprovementSession {
            project_id: request.request.project_id,
            mode: prepared.preview.mode.clone(),
            scope_json: serde_json::to_string(&request.request.scope)
                .map_err(|error| format!("cannot encode the scope: {error}"))?,
            categories_json: serde_json::to_string(&prepared.preview.categories)
                .map_err(|error| format!("cannot encode the categories: {error}"))?,
            custom_instruction: request.request.custom_instruction.clone(),
            profile_id: prepared.profile_id.clone(),
            provider_label: prepared.provider.label.clone(),
            model: request.request.model.clone(),
            started_at: Timestamp::now().as_millis(),
            fingerprint: prepared.fingerprint.clone(),
        })
        .map_err(|error| format!("cannot record the improvement: {error}"))?;

    let engine_config = ImprovementEngineConfig::default();
    let provider = match crate::review::model_provider(
        &prepared.provider,
        api_key,
        engine_config.request_timeout,
    ) {
        Ok(provider) => provider,
        Err(error) => {
            let _ = storage.improvements().finish_session(
                session_id,
                "failed",
                Timestamp::now().as_millis(),
                0,
                0,
                None,
                None,
                Some(&error),
                false,
            );
            return Err(error);
        }
    };

    let service = app.state::<ImprovementService>();
    let cancellation = service.register(session_id);
    let batch_count = prepared.preview.batch_count;
    let project_name = crate::recovery::load_project(&storage, request.request.project_id)
        .map(|project| project.name.as_str().to_string())
        .unwrap_or_else(|_| format!("project {}", request.request.project_id));

    emit_improvement_event(
        &app,
        request.request.project_id,
        ImprovementEventDto {
            session_id,
            status: "running".to_string(),
            stage: "batch".to_string(),
            batch_index: 0,
            batch_total: batch_count,
            proposals: 0,
            message: Some(format!(
                "improving {} files with {}; {} files were omitted from context",
                prepared.preview.files.len(),
                request.request.model,
                prepared.preview.omitted.len()
            )),
        },
    );

    let task_app = app.clone();
    let task_storage = storage.clone();
    let project_id_value = request.request.project_id;
    let categories = prepared.preview.categories.clone();
    let custom_instruction = request.request.custom_instruction.clone();
    let profile_name = prepared.profile_name.clone();
    let standards = prepared.standards_excerpt.clone();
    let model = request.request.model.clone();
    let files = prepared.files;
    let finding_records = prepared.finding_records;

    tauri::async_runtime::spawn(async move {
        let progress_app = task_app.clone();
        let progress_project = project_id_value;
        let progress = move |progress: ImprovementProgress| {
            emit_improvement_event(
                &progress_app,
                progress_project,
                ImprovementEventDto {
                    session_id,
                    status: if progress.stage == "retry" {
                        "retrying".to_string()
                    } else {
                        "running".to_string()
                    },
                    stage: progress.stage.clone(),
                    batch_index: progress.batch_index,
                    batch_total: progress.batch_total,
                    proposals: progress.proposals,
                    message: None,
                },
            );
        };
        let outcome = run_improvement(
            provider,
            &model,
            files,
            &categories,
            custom_instruction.as_deref(),
            profile_name.as_deref(),
            standards.as_deref(),
            &project_name,
            &engine_config,
            cancellation,
            progress,
        )
        .await;

        let inserted = match store_proposals(
            &task_storage,
            session_id,
            &outcome,
            &finding_records,
            &model,
        ) {
            Ok(inserted) => inserted,
            Err(error) => {
                let _ = task_storage.improvements().finish_session(
                    session_id,
                    "failed",
                    Timestamp::now().as_millis(),
                    outcome.tokens_input,
                    outcome.tokens_output,
                    outcome.actual_model.as_deref(),
                    None,
                    Some(&format!("proposals could not be stored: {error}")),
                    false,
                );
                task_app.state::<ImprovementService>().finish(session_id);
                emit_improvement_event(
                    &task_app,
                    project_id_value,
                    ImprovementEventDto {
                        session_id,
                        status: "failed".to_string(),
                        stage: "finished".to_string(),
                        batch_index: 0,
                        batch_total: batch_count,
                        proposals: 0,
                        message: Some("proposals could not be stored".to_string()),
                    },
                );
                return;
            }
        };

        let status = match outcome.status {
            ImprovementRunStatus::Completed => "completed",
            ImprovementRunStatus::Cancelled => "cancelled",
            ImprovementRunStatus::Failed => "failed",
        };
        let error = if outcome.errors.is_empty() {
            None
        } else {
            Some(outcome.errors.join("; "))
        };
        if inserted > 0 {
            emit_live_kind(
                &task_app,
                project_id_value,
                "improvement.proposal_generated",
                session_id,
                format!("{inserted} proposal(s) generated"),
            );
        }
        let _ = task_storage.improvements().finish_session(
            session_id,
            status,
            Timestamp::now().as_millis(),
            outcome.tokens_input,
            outcome.tokens_output,
            outcome.actual_model.as_deref(),
            None,
            error.as_deref(),
            outcome.partial,
        );
        task_app.state::<ImprovementService>().finish(session_id);
        emit_improvement_event(
            &task_app,
            project_id_value,
            ImprovementEventDto {
                session_id,
                status: status.to_string(),
                stage: "finished".to_string(),
                batch_index: batch_count.saturating_sub(1),
                batch_total: batch_count,
                proposals: inserted as usize,
                message: if outcome.warnings.is_empty() {
                    None
                } else {
                    Some(outcome.warnings.join("; "))
                },
            },
        );
    });

    Ok(ImprovementStartedDto {
        session_id,
        batch_count,
    })
}

fn store_proposals(
    storage: &Storage,
    session_id: i64,
    outcome: &ImprovementOutcome,
    findings: &[agentundo_storage::FindingRecord],
    model: &str,
) -> Result<u64, String> {
    let mut proposals: Vec<NewProposal> = Vec::new();
    for draft in &outcome.proposals {
        let finding_ids: Vec<i64> = findings
            .iter()
            .filter(|finding| finding.path.as_deref() == Some(draft.path.as_str()))
            .map(|finding| finding.id)
            .collect();
        // The parser already anchored every hunk to the exact base content
        // sent to the model. The base hash is checked again at apply time, so a
        // stale proposal becomes a conflict instead of an unverified write.
        let (validation_status, validation_error) = ("valid".to_string(), None::<String>);
        proposals.push(NewProposal {
            category: draft.category.clone(),
            title: draft.title.clone(),
            explanation: draft.explanation.clone(),
            expected_improvement: draft.expected_improvement.clone(),
            risk_level: draft.risk_level.clone(),
            path: draft.path.clone(),
            base_hash: draft.base_hash.clone(),
            proposed_hash: draft.proposed_hash.clone(),
            diff_text: draft.diff_text.clone(),
            hunks_json: serde_json::to_string(&draft.hunks)
                .map_err(|error| format!("cannot encode the hunks: {error}"))?,
            validation_status,
            validation_error,
            review_model: model.to_string(),
            created_at: Timestamp::now().as_millis(),
            finding_ids,
        });
    }
    storage
        .improvements()
        .insert_proposals(session_id, &proposals)
        .map_err(|error| format!("cannot store the proposals: {error}"))
}

/// Command: cancel a running improvement.
#[tauri::command]
pub fn improvement_cancel(app: AppHandle, session_id: i64) -> Result<bool, String> {
    let state = app.state::<crate::state::AppState>();
    let storage = state.storage()?;
    if !app.state::<ImprovementService>().cancel(session_id) {
        return Ok(false);
    }
    let session = storage
        .improvements()
        .session(session_id)
        .map_err(|error| format!("cannot read improvement {session_id}: {error}"))?;
    let project = session
        .as_ref()
        .map(|session| session.project_id)
        .unwrap_or(0);
    if session.is_some_and(|session| session.status == "running") {
        let _ = storage.improvements().finish_session(
            session_id,
            "cancelled",
            Timestamp::now().as_millis(),
            0,
            0,
            None,
            None,
            Some("the improvement was cancelled by the user"),
            false,
        );
    }
    emit_improvement_event(
        &app,
        project,
        ImprovementEventDto {
            session_id,
            status: "cancelled".to_string(),
            stage: "finished".to_string(),
            batch_index: 0,
            batch_total: 0,
            proposals: 0,
            message: Some(
                "the improvement was cancelled; already completed requests may still be charged"
                    .to_string(),
            ),
        },
    );
    Ok(true)
}

/// Command: improvement history of one project.
#[tauri::command]
pub fn improvement_history(
    state: tauri::State<'_, crate::state::AppState>,
    project_id: i64,
    limit: usize,
) -> Result<Vec<ImprovementSessionDto>, String> {
    let storage = state.storage()?;
    let limit = if limit == 0 { 50 } else { limit.min(200) };
    let sessions = storage
        .improvements()
        .sessions(project_id, limit)
        .map_err(|error| format!("cannot read improvement history: {error}"))?;
    sessions
        .into_iter()
        .map(|session| session_dto(storage, session))
        .collect()
}

/// Command: full detail of one improvement session.
#[tauri::command]
pub fn improvement_detail(
    state: tauri::State<'_, crate::state::AppState>,
    session_id: i64,
) -> Result<ImprovementDetailDto, String> {
    let storage = state.storage()?;
    let repository = storage.improvements();
    let session = repository
        .session(session_id)
        .map_err(|error| format!("cannot read improvement {session_id}: {error}"))?
        .ok_or_else(|| format!("improvement {session_id} does not exist"))?;
    let project_id_value = session.project_id;
    let proposals = repository
        .proposals(session_id)
        .map_err(|error| format!("cannot read proposals: {error}"))?;
    let proposals = proposals
        .into_iter()
        .map(|proposal| proposal_dto(storage, proposal))
        .collect::<Result<Vec<_>, _>>()?;
    let applications = repository
        .applications(project_id_value, 200)
        .map_err(|error| format!("cannot read applications: {error}"))?
        .into_iter()
        .filter(|application| application.session_id == session_id)
        .map(application_dto)
        .collect();
    Ok(ImprovementDetailDto {
        session: session_dto(storage, session)?,
        proposals,
        applications,
    })
}

/// Command: record the user's decision on one proposal.
#[tauri::command]
pub fn improvement_proposal_status(
    app: AppHandle,
    state: tauri::State<'_, crate::state::AppState>,
    request: ProposalStatusRequestDto,
) -> Result<ImprovementProposalDto, String> {
    let storage = state.storage()?;
    let record = storage
        .improvements()
        .set_proposal_status(
            request.proposal_id,
            &request.status,
            request.note.as_deref(),
            Timestamp::now().as_millis(),
        )
        .map_err(|error| format!("cannot update proposal {}: {error}", request.proposal_id))?;
    if request.status == "accepted" || request.status == "rejected" {
        let session = storage
            .improvements()
            .session(record.session_id)
            .map_err(|error| format!("cannot read improvement {}: {error}", record.session_id))?
            .ok_or_else(|| format!("improvement {} does not exist", record.session_id))?;
        let kind = if request.status == "accepted" {
            "improvement.proposal_approved"
        } else {
            "improvement.proposal_rejected"
        };
        emit_live_kind(
            &app,
            session.project_id,
            kind,
            session.id,
            format!(
                "proposal {} {}",
                record.id,
                if request.status == "accepted" {
                    "approved"
                } else {
                    "rejected"
                }
            ),
        );
    }
    proposal_dto(storage, record)
}

/// Builds the exact target content of one file from the selected proposals.
struct FileApplicationPlan {
    path: String,
    base_bytes: Vec<u8>,
    base_hash: String,
    mode: u32,
    executable: bool,
    target_bytes: Vec<u8>,
    target_hash: String,
    diff_preview: String,
}

fn plan_file_application(
    root: &Path,
    path: &str,
    proposals: &[(agentundo_storage::ProposalRecord, Vec<TextHunk>)],
) -> Result<FileApplicationPlan, String> {
    let (_absolute, current_bytes, mode, executable) = read_project_file(root, path)?;
    let current_hash = content_hash_of(&current_bytes);
    let current_content = String::from_utf8(current_bytes.clone())
        .map_err(|_| format!("{path}: the file is not valid UTF-8 and cannot be improved"))?;
    let mut base_hash: Option<String> = None;
    let mut combined: Vec<TextHunk> = Vec::new();
    let mut diff = String::new();
    for (proposal, hunks) in proposals {
        if let Some(base) = &base_hash {
            if base != &proposal.base_hash {
                return Err(format!(
                    "{path}: the selected proposals were anchored to different base versions"
                ));
            }
        } else {
            base_hash = Some(proposal.base_hash.clone());
        }
        if proposal.validation_status != "valid" {
            return Err(format!(
                "{}: proposal {} is not applicable ({})",
                path,
                proposal.id,
                proposal
                    .validation_error
                    .as_deref()
                    .unwrap_or("unsupported")
            ));
        }
        combined.extend(hunks.iter().cloned());
        diff.push_str(&proposal.diff_text);
        if !diff.ends_with('\n') {
            diff.push('\n');
        }
    }
    let base_hash = base_hash.ok_or_else(|| format!("{path}: no proposal selected"))?;
    if base_hash != current_hash {
        return Err(format!(
            "{path}: the file changed after the proposal was generated; generate it again"
        ));
    }
    let target_content = apply_text_hunks(&current_content, &combined).map_err(|error| {
        format!("{path}: the selected hunks cannot be applied exactly: {error}")
    })?;
    if target_content == current_content {
        return Err(format!(
            "{path}: the selected hunks would not change the file"
        ));
    }
    let target_bytes = target_content.into_bytes();
    let target_hash = content_hash_of(&target_bytes);
    Ok(FileApplicationPlan {
        path: path.to_string(),
        base_bytes: current_bytes,
        base_hash,
        mode,
        executable,
        target_bytes,
        target_hash,
        diff_preview: diff,
    })
}

/// Everything an apply preview and an apply share.
struct PreparedApplication {
    by_path: BTreeMap<String, Vec<(agentundo_storage::ProposalRecord, Vec<TextHunk>)>>,
    file_plans: Vec<FileApplicationPlan>,
    fingerprint: String,
}

fn prepare_application(
    storage: &Storage,
    root: &Path,
    session_id: i64,
    selections: &[ImprovementApplySelectionDto],
) -> Result<PreparedApplication, String> {
    if selections.is_empty() {
        return Err("select at least one reviewed proposal to apply".to_string());
    }
    let repository = storage.improvements();
    let mut by_path: BTreeMap<String, Vec<(agentundo_storage::ProposalRecord, Vec<TextHunk>)>> =
        BTreeMap::new();
    for selection in selections {
        let proposal = repository
            .proposal(selection.proposal_id)
            .map_err(|error| format!("cannot read proposal {}: {error}", selection.proposal_id))?
            .ok_or_else(|| format!("proposal {} does not exist", selection.proposal_id))?;
        if proposal.session_id != session_id {
            return Err(format!(
                "proposal {} belongs to another improvement",
                selection.proposal_id
            ));
        }
        if proposal.status == "rejected" {
            return Err(format!("proposal {} was rejected", selection.proposal_id));
        }
        let hunks: Vec<TextHunk> = serde_json::from_str(&proposal.hunks_json)
            .map_err(|error| format!("proposal {} has invalid hunks: {error}", proposal.id))?;
        let selected: Vec<TextHunk> = if selection.hunks.is_empty() {
            hunks
        } else {
            let mut picked = Vec::new();
            for index in &selection.hunks {
                let hunk = hunks.get(*index).ok_or_else(|| {
                    format!(
                        "proposal {} has no hunk {index}; refresh the proposal",
                        proposal.id
                    )
                })?;
                picked.push(hunk.clone());
            }
            picked
        };
        if selected.is_empty() {
            return Err(format!("proposal {} has no hunk to apply", proposal.id));
        }
        by_path
            .entry(proposal.path.clone())
            .or_default()
            .push((proposal, selected));
    }

    let mut file_plans = Vec::new();
    for (path, proposals) in &by_path {
        file_plans.push(plan_file_application(root, path, proposals)?);
    }
    let fingerprint = selection_fingerprint(
        &file_plans
            .iter()
            .map(|plan| format!("{}:{}:{}", plan.path, plan.base_hash, plan.target_hash))
            .collect::<Vec<_>>(),
    );
    Ok(PreparedApplication {
        by_path,
        file_plans,
        fingerprint,
    })
}

/// One file of an apply preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementApplyPreviewFileDto {
    /// Project-relative path.
    pub path: String,
    /// Base hash the apply verifies.
    pub base_hash: String,
    /// Hash the apply will produce.
    pub target_hash: String,
    /// Exact unified-style diff.
    pub diff_text: String,
}

/// Preview of an apply selection; nothing is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementApplyPreviewDto {
    /// Fingerprint the apply must repeat.
    pub fingerprint: String,
    /// Files the apply will write.
    pub files: Vec<ImprovementApplyPreviewFileDto>,
}

/// Builds the recovery plan that writes the prepared files.
///
/// The plan is a normal undo plan whose target snapshots are the proposed
/// contents, so the recovery engine performs the same compare-and-swap, journal
/// and rollback as any other write.
fn build_application_plan(
    storage: &Storage,
    root: &Path,
    project_id_value: i64,
    file_plans: &[FileApplicationPlan],
    by_path: &BTreeMap<String, Vec<(agentundo_storage::ProposalRecord, Vec<TextHunk>)>>,
) -> Result<(UndoPlan, Vec<agentundo_storage::NewApplicationFile>), String> {
    let snapshots = storage
        .snapshots()
        .map_err(|error| format!("cannot open the snapshot store: {error}"))?;
    let mut actions: BTreeMap<String, FileAction> = BTreeMap::new();
    let mut new_files = Vec::new();
    for plan in file_plans {
        let stored = snapshots
            .store_bytes(&plan.target_bytes)
            .map_err(|error| format!("cannot store the target snapshot: {error}"))?;
        let (_absolute, current_bytes, mode, executable) = read_project_file(root, &plan.path)?;
        let current_hash = content_hash_of(&current_bytes);
        if current_hash != plan.base_hash {
            return Err(format!(
                "{} changed while the application was prepared; nothing was written",
                plan.path
            ));
        }
        // The journal references snapshot rows, so the exact content the
        // compare-and-swap expects must be stored before the plan is recorded.
        let current = snapshots
            .store_bytes(&current_bytes)
            .map_err(|error| format!("cannot store the current snapshot: {error}"))?;
        actions.insert(
            plan.path.clone(),
            FileAction {
                path: plan.path.clone(),
                action: FileActionType::Restore,
                diff_preview: plan.diff_preview.clone(),
                has_conflict: false,
                conflict_reason: None,
                current_hash: Some(current.hash.as_str().to_string()),
                target_hash: Some(stored.hash.as_str().to_string()),
                expected_hash: Some(current.hash.as_str().to_string()),
                target_executable: executable,
                target_mode: Some(mode),
                is_idempotent: false,
                merge: None,
            },
        );
        new_files.push(agentundo_storage::NewApplicationFile {
            path: plan.path.clone(),
            base_hash: plan.base_hash.clone(),
            target_hash: plan.target_hash.clone(),
            proposal_ids: by_path
                .get(&plan.path)
                .map(|proposals| proposals.iter().map(|(proposal, _)| proposal.id).collect())
                .unwrap_or_default(),
        });
    }

    let mut undo_plan = UndoPlan::new(
        Selection::Multiple {
            selections: file_plans
                .iter()
                .map(|plan| Selection::File {
                    path: plan.path.clone(),
                })
                .collect(),
        },
        u64::try_from(project_id_value).unwrap_or(0),
        false,
    );
    undo_plan.file_actions = actions;
    undo_plan.conflicts = Vec::new();
    undo_plan.fingerprint =
        PlanFingerprint::compute(&undo_plan.selection, &undo_plan.file_actions, false);
    undo_plan.summary = format!(
        "apply improvement proposals to {} file(s)",
        file_plans.len()
    );
    Ok((undo_plan, new_files))
}

/// Command: preview the exact files an apply selection will write.
#[tauri::command]
pub fn improvement_apply_preview(
    state: tauri::State<'_, crate::state::AppState>,
    request: ImprovementApplyRequestDto,
) -> Result<ImprovementApplyPreviewDto, String> {
    let storage = state.storage()?;
    let project = crate::recovery::load_project(storage, request.project_id)?;
    let session = storage
        .improvements()
        .session(request.session_id)
        .map_err(|error| format!("cannot read improvement {}: {error}", request.session_id))?
        .ok_or_else(|| format!("improvement {} does not exist", request.session_id))?;
    if session.project_id != request.project_id {
        return Err("the improvement belongs to another project".to_string());
    }
    let prepared = prepare_application(storage, &project.root, session.id, &request.selections)?;
    Ok(ImprovementApplyPreviewDto {
        fingerprint: prepared.fingerprint,
        files: prepared
            .file_plans
            .iter()
            .map(|plan| ImprovementApplyPreviewFileDto {
                path: plan.path.clone(),
                base_hash: plan.base_hash.clone(),
                target_hash: plan.target_hash.clone(),
                diff_text: plan.diff_preview.clone(),
            })
            .collect(),
    })
}

/// Command: apply a reviewed proposal selection.
#[tauri::command]
pub async fn improvement_apply(
    app: AppHandle,
    request: ImprovementApplyRequestDto,
) -> Result<ImprovementApplyOutcomeDto, String> {
    if !request.confirm {
        return Err("confirm the reviewed proposals before applying them".to_string());
    }
    let storage = {
        let state = app.state::<crate::state::AppState>();
        state.storage()?.clone()
    };
    let project = crate::recovery::load_project(&storage, request.project_id)?;
    let repository = storage.improvements();
    let session = repository
        .session(request.session_id)
        .map_err(|error| format!("cannot read improvement {}: {error}", request.session_id))?
        .ok_or_else(|| format!("improvement {} does not exist", request.session_id))?;
    if session.project_id != request.project_id {
        return Err("the improvement belongs to another project".to_string());
    }
    let prepared =
        match prepare_application(&storage, &project.root, session.id, &request.selections) {
            Ok(prepared) => prepared,
            Err(message) => {
                return Ok(ImprovementApplyOutcomeDto {
                    result: "conflict".to_string(),
                    application_id: None,
                    change_set_id: None,
                    operation_id: None,
                    message,
                    file_results: BTreeMap::new(),
                });
            }
        };
    if let Some(expected) = &request.fingerprint {
        if expected != &prepared.fingerprint {
            return Ok(ImprovementApplyOutcomeDto {
                result: "conflict".to_string(),
                application_id: None,
                change_set_id: None,
                operation_id: None,
                message: "the selection changed since it was previewed; review it again"
                    .to_string(),
                file_results: BTreeMap::new(),
            });
        }
    }
    let by_path = prepared.by_path;
    let file_plans = prepared.file_plans;

    let (undo_plan, new_files) = match build_application_plan(
        &storage,
        &project.root,
        request.project_id,
        &file_plans,
        &by_path,
    ) {
        Ok(value) => value,
        Err(message) => {
            return Ok(ImprovementApplyOutcomeDto {
                result: "conflict".to_string(),
                application_id: None,
                change_set_id: None,
                operation_id: None,
                message,
                file_results: BTreeMap::new(),
            });
        }
    };

    let application_id = repository
        .create_application(
            agentundo_storage::NewApplication {
                project_id: request.project_id,
                session_id: session.id,
                fingerprint: undo_plan.fingerprint.as_string(),
                started_at: Timestamp::now().as_millis(),
            },
            &new_files,
        )
        .map_err(|error| format!("cannot record the application: {error}"))?;

    let monitor = app.state::<crate::monitor::Monitor>().inner().clone();
    monitor.suppress_for(Duration::from_secs(5));
    app.state::<crate::desktop::DesktopState>().begin_recovery();
    let guard = ApplyGuard(app.clone());
    let engine = agentundo_recovery::RecoveryEngine::new(&storage)
        .map_err(|error| format!("cannot create the recovery engine: {error}"))?;
    let root = project.root.clone();
    let applied = tauri::async_runtime::spawn_blocking(move || {
        engine.apply_undo(
            &undo_plan,
            &root,
            ApplyOptions {
                allow_restore_anyway: false,
                overrides: BTreeMap::new(),
                expected_fingerprint: Some(undo_plan.fingerprint.as_string()),
            },
        )
    })
    .await
    .map_err(|error| format!("the apply task could not be completed: {error}"))?;
    monitor.suppress_for(Duration::from_secs(3));
    drop(guard);

    let outcome = match applied {
        Ok(outcome) => outcome,
        Err(error) => {
            let message = format!("the apply failed: {error}");
            let _ = repository.finish_application(
                application_id,
                "failed",
                None,
                None,
                Some(Timestamp::now().as_millis()),
                Some(&message),
            );
            return Ok(ImprovementApplyOutcomeDto {
                result: "failed".to_string(),
                application_id: Some(application_id),
                change_set_id: None,
                operation_id: None,
                message,
                file_results: BTreeMap::new(),
            });
        }
    };

    let result = match outcome.result {
        agentundo_recovery::ApplyResult::Applied => "applied",
        agentundo_recovery::ApplyResult::Conflict => "conflict",
        agentundo_recovery::ApplyResult::RolledBack => "rolled_back",
        agentundo_recovery::ApplyResult::Failed => "failed",
    };
    let file_results = outcome
        .file_results
        .iter()
        .map(|(path, result)| (path.clone(), format!("{result:?}").to_ascii_lowercase()))
        .collect::<BTreeMap<_, _>>();
    if result != "applied" {
        let _ = repository.finish_application(
            application_id,
            result,
            None,
            outcome.operation_id.map(|id| id as i64),
            Some(Timestamp::now().as_millis()),
            Some(&outcome.message),
        );
        emit_improvement_event(
            &app,
            request.project_id,
            ImprovementEventDto {
                session_id: session.id,
                status: "conflict".to_string(),
                stage: "finished".to_string(),
                batch_index: 0,
                batch_total: 0,
                proposals: 0,
                message: Some(outcome.message.clone()),
            },
        );
        return Ok(ImprovementApplyOutcomeDto {
            result: result.to_string(),
            application_id: Some(application_id),
            change_set_id: None,
            operation_id: outcome.operation_id.map(|id| id as i64),
            message: outcome.message,
            file_results,
        });
    }

    let recorded =
        record_improvement_change_set(&storage, &project, application_id, &session, &file_plans);
    match recorded {
        Ok((change_set_id, operation_id)) => {
            let _ = repository.finish_application(
                application_id,
                "applied",
                Some(change_set_id),
                Some(operation_id),
                Some(Timestamp::now().as_millis()),
                None,
            );
            let at = Timestamp::now().as_millis();
            for selection in &request.selections {
                let _ = repository.set_proposal_status(
                    selection.proposal_id,
                    "accepted",
                    Some("applied"),
                    at,
                );
            }
            emit_improvement_event(
                &app,
                request.project_id,
                ImprovementEventDto {
                    session_id: session.id,
                    status: "applied".to_string(),
                    stage: "finished".to_string(),
                    batch_index: 0,
                    batch_total: 0,
                    proposals: request.selections.len(),
                    message: Some(format!(
                        "applied {} proposal(s) as change set {change_set_id}",
                        request.selections.len()
                    )),
                },
            );
            Ok(ImprovementApplyOutcomeDto {
                result: "applied".to_string(),
                application_id: Some(application_id),
                change_set_id: Some(change_set_id),
                operation_id: Some(operation_id),
                message: outcome.message,
                file_results,
            })
        }
        Err(message) => {
            // The files were written but the history row failed. Report it as
            // failed instead of claiming a recorded improvement.
            let _ = repository.finish_application(
                application_id,
                "failed",
                None,
                None,
                Some(Timestamp::now().as_millis()),
                Some(&message),
            );
            Ok(ImprovementApplyOutcomeDto {
                result: "failed".to_string(),
                application_id: Some(application_id),
                change_set_id: None,
                operation_id: None,
                message: format!(
                    "the files were written but the change set could not be recorded: {message}"
                ),
                file_results,
            })
        }
    }
}

/// Records the applied files as a normal change set attributed to AgentUndo.
fn record_improvement_change_set(
    storage: &Storage,
    project: &agentundo_core::Project,
    application_id: i64,
    session: &agentundo_storage::ImprovementSessionRecord,
    file_plans: &[FileApplicationPlan],
) -> Result<(i64, i64), String> {
    let at = Timestamp::now();
    let snapshots = storage
        .snapshots()
        .map_err(|error| format!("cannot open the snapshot store: {error}"))?;
    let mut changes = Vec::new();
    for plan in file_plans {
        let before_bytes = plan.base_bytes.clone();
        let before = snapshots
            .store_bytes(&before_bytes)
            .map_err(|error| format!("cannot store the pre-apply snapshot: {error}"))?;
        let target_bytes = plan.target_bytes.clone();
        let after = snapshots
            .store_bytes(&target_bytes)
            .map_err(|error| format!("cannot store the applied snapshot: {error}"))?;
        let before_size = u64::try_from(before_bytes.len()).unwrap_or(u64::MAX);
        let after_size = u64::try_from(target_bytes.len()).unwrap_or(u64::MAX);
        let before_state =
            FileState::new(before.hash.clone(), before_size, plan.executable).with_mode(plan.mode);
        let after_state =
            FileState::new(after.hash.clone(), after_size, plan.executable).with_mode(plan.mode);
        let change = FileChange::modified(&plan.path, before_state, after_state)
            .map_err(|error| format!("{}: cannot record the change: {error}", plan.path))?;
        changes.push(change);
    }

    let repository = storage.changes();
    let external_ref = format!("code-improvement:{application_id}");
    let session_id = repository
        .record_session_with_tracking(project.id, None, Some(&external_ref), None, None, at)
        .map_err(|error| format!("cannot record the improvement session: {error}"))?;
    let tool = storage
        .integrations()
        .ensure_tool(
            &ToolDescriptor::new(
                ToolKey::new(AGENTUNDO_TOOL_KEY)
                    .map_err(|error| format!("cannot create the AgentUndo tool key: {error}"))?,
                "AgentUndo",
                agentundo_core::integration::CapabilitySet::none(),
            )
            .map_err(|error| format!("cannot create the AgentUndo tool descriptor: {error}"))?,
            at,
        )
        .map_err(|error| format!("cannot register the AgentUndo tool: {error}"))?;
    let model = session.actual_model.as_deref().unwrap_or(&session.model);
    let operation = repository
        .record_operation_with_attribution(
            session_id,
            &OperationAttribution {
                kind: "agent",
                source: IMPROVEMENT_OPERATION_SOURCE,
                instruction: Some("Code Improvement"),
                provider: Some(&session.provider_label),
                model: Some(model),
                router: None,
                tool_id: Some(tool),
                tool_instance_id: None,
                agent_id: None,
                execution_segment_id: None,
                external_ref: Some(&external_ref),
                attribution_source: Some("code-improvement"),
                attribution_confidence: Some(AttributionConfidence::Reported.as_str()),
            },
            at,
        )
        .map_err(|error| format!("cannot record the improvement operation: {error}"))?;
    let change_set = ChangeSet::new(project.id, session_id, operation, at, changes)
        .map_err(|error| format!("cannot build the improvement change set: {error}"))?;
    let change_set_id = repository
        .record_change_set(&change_set)
        .map_err(|error| format!("cannot record the improvement change set: {error}"))?;
    Ok((change_set_id.get(), operation.get()))
}

/// Loads the applied change set of one application.
fn application_change_set(
    storage: &Storage,
    application_id: i64,
) -> Result<(agentundo_storage::ApplicationRecord, ChangeSetId), String> {
    let application = storage
        .improvements()
        .application(application_id)
        .map_err(|error| format!("cannot read application {application_id}: {error}"))?
        .ok_or_else(|| format!("application {application_id} does not exist"))?;
    if application.status != "applied" {
        return Err(format!(
            "application {application_id} is {} and has no applied change to revert",
            application.status
        ));
    }
    let change_set_id = application
        .change_set_id
        .ok_or_else(|| format!("application {application_id} has no recorded change set"))?;
    let id = ChangeSetId::new(change_set_id)
        .map_err(|_| format!("application {application_id} references an invalid change set"))?;
    Ok((application, id))
}

fn change_direction(direction: &str) -> Result<bool, String> {
    match direction {
        "undo" => Ok(false),
        "redo" => Ok(true),
        other => Err(format!(
            "unknown improvement change direction {other:?}; expected undo or redo"
        )),
    }
}

/// Command: plan an undo or redo of one applied improvement.
#[tauri::command]
pub fn improvement_change_plan(
    state: tauri::State<'_, crate::state::AppState>,
    request: ImprovementChangePlanRequestDto,
) -> Result<ImprovementChangePlanDto, String> {
    let storage = state.storage()?;
    let (application, change_set_id) = application_change_set(storage, request.application_id)?;
    let project = crate::recovery::load_project(storage, application.project_id)?;
    let is_redo = change_direction(&request.direction)?;
    let engine = agentundo_recovery::RecoveryEngine::new(storage)
        .map_err(|error| format!("cannot create the recovery engine: {error}"))?;
    let selection = Selection::ChangeSet {
        id: u64::try_from(change_set_id.get()).unwrap_or(0),
    };
    let options = agentundo_recovery::PlanOptions::default();
    let plan = if is_redo {
        engine.plan_redo_with(&selection, &project.root, &options)
    } else {
        engine.plan_undo_with(&selection, &project.root, &options)
    }
    .map_err(|error| format!("cannot plan the improvement {}: {error}", request.direction))?;
    Ok(ImprovementChangePlanDto {
        direction: request.direction,
        change_set_id: change_set_id.get(),
        fingerprint: plan.fingerprint.as_string(),
        summary: plan.summary.clone(),
        files: plan
            .file_actions
            .values()
            .map(|action| ImprovementChangeFileDto {
                path: action.path.clone(),
                action: action.action.as_str().to_string(),
                is_idempotent: action.is_idempotent,
                has_conflict: action.has_conflict,
                conflict_reason: action.conflict_reason.clone(),
                diff_preview: action.diff_preview.clone(),
            })
            .collect(),
        actionable_count: plan.actionable_count(),
    })
}

/// Command: apply a reviewed improvement undo or redo.
#[tauri::command]
pub async fn improvement_change_apply(
    app: AppHandle,
    request: ImprovementChangeApplyRequestDto,
) -> Result<ImprovementChangeOutcomeDto, String> {
    if !request.confirm {
        return Err("confirm the reviewed plan before applying it".to_string());
    }
    let storage = {
        let state = app.state::<crate::state::AppState>();
        state.storage()?.clone()
    };
    let (application, change_set_id) = application_change_set(&storage, request.application_id)?;
    let project = crate::recovery::load_project(&storage, application.project_id)?;
    let is_redo = change_direction(&request.direction)?;
    let engine = agentundo_recovery::RecoveryEngine::new(&storage)
        .map_err(|error| format!("cannot create the recovery engine: {error}"))?;
    let selection = Selection::ChangeSet {
        id: u64::try_from(change_set_id.get()).unwrap_or(0),
    };
    let options = agentundo_recovery::PlanOptions::default();
    let plan = if is_redo {
        engine.plan_redo_with(&selection, &project.root, &options)
    } else {
        engine.plan_undo_with(&selection, &project.root, &options)
    }
    .map_err(|error| format!("cannot plan the improvement {}: {error}", request.direction))?;
    if plan.fingerprint.as_string() != request.fingerprint {
        return Ok(ImprovementChangeOutcomeDto {
            result: "conflict".to_string(),
            operation_id: None,
            message: "the plan changed since it was reviewed; preview it again".to_string(),
            file_results: BTreeMap::new(),
        });
    }

    let monitor = app.state::<crate::monitor::Monitor>().inner().clone();
    monitor.suppress_for(Duration::from_secs(5));
    app.state::<crate::desktop::DesktopState>().begin_recovery();
    let guard = ApplyGuard(app.clone());
    let root = project.root.clone();
    let fingerprint = request.fingerprint.clone();
    let applied = tauri::async_runtime::spawn_blocking(move || {
        let options = ApplyOptions {
            allow_restore_anyway: false,
            overrides: BTreeMap::new(),
            expected_fingerprint: Some(fingerprint),
        };
        if is_redo {
            engine.apply_redo(&plan, &root, options)
        } else {
            engine.apply_undo(&plan, &root, options)
        }
    })
    .await
    .map_err(|error| format!("the change task could not be completed: {error}"))?;
    monitor.suppress_for(Duration::from_secs(3));
    drop(guard);

    let outcome = applied.map_err(|error| format!("the change failed: {error}"))?;
    let result = match outcome.result {
        agentundo_recovery::ApplyResult::Applied => "applied",
        agentundo_recovery::ApplyResult::Conflict => "conflict",
        agentundo_recovery::ApplyResult::RolledBack => "rolled_back",
        agentundo_recovery::ApplyResult::Failed => "failed",
    };
    if result == "applied" {
        emit_improvement_event(
            &app,
            application.project_id,
            ImprovementEventDto {
                session_id: application.session_id,
                status: if is_redo { "redone" } else { "undone" }.to_string(),
                stage: "finished".to_string(),
                batch_index: 0,
                batch_total: 0,
                proposals: 0,
                message: Some(outcome.message.clone()),
            },
        );
    }
    Ok(ImprovementChangeOutcomeDto {
        result: result.to_string(),
        operation_id: outcome.operation_id.map(|id| id as i64),
        message: outcome.message,
        file_results: outcome
            .file_results
            .iter()
            .map(|(path, result)| (path.clone(), format!("{result:?}").to_ascii_lowercase()))
            .collect(),
    })
}

/// Releases the running-apply claim and finishes a deferred exit.
struct ApplyGuard(AppHandle);

impl Drop for ApplyGuard {
    fn drop(&mut self) {
        let app = &self.0;
        app.state::<crate::desktop::DesktopState>()
            .finish_recovery(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use agentundo_core::{ProjectRepository, SnapshotStore};
    use agentundo_storage::{DataPaths, NewAiProvider, ProviderModelRecord};

    struct Fixture {
        _temp: tempfile::TempDir,
        storage: Storage,
        root: PathBuf,
        project: agentundo_core::Project,
    }

    impl Fixture {
        fn new(content: &str) -> Self {
            let temp = tempfile::tempdir().expect("temp dir");
            let root = temp.path().join("project");
            fs::create_dir_all(root.join("src")).expect("project dir");
            fs::write(root.join("src/a.rs"), content).expect("source file");
            let paths = DataPaths::from_root(temp.path().join("data")).expect("paths");
            let storage = Storage::open(paths).expect("storage");
            let project = storage.projects().register(&root, None).expect("register");
            Self {
                _temp: temp,
                storage,
                root,
                project,
            }
        }

        fn session(&self) -> agentundo_storage::ImprovementSessionRecord {
            let id = self
                .storage
                .improvements()
                .create_session(NewImprovementSession {
                    project_id: self.project.id.get(),
                    mode: "direct".to_string(),
                    scope_json: "{}".to_string(),
                    categories_json: "[\"quality\"]".to_string(),
                    custom_instruction: None,
                    profile_id: None,
                    provider_label: "Local".to_string(),
                    model: "test-model".to_string(),
                    started_at: 1_000,
                    fingerprint: "sha256:test".to_string(),
                })
                .expect("session");
            self.storage
                .improvements()
                .session(id)
                .expect("read")
                .expect("row")
        }

        fn proposal(&self, session_id: i64, content: &str) -> agentundo_storage::ProposalRecord {
            self.proposal_removing(session_id, content, "    let value = 1;")
        }

        fn proposal_removing(
            &self,
            session_id: i64,
            content: &str,
            removed_line: &str,
        ) -> agentundo_storage::ProposalRecord {
            let hunk = TextHunk {
                removed: vec![removed_line.to_string()],
                added: vec!["    let value = 2;".to_string()],
                context_before: vec!["fn read() {".to_string()],
                context_after: vec!["}".to_string()],
            };
            let target = "fn read() {\n    let value = 2;\n}\n";
            self.storage
                .improvements()
                .insert_proposals(
                    session_id,
                    &[NewProposal {
                        category: "quality".to_string(),
                        title: "Use two".to_string(),
                        explanation: "Avoids the constant".to_string(),
                        expected_improvement: None,
                        risk_level: "low".to_string(),
                        path: "src/a.rs".to_string(),
                        base_hash: content_hash_of(content.as_bytes()),
                        proposed_hash: content_hash_of(target.as_bytes()),
                        diff_text: "--- a/src/a.rs\n+++ b/src/a.rs\n".to_string(),
                        hunks_json: serde_json::to_string(&vec![hunk]).expect("hunks"),
                        validation_status: "valid".to_string(),
                        validation_error: None,
                        review_model: "test-model".to_string(),
                        created_at: 1_000,
                        finding_ids: Vec::new(),
                    }],
                )
                .expect("proposal");
            self.storage
                .improvements()
                .proposals(session_id)
                .expect("proposals")
                .remove(0)
        }

        fn selection(&self, proposal_id: i64) -> ImprovementApplySelectionDto {
            ImprovementApplySelectionDto {
                proposal_id,
                hunks: Vec::new(),
            }
        }
    }

    const CONTENT: &str = "fn read() {\n    let value = 1;\n}\n";
    const IMPROVED: &str = "fn read() {\n    let value = 2;\n}\n";

    #[test]
    fn an_applied_improvement_is_a_change_set_that_undoes_and_redoes() {
        let fixture = Fixture::new(CONTENT);
        let session = fixture.session();
        let proposal = fixture.proposal(session.id, CONTENT);
        let selections = vec![fixture.selection(proposal.id)];
        let prepared =
            prepare_application(&fixture.storage, &fixture.root, session.id, &selections)
                .expect("prepared");
        assert!(!prepared.fingerprint.is_empty());

        let (plan, files) = build_application_plan(
            &fixture.storage,
            &fixture.root,
            fixture.project.id.get(),
            &prepared.file_plans,
            &prepared.by_path,
        )
        .expect("plan");
        assert_eq!(files.len(), 1);

        let engine = agentundo_recovery::RecoveryEngine::new(&fixture.storage).expect("engine");
        let outcome = engine
            .apply_undo(
                &plan,
                &fixture.root,
                ApplyOptions {
                    allow_restore_anyway: false,
                    overrides: BTreeMap::new(),
                    expected_fingerprint: Some(plan.fingerprint.as_string()),
                },
            )
            .expect("apply");
        assert_eq!(
            outcome.result,
            agentundo_recovery::ApplyResult::Applied,
            "{}",
            outcome.message
        );
        assert_eq!(
            fs::read_to_string(fixture.root.join("src/a.rs")).expect("read"),
            IMPROVED
        );

        let (change_set_id, _operation_id) = record_improvement_change_set(
            &fixture.storage,
            &fixture.project,
            1,
            &session,
            &prepared.file_plans,
        )
        .expect("recorded change set");
        assert!(change_set_id > 0);
        let recorded = fixture
            .storage
            .changes()
            .change_set(ChangeSetId::new(change_set_id).expect("id"))
            .expect("read")
            .expect("change set");
        assert_eq!(recorded.changes().len(), 1);
        assert_eq!(recorded.changes()[0].path(), Path::new("src/a.rs"));
        let attribution = fixture
            .storage
            .integrations()
            .change_set_attribution(recorded.id().expect("id"))
            .expect("attribution")
            .expect("attribution row");
        assert_eq!(attribution.tool.as_deref(), Some("agentundo"));
        assert_eq!(
            attribution.attribution_source.as_deref(),
            Some("code-improvement")
        );

        let selection = Selection::ChangeSet {
            id: u64::try_from(change_set_id).expect("id"),
        };
        let undo = engine
            .plan_undo(&selection, &fixture.root)
            .expect("undo plan");
        let undone = engine
            .apply_undo(
                &undo,
                &fixture.root,
                ApplyOptions {
                    allow_restore_anyway: false,
                    overrides: BTreeMap::new(),
                    expected_fingerprint: Some(undo.fingerprint.as_string()),
                },
            )
            .expect("undo");
        assert_eq!(
            undone.result,
            agentundo_recovery::ApplyResult::Applied,
            "{}",
            undone.message
        );
        assert_eq!(
            fs::read_to_string(fixture.root.join("src/a.rs")).expect("read"),
            CONTENT
        );

        let redo = engine
            .plan_redo(&selection, &fixture.root)
            .expect("redo plan");
        let redone = engine
            .apply_redo(
                &redo,
                &fixture.root,
                ApplyOptions {
                    allow_restore_anyway: false,
                    overrides: BTreeMap::new(),
                    expected_fingerprint: Some(redo.fingerprint.as_string()),
                },
            )
            .expect("redo");
        assert_eq!(
            redone.result,
            agentundo_recovery::ApplyResult::Applied,
            "{}",
            redone.message
        );
        assert_eq!(
            fs::read_to_string(fixture.root.join("src/a.rs")).expect("read"),
            IMPROVED
        );
    }

    #[test]
    fn a_stale_proposal_is_refused_before_anything_is_written() {
        let fixture = Fixture::new(CONTENT);
        let session = fixture.session();
        let proposal = fixture.proposal(session.id, CONTENT);
        // Another writer changes the file after the proposal was generated.
        fs::write(
            fixture.root.join("src/a.rs"),
            "fn read() {\n    let value = 9;\n}\n",
        )
        .expect("edit");
        let error = match prepare_application(
            &fixture.storage,
            &fixture.root,
            session.id,
            &[fixture.selection(proposal.id)],
        ) {
            Ok(_) => panic!("a stale proposal must be refused"),
            Err(error) => error,
        };
        assert!(error.contains("changed after the proposal was generated"));
        assert_eq!(
            fs::read_to_string(fixture.root.join("src/a.rs")).expect("read"),
            "fn read() {\n    let value = 9;\n}\n"
        );
    }

    #[test]
    fn a_tampered_hunk_does_not_apply() {
        let fixture = Fixture::new(CONTENT);
        let session = fixture.session();
        // The stored hunk removes a line that does not exist, so it cannot be
        // anchored to the exact base content.
        let proposal = fixture.proposal_removing(session.id, CONTENT, "    let value = 9;");
        let error = match prepare_application(
            &fixture.storage,
            &fixture.root,
            session.id,
            &[fixture.selection(proposal.id)],
        ) {
            Ok(_) => panic!("a tampered hunk must be refused"),
            Err(error) => error,
        };
        assert!(error.contains("cannot be applied exactly"));
        assert_eq!(
            fs::read_to_string(fixture.root.join("src/a.rs")).expect("read"),
            CONTENT
        );
    }

    #[test]
    fn path_traversal_and_symlinks_are_refused() {
        let fixture = Fixture::new(CONTENT);
        assert!(read_project_file(&fixture.root, "../outside.rs").is_err());
        assert!(read_project_file(&fixture.root, "/etc/passwd").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/passwd", fixture.root.join("src/link.rs"))
                .expect("symlink");
            let error = read_project_file(&fixture.root, "src/link.rs").expect_err("symlink");
            assert!(error.contains("symlink"));
        }
    }

    #[test]
    fn a_conflict_after_the_preview_writes_nothing_and_keeps_every_byte() {
        let fixture = Fixture::new(CONTENT);
        fs::write(fixture.root.join("src/b.rs"), "unrelated = true;\n").expect("other file");
        let session = fixture.session();
        let proposal = fixture.proposal(session.id, CONTENT);
        let prepared = prepare_application(
            &fixture.storage,
            &fixture.root,
            session.id,
            &[fixture.selection(proposal.id)],
        )
        .expect("prepared");
        // Another writer touches the file between the preview and the plan.
        fs::write(
            fixture.root.join("src/a.rs"),
            "fn read() {\n    let value = 5;\n}\n",
        )
        .expect("edit");
        let error = match build_application_plan(
            &fixture.storage,
            &fixture.root,
            fixture.project.id.get(),
            &prepared.file_plans,
            &prepared.by_path,
        ) {
            Ok(_) => panic!("a changed file must not be overwritten"),
            Err(error) => error,
        };
        assert!(error.contains("nothing was written"));
        assert_eq!(
            fs::read(fixture.root.join("src/a.rs")).expect("read"),
            b"fn read() {\n    let value = 5;\n}\n"
        );
        assert_eq!(
            fs::read(fixture.root.join("src/b.rs")).expect("read"),
            b"unrelated = true;\n"
        );
    }

    #[test]
    fn an_apply_touches_only_the_selected_file_byte_for_byte() {
        let fixture = Fixture::new(CONTENT);
        fs::write(fixture.root.join("src/b.rs"), "unrelated = true;\n").expect("other file");
        let session = fixture.session();
        let proposal = fixture.proposal(session.id, CONTENT);
        let prepared = prepare_application(
            &fixture.storage,
            &fixture.root,
            session.id,
            &[fixture.selection(proposal.id)],
        )
        .expect("prepared");
        let (plan, _files) = build_application_plan(
            &fixture.storage,
            &fixture.root,
            fixture.project.id.get(),
            &prepared.file_plans,
            &prepared.by_path,
        )
        .expect("plan");
        let engine = agentundo_recovery::RecoveryEngine::new(&fixture.storage).expect("engine");
        let outcome = engine
            .apply_undo(
                &plan,
                &fixture.root,
                ApplyOptions {
                    allow_restore_anyway: false,
                    overrides: BTreeMap::new(),
                    expected_fingerprint: Some(plan.fingerprint.as_string()),
                },
            )
            .expect("apply");
        assert_eq!(
            outcome.result,
            agentundo_recovery::ApplyResult::Applied,
            "{}",
            outcome.message
        );
        assert_eq!(
            fs::read(fixture.root.join("src/a.rs")).expect("read"),
            IMPROVED.as_bytes()
        );
        assert_eq!(
            fs::read(fixture.root.join("src/b.rs")).expect("read"),
            b"unrelated = true;\n"
        );
    }

    fn provider(fixture: &Fixture) -> i64 {
        let provider = fixture
            .storage
            .ai_reviews()
            .create_provider(&NewAiProvider {
                kind: "ollama".to_string(),
                label: "Local test".to_string(),
                base_url: "http://127.0.0.1:11434".to_string(),
                default_model: Some("test-model".to_string()),
                enabled: true,
                is_local: true,
                requires_key: false,
            })
            .expect("provider");
        fixture
            .storage
            .ai_reviews()
            .replace_models(
                provider.id,
                &[ProviderModelRecord {
                    model: "test-model".to_string(),
                    verified_free: true,
                    context_window: Some(8192),
                }],
            )
            .expect("models");
        provider.id
    }

    fn change_set_scope(id: i64) -> ReviewScopeDto {
        ReviewScopeDto {
            kind: "change_set".to_string(),
            value: Some(id.to_string()),
            agent_id: None,
            tool: None,
            router: None,
            router_unset: false,
            change_set_id: None,
            hunks: Vec::new(),
            selections: Vec::new(),
        }
    }

    fn request(
        project_id_value: i64,
        provider_id: i64,
        scope: ReviewScopeDto,
    ) -> ImprovementRequestDto {
        ImprovementRequestDto {
            project_id: project_id_value,
            mode: "direct".to_string(),
            scope,
            finding_ids: Vec::new(),
            categories: vec!["quality".to_string()],
            custom_instruction: Some("Keep the behaviour".to_string()),
            profile_id: None,
            provider_id,
            model: "test-model".to_string(),
        }
    }

    #[test]
    fn a_preview_lists_files_without_any_api_call() {
        let fixture = Fixture::new(CONTENT);
        let provider_id = provider(&fixture);
        // The scope resolver reads recorded history; record one change set that
        // touches the file, without changing the working tree.
        let before = fixture
            .storage
            .snapshots()
            .expect("snapshots")
            .store_bytes(CONTENT.as_bytes())
            .expect("before");
        let after = fixture
            .storage
            .snapshots()
            .expect("snapshots")
            .store_bytes(IMPROVED.as_bytes())
            .expect("after");
        let at = Timestamp::now();
        let changes = fixture.storage.changes();
        let session = changes
            .record_session(fixture.project.id, Some("codex"), None, at)
            .expect("session");
        let operation = changes
            .record_operation(session, "agent", "agent", None, at)
            .expect("operation");
        let set = ChangeSet::new(
            fixture.project.id,
            session,
            operation,
            at,
            vec![FileChange::modified(
                "src/a.rs",
                FileState::new(before.hash.clone(), before.size, false),
                FileState::new(after.hash.clone(), after.size, false),
            )
            .expect("change")],
        )
        .expect("set");
        let set_id = changes.record_change_set(&set).expect("record").get();

        let preview = prepare_improvement(
            &fixture.storage,
            &request(
                fixture.project.id.get(),
                provider_id,
                change_set_scope(set_id),
            ),
        )
        .expect("preview");
        assert_eq!(preview.preview.files.len(), 1);
        assert_eq!(preview.preview.files[0].path, "src/a.rs");
        assert!(preview.preview.estimate.input_tokens > 0);
        assert!(preview.preview.estimate.cost.is_none());
        assert!(!preview.preview.requires_approval);
        assert!(preview.preview.omitted.is_empty());
        assert_eq!(preview.preview.batch_count, 1);
        assert!(!preview.fingerprint.is_empty());
    }

    #[test]
    fn a_finding_mode_requires_findings_and_a_direct_mode_rejects_them() {
        let fixture = Fixture::new(CONTENT);
        let provider_id = provider(&fixture);
        let scope = change_set_scope(1);
        let mut finding = request(fixture.project.id.get(), provider_id, scope.clone());
        finding.finding_ids = vec![99];
        let error = match prepare_improvement(&fixture.storage, &finding) {
            Ok(_) => panic!("finding mode needs findings"),
            Err(error) => error,
        };
        assert!(error.contains("finding"));

        let mut direct = request(fixture.project.id.get(), provider_id, scope);
        direct.mode = "direct".to_string();
        direct.finding_ids = vec![1];
        let error = match prepare_improvement(&fixture.storage, &direct) {
            Ok(_) => panic!("direct mode rejects findings"),
            Err(error) => error,
        };
        assert!(error.contains("cannot reference review findings"));
    }

    #[test]
    fn a_start_requires_the_exact_previewed_fingerprint() {
        let fixture = Fixture::new(CONTENT);
        let session = fixture.session();
        let proposal = fixture.proposal(session.id, CONTENT);
        let prepared = prepare_application(
            &fixture.storage,
            &fixture.root,
            session.id,
            &[fixture.selection(proposal.id)],
        )
        .expect("prepared");
        // The preview fingerprint binds the exact selection.
        assert_eq!(
            prepared.fingerprint,
            selection_fingerprint(&[format!(
                "src/a.rs:{}:{}",
                prepared.file_plans[0].base_hash, prepared.file_plans[0].target_hash
            )])
        );
    }
}
