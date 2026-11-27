// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: review.rs
// Author: Ahmet Kiremitci
// Description: AI review IPC commands, scope resolution and background execution

//! Desktop orchestration of an AI review.
//!
//! The module owns no business rule of its own: it resolves a review scope
//! against the recorded change history, builds the bounded context with
//! `agentundo-ai`, persists the run and its findings, and reports progress to
//! the window and to live monitoring.
//!
//! Every model call is explicit: the user selects one provider and one model,
//! sees a preview of the files and the estimated tokens, and confirms external
//! transfer. There is no automatic fallback to another model and no paid call
//! without that confirmation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use agentundo_ai::provider::{
    ollama::OllamaProvider, AiProvider, OpenAiCompatibleProvider, OpenAiKind,
};
use agentundo_ai::review::{
    build_file, detected_kinds, plan_batches, selection_fingerprint, CancellationToken,
    ContextLimits, OmittedContext, ReviewAttribution, ReviewChangeKind, ReviewEngineConfig,
    ReviewFileInput, ReviewRunStatus, CATEGORIES, MAX_DECODED_FILE_BYTES,
};
use agentundo_ai::security::keychain::KeychainManager;
use agentundo_core::{ChangeSetId, ContentHash, OperationId, ProjectId, SessionId, Timestamp};
use agentundo_storage::hierarchy::ScopeQuery;
use agentundo_storage::{
    AiProviderRecord, FindingRecord, NewAiProvider, NewFinding, NewReview, ProviderModelRecord,
    ReviewFileRecord, Storage,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;

/// Maximum change sets one review may resolve to.
const MAX_REVIEW_CHANGE_SETS: usize = 200;

/// Event emitted to the review screen.
pub const EVENT_REVIEW: &str = "agentundo://review-event";

/// Stable tool key used for review entries in live monitoring.
const LIVE_TOOL: &str = "ai-review";

/// Keychain service name used for provider API keys.
pub(crate) const KEYCHAIN_SERVICE: &str = "AgentUndo.ai-provider";

/// One entry of the review scope selector.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewScopeDto {
    /// Scope kind in snake_case.
    pub kind: String,
    /// Text or numeric value, depending on the kind.
    #[serde(default)]
    pub value: Option<String>,
    /// Optional agent narrowing of a model scope.
    #[serde(default)]
    pub agent_id: Option<i64>,
    /// Optional tool narrowing of a model scope.
    #[serde(default)]
    pub tool: Option<String>,
    /// Optional router narrowing of a model scope.
    #[serde(default)]
    pub router: Option<String>,
    /// Whether a model scope selects records without a router.
    #[serde(default)]
    pub router_unset: bool,
    /// Change set a hunk or file-change selection narrows to.
    #[serde(default)]
    pub change_set_id: Option<i64>,
    /// Hunk indices of a `hunks` selection.
    #[serde(default)]
    pub hunks: Vec<usize>,
    /// Entries of a `multiple` selection.
    #[serde(default)]
    pub selections: Vec<ReviewScopeDto>,
}

/// Request shared by preview and start.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPreviewRequestDto {
    /// Registered project.
    pub project_id: i64,
    /// Selected review scope.
    pub scope: ReviewScopeDto,
    /// Selected categories.
    pub categories: Vec<String>,
    /// Standards profile, or the project assignment when omitted.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Configured provider row.
    pub provider_id: i64,
    /// Requested model.
    pub model: String,
}

/// Request of `ai_review_start`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewStartRequestDto {
    /// Registered project.
    pub project_id: i64,
    /// Selected review scope.
    pub scope: ReviewScopeDto,
    /// Selected categories.
    pub categories: Vec<String>,
    /// Standards profile, or the project assignment when omitted.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Configured provider row.
    pub provider_id: i64,
    /// Requested model.
    pub model: String,
    /// User accepted a model whose free status is not verified.
    #[serde(default)]
    pub allow_unverified_model: bool,
    /// User accepted sending the selected code to an external endpoint.
    #[serde(default)]
    pub confirm_external: bool,
}

/// One reviewed file in the preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPreviewFileDto {
    /// Recorded change set.
    pub change_set_id: i64,
    /// Project-relative path.
    pub path: String,
    /// `created`, `modified` or `deleted`.
    pub change_kind: String,
    /// Detected language.
    pub language: String,
    /// Number of hunks in the file.
    pub hunk_count: usize,
    /// Added lines.
    pub insertions: usize,
    /// Removed lines.
    pub deletions: usize,
}

/// Detected sensitive value summary; the value itself is never returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSecretWarningDto {
    /// Detector kind.
    pub kind: String,
    /// Number of occurrences.
    pub count: usize,
    /// Paths that contained at least one occurrence.
    pub paths: Vec<String>,
}

/// One context omission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewOmittedDto {
    /// Affected path.
    pub path: String,
    /// Why it is not sent.
    pub reason: String,
}

/// Token and cost estimate.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewEstimateDto {
    /// Conservative estimated input tokens.
    pub input_tokens: usize,
    /// Estimated cost, only when a reliable price is known.
    pub cost: Option<f64>,
    /// Currency of the cost.
    pub currency: Option<String>,
    /// Whether a price was available at all.
    pub price_known: bool,
}

/// Preview of a review, produced before any API call.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPreviewDto {
    /// Project.
    pub project_id: i64,
    /// Selected change sets.
    pub change_set_ids: Vec<i64>,
    /// Number of change sets.
    pub change_set_count: usize,
    /// Number of files.
    pub file_count: usize,
    /// Reviewed files.
    pub files: Vec<ReviewPreviewFileDto>,
    /// Requested categories.
    pub categories: Vec<String>,
    /// Effective standards profile, when one is applied.
    pub profile_id: Option<String>,
    /// Name of the standards profile.
    pub profile_name: Option<String>,
    /// Provider row.
    pub provider_id: i64,
    /// Provider label.
    pub provider_label: String,
    /// Provider kind.
    pub provider_kind: String,
    /// Whether the endpoint is local.
    pub provider_is_local: bool,
    /// Requested model.
    pub model: String,
    /// Whether the model is declared free by the user.
    pub model_verified_free: bool,
    /// Whether an explicit confirmation is required before starting.
    pub requires_approval: bool,
    /// Token and cost estimate.
    pub estimate: ReviewEstimateDto,
    /// Detected sensitive values.
    pub secrets: Vec<ReviewSecretWarningDto>,
    /// Context that will not be sent.
    pub omitted: Vec<ReviewOmittedDto>,
}

/// Result of `ai_review_start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewStartedDto {
    /// New review row.
    pub review_id: i64,
    /// Number of batches planned.
    pub batch_count: usize,
}

/// Progress event of a review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewEventDto {
    /// Review row.
    pub review_id: i64,
    /// `running`, `retrying`, `completed`, `failed` or `cancelled`.
    pub status: String,
    /// `batch`, `retry` or `finished`.
    pub stage: String,
    /// Current batch, zero-based.
    pub batch_index: usize,
    /// Total batches.
    pub batch_total: usize,
    /// Findings accepted so far.
    pub findings: usize,
    /// Optional human readable note.
    pub message: Option<String>,
}

/// Summary row of the review history.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSummaryDto {
    /// Review row.
    pub id: i64,
    /// Project.
    pub project_id: i64,
    /// Scope as stored.
    pub scope: serde_json::Value,
    /// Categories.
    pub categories: Vec<String>,
    /// Standards profile identifier.
    pub profile_id: Option<String>,
    /// Provider label snapshot.
    pub provider_label: String,
    /// Requested model.
    pub model: String,
    /// Reported model, when it differs.
    pub actual_model: Option<String>,
    /// Lifecycle status.
    pub status: String,
    /// Start time in Unix milliseconds.
    pub started_at: i64,
    /// End time in Unix milliseconds.
    pub ended_at: Option<i64>,
    /// Input tokens.
    pub tokens_input: i64,
    /// Output tokens.
    pub tokens_output: i64,
    /// Estimated cost, when known.
    pub estimated_cost: Option<f64>,
    /// Failure reason.
    pub error: Option<String>,
    /// Whether some batches failed.
    pub partial: bool,
    /// Whether a later change touched a reviewed path.
    pub stale: bool,
    /// Finding counts by severity.
    pub severity_counts: BTreeMap<String, u64>,
}

/// One finding as sent to the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFindingDto {
    /// Finding row.
    pub id: i64,
    /// Review row.
    pub review_id: i64,
    /// Severity.
    pub severity: String,
    /// Category.
    pub category: String,
    /// Title.
    pub title: String,
    /// Description.
    pub description: String,
    /// Path, when referenced.
    pub path: Option<String>,
    /// First line.
    pub line_start: Option<i64>,
    /// Last line.
    pub line_end: Option<i64>,
    /// Change set, when referenced.
    pub change_set_id: Option<i64>,
    /// Hunk index, when referenced.
    pub hunk_index: Option<i64>,
    /// Evidence quote.
    pub evidence: Option<String>,
    /// Explanation.
    pub explanation: Option<String>,
    /// Suggested fix; never applied by this phase.
    pub suggested_fix: Option<String>,
    /// Model confidence.
    pub confidence: Option<f64>,
    /// `verified`, `unverified_file` or `unverified_range`.
    pub reference_status: String,
    /// User visible status.
    pub status: String,
    /// Reviewing model.
    pub review_model: String,
    /// Creation time.
    pub created_at: i64,
}

/// One file diff of a stored review, used by the diff panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFileDiffDto {
    /// Review row.
    pub review_id: i64,
    /// Change set the file belongs to.
    pub change_set_id: i64,
    /// Project-relative path.
    pub path: String,
    /// Detected language.
    pub language: String,
    /// `created`, `modified` or `deleted`.
    pub change_kind: String,
    /// Every hunk of the recorded change.
    pub hunks: Vec<agentundo_ai::review::ReviewHunk>,
}

/// One file covered by a stored review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCoveredFileDto {
    /// Change set.
    pub change_set_id: i64,
    /// Path.
    pub path: String,
    /// Hash before.
    pub before_hash: Option<String>,
    /// Hash after.
    pub after_hash: Option<String>,
}

/// Detail of one review.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDetailDto {
    /// Review summary.
    pub review: ReviewSummaryDto,
    /// Covered files.
    pub files: Vec<ReviewCoveredFileDto>,
    /// Findings.
    pub findings: Vec<ReviewFindingDto>,
}

/// One audit entry of a finding status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingStatusEventDto {
    /// Previous status.
    pub from_status: String,
    /// New status.
    pub to_status: String,
    /// Optional note.
    pub note: Option<String>,
    /// Time in Unix milliseconds.
    pub at: i64,
}

/// Configured provider with its models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderDto {
    /// Provider row.
    pub id: i64,
    /// Kind.
    pub kind: String,
    /// Label.
    pub label: String,
    /// Base URL.
    pub base_url: String,
    /// Default model.
    pub default_model: Option<String>,
    /// Enabled.
    pub enabled: bool,
    /// Local endpoint.
    pub is_local: bool,
    /// Key required.
    pub requires_key: bool,
    /// Whether a key is present in the keychain.
    pub has_api_key: bool,
    /// Declared models.
    pub models: Vec<ProviderModelDto>,
}

/// One declared model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModelDto {
    /// Model identifier.
    pub model: String,
    /// User declared it free.
    pub verified_free: bool,
    /// Context window, when known.
    pub context_window: Option<i64>,
}

/// Request of `ai_provider_save`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderSaveRequestDto {
    /// Existing row, or `None` to create.
    pub id: Option<i64>,
    /// Provider kind.
    pub kind: String,
    /// Label.
    pub label: String,
    /// Base URL.
    pub base_url: String,
    /// Default model.
    #[serde(default)]
    pub default_model: Option<String>,
    /// Enabled.
    pub enabled: bool,
    /// Local endpoint.
    pub is_local: bool,
    /// Key required.
    pub requires_key: bool,
    /// New API key; write-only.
    #[serde(default)]
    pub api_key: Option<String>,
    /// Remove the stored key.
    #[serde(default)]
    pub clear_api_key: bool,
}

/// Request of `ai_provider_models_save`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderModelsSaveRequestDto {
    /// Provider row.
    pub provider_id: i64,
    /// Full model list.
    pub models: Vec<ProviderModelDto>,
}

/// Request of `ai_review_history`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewHistoryRequestDto {
    /// Project.
    pub project_id: i64,
    /// Maximum rows.
    #[serde(default = "default_history_limit")]
    pub limit: usize,
}

fn default_history_limit() -> usize {
    50
}

/// Request of `ai_finding_status`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingStatusRequestDto {
    /// Finding row.
    pub finding_id: i64,
    /// New status.
    pub status: String,
    /// Optional note.
    #[serde(default)]
    pub note: Option<String>,
}

/// Running reviews of this process, keyed by review row.
#[derive(Default)]
pub struct ReviewService {
    running: Mutex<BTreeMap<i64, CancellationToken>>,
}

impl ReviewService {
    /// Creates an empty service.
    pub fn new() -> Self {
        Self::default()
    }

    fn register(&self, review_id: i64) -> CancellationToken {
        let token = CancellationToken::new();
        self.lock().insert(review_id, token.clone());
        token
    }

    fn finish(&self, review_id: i64) {
        self.lock().remove(&review_id);
    }

    fn cancel(&self, review_id: i64) -> bool {
        match self.lock().remove(&review_id) {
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

/// Marks reviews that were still running when the previous process stopped.
///
/// Called once during startup before any review can be started, so a crash or a
/// forced quit never leaves a phantom review in progress forever.
pub fn initialise(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(storage) = state.storage() else {
        return;
    };
    let _ = storage
        .ai_reviews()
        .mark_interrupted(Timestamp::now().as_millis());
}

/// A resolved selection and its per-change-set filters.
#[derive(Debug, Default)]
pub(crate) struct ResolvedScope {
    /// Change sets mapped to their filter.
    pub(crate) selected: BTreeMap<i64, SelectionFilter>,
}

#[derive(Debug, Default)]
pub(crate) struct SelectionFilter {
    /// `None` means every file of the change set.
    pub(crate) paths: Option<BTreeSet<String>>,
    /// Restrict specific paths to specific hunk indices.
    pub(crate) hunks: BTreeMap<String, BTreeSet<usize>>,
}

impl SelectionFilter {
    pub(crate) fn allow_all() -> Self {
        Self::default()
    }

    fn only_path(path: &str, hunks: Option<BTreeSet<usize>>) -> Self {
        let mut paths = BTreeSet::new();
        paths.insert(path.to_string());
        let mut filter = Self {
            paths: Some(paths),
            hunks: BTreeMap::new(),
        };
        if let Some(hunks) = hunks {
            filter.hunks.insert(path.to_string(), hunks);
        }
        filter
    }

    fn merge(&mut self, other: SelectionFilter) {
        match (&mut self.paths, other.paths) {
            (Some(current), Some(other)) => current.extend(other),
            (current @ Some(_), None) => *current = None,
            (None, _) => {}
        }
        for (path, hunks) in other.hunks {
            self.hunks.entry(path).or_default().extend(hunks);
        }
    }

    pub(crate) fn includes(&self, path: &str) -> bool {
        self.paths
            .as_ref()
            .map(|paths| paths.contains(path))
            .unwrap_or(true)
    }

    pub(crate) fn hunk_filter(&self, path: &str) -> Option<&BTreeSet<usize>> {
        self.hunks.get(path)
    }
}

fn required_text(scope: &ReviewScopeDto, field: &str) -> Result<String, String> {
    let value = scope
        .value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("review scope {field} requires a value"))?;
    Ok(value.to_string())
}

fn required_id(scope: &ReviewScopeDto, field: &str) -> Result<i64, String> {
    let text = required_text(scope, field)?;
    let parsed = text
        .parse::<i64>()
        .map_err(|_| format!("review scope {field} must be a positive identifier"))?;
    if parsed <= 0 {
        return Err(format!(
            "review scope {field} must be a positive identifier"
        ));
    }
    Ok(parsed)
}

fn project_id(value: i64) -> Result<ProjectId, String> {
    ProjectId::new(value).map_err(|_| format!("project id must be a positive number, got {value}"))
}

fn change_set_ids_from(change_sets: Vec<agentundo_core::ChangeSet>) -> Vec<i64> {
    change_sets
        .into_iter()
        .filter_map(|set| set.id().map(|id| id.get()))
        .collect()
}

fn scope_change_sets(
    storage: &Storage,
    project: ProjectId,
    scope: &ScopeQuery,
) -> Result<Vec<i64>, String> {
    let sets = storage
        .changes()
        .change_sets_for_scope(project, scope, MAX_REVIEW_CHANGE_SETS)
        .map_err(|error| format!("cannot resolve the review scope: {error}"))?;
    Ok(change_set_ids_from(sets))
}

pub(crate) fn resolve_scope(
    storage: &Storage,
    project: ProjectId,
    scope: &ReviewScopeDto,
) -> Result<ResolvedScope, String> {
    let mut resolved = ResolvedScope::default();
    match scope.kind.as_str() {
        "project" => {
            for id in scope_change_sets(storage, project, &ScopeQuery::default())? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "tool" => {
            let tool = required_text(scope, "tool")?;
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    tool: Some(tool),
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "tool_instance" => {
            let instance = required_id(scope, "tool instance")?;
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    instance: Some(instance),
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "agent" => {
            let name = required_text(scope, "agent")?;
            let sets = storage
                .changes()
                .change_sets_for_agent(project, &name, MAX_REVIEW_CHANGE_SETS)
                .map_err(|error| format!("cannot resolve the agent scope: {error}"))?;
            for id in change_set_ids_from(sets) {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "agent_id" | "agent_subtree" => {
            let id = required_id(scope, "agent")?;
            let subtree = scope.kind == "agent_subtree";
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    agent: Some(id),
                    agent_subtree: subtree,
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "provider" => {
            let name = required_text(scope, "provider")?;
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    provider: Some(name),
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "router" => {
            let name = required_text(scope, "router")?;
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    router: Some(name),
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "router_unknown" => {
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    router_unset: true,
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "model" => {
            let model = required_text(scope, "model")?;
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    model: Some(model),
                    agent: scope.agent_id,
                    tool: scope.tool.clone(),
                    router: scope.router.clone(),
                    router_unset: scope.router_unset,
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "execution_segment" => {
            let id = required_id(scope, "execution segment")?;
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    segment: Some(id),
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "session" => {
            let id = required_id(scope, "session")?;
            for id in scope_change_sets(
                storage,
                project,
                &ScopeQuery {
                    session: Some(id),
                    ..ScopeQuery::default()
                },
            )? {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "session_tree" => {
            let id = required_id(scope, "session tree")?;
            let root = SessionId::new(id)
                .map_err(|_| format!("session {id} is not a valid identifier"))?;
            let sets = storage
                .changes()
                .change_sets_for_session_tree(project, root, MAX_REVIEW_CHANGE_SETS)
                .map_err(|error| format!("cannot resolve the session tree: {error}"))?;
            for id in change_set_ids_from(sets) {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "task" => {
            let task = required_text(scope, "task")?;
            let sets = storage
                .changes()
                .change_sets_for_task(project, &task, MAX_REVIEW_CHANGE_SETS)
                .map_err(|error| format!("cannot resolve the task scope: {error}"))?;
            for id in change_set_ids_from(sets) {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "operation" => {
            let id = required_id(scope, "operation")?;
            let operation = OperationId::new(id)
                .map_err(|_| format!("operation {id} is not a valid identifier"))?;
            let sets = storage
                .changes()
                .change_sets_for_operation(project, operation, MAX_REVIEW_CHANGE_SETS)
                .map_err(|error| format!("cannot resolve the operation scope: {error}"))?;
            for id in change_set_ids_from(sets) {
                resolved.selected.insert(id, SelectionFilter::allow_all());
            }
        }
        "change_set" => {
            let id = required_id(scope, "change set")?;
            let exists = storage
                .changes()
                .change_set(
                    ChangeSetId::new(id)
                        .map_err(|_| format!("change set {id} is not a valid identifier"))?,
                )
                .map_err(|error| format!("cannot read change set {id}: {error}"))?
                .filter(|set| set.project() == project)
                .is_some();
            if !exists {
                return Err(format!("change set {id} is not recorded in this project"));
            }
            resolved.selected.insert(id, SelectionFilter::allow_all());
        }
        "file" => {
            let path = required_text(scope, "file")?;
            let sets = storage
                .changes()
                .change_sets_for_file(project, &PathBuf::from(&path), MAX_REVIEW_CHANGE_SETS)
                .map_err(|error| format!("cannot resolve the file scope: {error}"))?;
            for id in change_set_ids_from(sets) {
                resolved
                    .selected
                    .entry(id)
                    .or_insert_with(SelectionFilter::allow_all);
            }
            if resolved.selected.is_empty() {
                return Err(format!("no recorded change touches {path}"));
            }
        }
        "hunks" => {
            let id = scope
                .change_set_id
                .ok_or_else(|| "a hunks selection requires a changeSetId".to_string())?;
            let path = required_text(scope, "hunk selection")?;
            if scope.hunks.is_empty() {
                return Err("a hunks selection requires at least one hunk".to_string());
            }
            let hunks: BTreeSet<usize> = scope.hunks.iter().copied().collect();
            resolved
                .selected
                .insert(id, SelectionFilter::only_path(&path, Some(hunks)));
        }
        "file_change" => {
            let id = scope
                .change_set_id
                .ok_or_else(|| "a file change selection requires a changeSetId".to_string())?;
            let path = required_text(scope, "file change")?;
            resolved
                .selected
                .insert(id, SelectionFilter::only_path(&path, None));
        }
        "multiple" => {
            if scope.selections.is_empty() {
                return Err("a multiple review scope requires at least one selection".to_string());
            }
            for entry in &scope.selections {
                let nested = resolve_scope(storage, project, entry)?;
                for (id, filter) in nested.selected {
                    resolved.selected.entry(id).or_default().merge(filter);
                }
            }
        }
        other => {
            return Err(format!(
                "unknown review scope {other:?}; expected project, tool, tool_instance, agent, \
                 agent_subtree, provider, router, model, execution_segment, session, session_tree, \
                 task, operation, change_set, file, file_change, hunks or multiple"
            ))
        }
    }
    if resolved.selected.is_empty() {
        return Err("the selected scope contains no recorded change to review".to_string());
    }
    Ok(resolved)
}

fn normalize_categories(categories: &[String]) -> Result<Vec<String>, String> {
    if categories.is_empty() {
        return Err("select at least one review category".to_string());
    }
    let mut normalized = Vec::new();
    for category in categories {
        let value = category
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '-'], "_");
        if !CATEGORIES.contains(&value.as_str()) {
            return Err(format!("unknown review category {category:?}"));
        }
        if !normalized.contains(&value) {
            normalized.push(value);
        }
    }
    Ok(normalized)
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

pub(crate) fn review_attribution(storage: &Storage, change_set_id: i64) -> ReviewAttribution {
    let set_id = ChangeSetId::new(change_set_id).ok();
    let attribution = set_id.and_then(|id| {
        storage
            .integrations()
            .change_set_attribution(id)
            .ok()
            .flatten()
    });
    match attribution {
        Some(value) => ReviewAttribution {
            tool: value.tool,
            agent: value.agent,
            instance: value.instance,
            provider: value.provider,
            router: value.router,
            model: value.model,
            session: None,
            task_ref: None,
        },
        None => ReviewAttribution::default(),
    }
}

/// Prepared review, reused by preview and start so the two can never disagree.
struct PreparedReview {
    preview: ReviewPreviewDto,
    files: Vec<ReviewFileInput>,
    omitted: Vec<OmittedContext>,
    review_files: Vec<ReviewFileRecord>,
    fingerprint: String,
    provider: AiProviderRecord,
    model_verified_free: bool,
    profile_id: Option<String>,
    profile_name: Option<String>,
    standards_excerpt: Option<String>,
}

fn prepare_review(
    storage: &Storage,
    request: &ReviewPreviewRequestDto,
) -> Result<PreparedReview, String> {
    let project = project_id(request.project_id)?;
    crate::recovery::load_project(storage, request.project_id)?;
    let categories = normalize_categories(&request.categories)?;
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
        return Err("select a review model".to_string());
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
    let excerpt = profile.as_ref().map(standards_excerpt);

    let snapshots = storage
        .snapshots()
        .map_err(|error| format!("cannot open the snapshot store: {error}"))?;
    let mut files = Vec::new();
    let mut omitted = Vec::new();
    let mut review_files = Vec::new();
    let mut preview_files = Vec::new();
    let mut secret_counts: BTreeMap<String, (usize, BTreeSet<String>)> = BTreeMap::new();
    let mut fingerprint_parts = vec![
        request.scope.kind.clone(),
        categories.join(","),
        profile_id.clone().unwrap_or_default(),
    ];
    let mut seen: BTreeSet<(i64, String)> = BTreeSet::new();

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
        let attribution = review_attribution(storage, *change_set_id);
        let created_at = set.created_at().as_millis();
        for change in set.changes() {
            let path = change.path().to_string_lossy().replace('\\', "/");
            if !filter.includes(&path) {
                continue;
            }
            if !seen.insert((*change_set_id, path.clone())) {
                continue;
            }
            let before_hash = change.before().map(|state| state.hash.clone());
            let after_hash = change.after().map(|state| state.hash.clone());
            let before = match &before_hash {
                Some(hash) => snapshots
                    .read_bytes_limited(hash, MAX_DECODED_FILE_BYTES + 1)
                    .map_err(|error| error.to_string()),
                None => Ok(None),
            };
            let after = match &after_hash {
                Some(hash) => snapshots
                    .read_bytes_limited(hash, MAX_DECODED_FILE_BYTES + 1)
                    .map_err(|error| error.to_string()),
                None => Ok(None),
            };
            let (before_bytes, after_bytes) = match (before, after) {
                (Ok(before), Ok(after)) => (before, after),
                (Err(reason), _) | (_, Err(reason)) => {
                    omitted.push(OmittedContext {
                        path: path.clone(),
                        reason,
                    });
                    continue;
                }
            };
            let kind = ReviewChangeKind::from_stored(change.kind().as_str());
            let mut file = match build_file(
                *change_set_id,
                &path,
                kind,
                attribution.clone(),
                created_at,
                before_bytes.as_deref(),
                after_bytes.as_deref(),
                3,
            ) {
                Ok(file) => file,
                Err(reason) => {
                    omitted.push(OmittedContext {
                        path: path.clone(),
                        reason,
                    });
                    continue;
                }
            };
            if let Some(selected_hunks) = filter.hunk_filter(&path) {
                file.hunks
                    .retain(|hunk| selected_hunks.contains(&hunk.index));
                if file.hunks.is_empty() {
                    omitted.push(OmittedContext {
                        path: path.clone(),
                        reason: "the selected hunks no longer exist in this change".to_string(),
                    });
                    continue;
                }
            }
            let insertions = file.hunks.iter().map(|hunk| hunk.added.len()).sum();
            let deletions = file.hunks.iter().map(|hunk| hunk.removed.len()).sum();
            let hunk_count = file.hunks.len();
            let rendered = agentundo_ai::review::context::render_file(&file);
            for kind in detected_kinds(&rendered) {
                let entry = secret_counts
                    .entry(kind.as_str().to_string())
                    .or_insert_with(|| (0, BTreeSet::new()));
                entry.0 += 1;
                entry.1.insert(path.clone());
            }
            fingerprint_parts.push(format!(
                "{change_set_id}:{path}:{}:{}",
                before_hash.as_ref().map(ContentHash::as_str).unwrap_or(""),
                after_hash.as_ref().map(ContentHash::as_str).unwrap_or("")
            ));
            review_files.push(ReviewFileRecord {
                change_set_id: *change_set_id,
                path: path.clone(),
                before_hash: before_hash.map(|hash| hash.as_str().to_string()),
                after_hash: after_hash.map(|hash| hash.as_str().to_string()),
            });
            preview_files.push(ReviewPreviewFileDto {
                change_set_id: *change_set_id,
                path: path.clone(),
                change_kind: kind.as_str().to_string(),
                language: file.language.clone(),
                hunk_count,
                insertions,
                deletions,
            });
            files.push(file);
        }
    }

    if files.is_empty() {
        return Err("the selected scope has no reviewable text change".to_string());
    }
    fingerprint_parts.sort();
    let fingerprint = selection_fingerprint(&fingerprint_parts);
    let limits = ContextLimits::default();
    let context = plan_batches(files.clone(), &limits);
    omitted.extend(context.omitted.iter().cloned());
    let estimated_tokens = context.estimated_tokens;
    let change_set_ids: Vec<i64> = scope.selected.keys().copied().collect();
    let requires_approval = !provider.is_local && !model_verified_free;

    let preview = ReviewPreviewDto {
        project_id: request.project_id,
        change_set_count: change_set_ids.len(),
        change_set_ids: change_set_ids.clone(),
        file_count: preview_files.len(),
        files: preview_files,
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
        estimate: ReviewEstimateDto {
            input_tokens: estimated_tokens,
            cost: None,
            currency: None,
            price_known: false,
        },
        secrets: secret_counts
            .into_iter()
            .map(|(kind, (count, paths))| ReviewSecretWarningDto {
                kind,
                count,
                paths: paths.into_iter().collect(),
            })
            .collect(),
        omitted: omitted
            .iter()
            .map(|entry| ReviewOmittedDto {
                path: entry.path.clone(),
                reason: entry.reason.clone(),
            })
            .collect(),
    };

    Ok(PreparedReview {
        preview,
        files,
        omitted,
        review_files,
        fingerprint,
        provider,
        model_verified_free,
        profile_id,
        profile_name,
        standards_excerpt: excerpt,
    })
}

/// Applies the consent rules of a review start.
///
/// An external endpoint always needs an explicit confirmation, and a model the
/// user has not marked free additionally needs an explicit charge acceptance.
/// A local endpoint still needs the preview confirmation, so no call happens
/// without the user having seen the scope.
fn check_start_confirmation(
    preview: &ReviewPreviewDto,
    model_verified_free: bool,
    allow_unverified_model: bool,
    confirm_external: bool,
) -> Result<(), String> {
    if !confirm_external {
        return Err("confirm the preview before starting the review".to_string());
    }
    if preview.requires_approval && !allow_unverified_model && !model_verified_free {
        return Err(
            "the selected model is not marked free; confirm that you accept a possible charge"
                .to_string(),
        );
    }
    Ok(())
}

pub(crate) fn model_provider(
    provider: &AiProviderRecord,
    api_key: Option<String>,
    timeout: Duration,
) -> Result<std::sync::Arc<dyn AiProvider>, String> {
    let provider_id = format!("ai-provider:{}", provider.id);
    let adapter: std::sync::Arc<dyn AiProvider> = match provider.kind.as_str() {
        "ollama" => {
            let ollama = OllamaProvider::new(&provider.base_url)
                .map_err(|error| format!("cannot create the Ollama provider: {error}"))?;
            std::sync::Arc::new(ollama)
        }
        "openai-compatible" | "openrouter" => {
            let kind = OpenAiKind::from_stored(&provider.kind)
                .ok_or_else(|| format!("unsupported provider kind {}", provider.kind))?;
            let adapter = OpenAiCompatibleProvider::new(
                kind,
                &provider.base_url,
                &provider_id,
                &provider.label,
                provider.default_model.as_deref().unwrap_or(""),
                api_key,
                128_000,
                timeout,
            )
            .map_err(|error| format!("cannot create the provider client: {error}"))?;
            std::sync::Arc::new(adapter)
        }
        other => return Err(format!("unsupported provider kind {other}")),
    };
    Ok(adapter)
}

/// Builds the preview payload for the command.
fn preview_for(
    storage: &Storage,
    request: &ReviewPreviewRequestDto,
) -> Result<ReviewPreviewDto, String> {
    Ok(prepare_review(storage, request)?.preview)
}

pub(crate) fn finding_dto(finding: FindingRecord) -> ReviewFindingDto {
    ReviewFindingDto {
        id: finding.id,
        review_id: finding.review_id,
        severity: finding.severity,
        category: finding.category,
        title: finding.title,
        description: finding.description,
        path: finding.path,
        line_start: finding.line_start,
        line_end: finding.line_end,
        change_set_id: finding.change_set_id,
        hunk_index: finding.hunk_index,
        evidence: finding.evidence,
        explanation: finding.explanation,
        suggested_fix: finding.suggested_fix,
        confidence: finding.confidence,
        reference_status: finding.reference_status,
        status: finding.status,
        review_model: finding.review_model,
        created_at: finding.created_at,
    }
}

fn summary_dto(
    storage: &Storage,
    review: agentundo_storage::AiReviewRecord,
) -> Result<ReviewSummaryDto, String> {
    let repository = storage.ai_reviews();
    let stale = repository
        .is_stale(review.id)
        .map_err(|error| format!("cannot check review freshness: {error}"))?;
    let severity_counts = repository
        .severity_counts(review.id)
        .map_err(|error| format!("cannot count findings: {error}"))?;
    Ok(ReviewSummaryDto {
        id: review.id,
        project_id: review.project_id,
        scope: serde_json::from_str(&review.scope_json).unwrap_or(serde_json::Value::Null),
        categories: serde_json::from_str(&review.categories_json).unwrap_or_default(),
        profile_id: review.profile_id,
        provider_label: review.provider_label,
        model: review.model,
        actual_model: review.actual_model,
        status: review.status,
        started_at: review.started_at,
        ended_at: review.ended_at,
        tokens_input: review.tokens_input,
        tokens_output: review.tokens_output,
        estimated_cost: review.estimated_cost,
        error: review.error,
        partial: review.partial,
        stale,
        severity_counts,
    })
}

fn emit_review_event(app: &AppHandle, project_id: i64, event: ReviewEventDto) {
    let _ = app.emit(EVENT_REVIEW, event.clone());
    let live = crate::integration_runtime::IntegrationLiveEvent {
        kind: match event.status.as_str() {
            "running" => "review.started",
            "completed" => "review.completed",
            "cancelled" => "review.cancelled",
            "failed" => "review.failed",
            _ => "review.progress",
        }
        .to_string(),
        tool: LIVE_TOOL.to_string(),
        project_id,
        session: None,
        agent: None,
        router: None,
        provider: None,
        model: None,
        at: Timestamp::now().as_millis(),
        message: event
            .message
            .clone()
            .or_else(|| Some(format!("review {} {}", event.review_id, event.status))),
    };
    let stored = app
        .state::<crate::live::LiveService>()
        .record_transient(&live);
    let _ = app.emit(crate::live::EVENT_LIVE, stored);
}

/// Command: preview a review without calling a model.
#[tauri::command]
pub fn ai_review_preview(
    state: tauri::State<'_, AppState>,
    request: ReviewPreviewRequestDto,
) -> Result<ReviewPreviewDto, String> {
    let storage = state.storage()?;
    preview_for(storage, &request)
}

/// Command: start a review.
#[tauri::command]
pub async fn ai_review_start(
    app: AppHandle,
    request: ReviewStartRequestDto,
) -> Result<ReviewStartedDto, String> {
    let storage = {
        let state = app.state::<AppState>();
        state.storage()?.clone()
    };
    let preview_request = ReviewPreviewRequestDto {
        project_id: request.project_id,
        scope: request.scope.clone(),
        categories: request.categories.clone(),
        profile_id: request.profile_id.clone(),
        provider_id: request.provider_id,
        model: request.model.clone(),
    };
    let prepared = prepare_review(&storage, &preview_request)?;
    check_start_confirmation(
        &prepared.preview,
        prepared.model_verified_free,
        request.allow_unverified_model,
        request.confirm_external,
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

    let review_id = storage
        .ai_reviews()
        .create_review(&NewReview {
            project_id: request.project_id,
            scope_json: serde_json::to_string(&request.scope)
                .map_err(|error| format!("cannot encode the scope: {error}"))?,
            categories_json: serde_json::to_string(&prepared.preview.categories)
                .map_err(|error| format!("cannot encode the categories: {error}"))?,
            profile_id: prepared.profile_id.clone(),
            provider_id: Some(prepared.provider.id),
            provider_label: prepared.provider.label.clone(),
            model: request.model.clone(),
            fingerprint: prepared.fingerprint.clone(),
            started_at: Timestamp::now().as_millis(),
            files: prepared.review_files.clone(),
        })
        .map_err(|error| format!("cannot record the review: {error}"))?;

    let context = plan_batches(prepared.files.clone(), &ContextLimits::default());
    let batch_count = context.batches.len();
    let service = app.state::<ReviewService>();
    let cancellation = service.register(review_id);

    let engine_config = ReviewEngineConfig::default();
    let provider = match model_provider(&prepared.provider, api_key, engine_config.request_timeout)
    {
        Ok(provider) => provider,
        Err(error) => {
            let _ = storage.ai_reviews().finish_review(
                review_id,
                "failed",
                Timestamp::now().as_millis(),
                0,
                0,
                None,
                None,
                Some(&error),
                false,
            );
            service.finish(review_id);
            return Err(error);
        }
    };

    let task_app = app.clone();
    let task_storage = storage.clone();
    let categories = prepared.preview.categories.clone();
    let profile_name = prepared.profile_name.clone();
    let standards = prepared.standards_excerpt.clone();
    let project_name = crate::recovery::load_project(&storage, request.project_id)
        .map(|project| project.name.as_str().to_string())
        .unwrap_or_else(|_| format!("project {}", request.project_id));
    let model = request.model.clone();
    let omitted_count = prepared.omitted.len();

    emit_review_event(
        &app,
        request.project_id,
        ReviewEventDto {
            review_id,
            status: "running".to_string(),
            stage: "batch".to_string(),
            batch_index: 0,
            batch_total: batch_count,
            findings: 0,
            message: Some(format!(
                "reviewing {} files with {}; {} files were omitted from context",
                prepared.preview.file_count, model, omitted_count
            )),
        },
    );

    tauri::async_runtime::spawn(async move {
        let progress_app = task_app.clone();
        let progress_project = request.project_id;
        let progress = move |progress: agentundo_ai::review::ReviewProgress| {
            emit_review_event(
                &progress_app,
                progress_project,
                ReviewEventDto {
                    review_id,
                    status: if progress.stage == "retry" {
                        "retrying".to_string()
                    } else {
                        "running".to_string()
                    },
                    stage: progress.stage.clone(),
                    batch_index: progress.batch_index,
                    batch_total: progress.batch_total,
                    findings: progress.findings,
                    message: None,
                },
            );
        };
        let outcome = agentundo_ai::review::run_review(
            provider,
            &model,
            prepared.files,
            &categories,
            profile_name.as_deref(),
            standards.as_deref(),
            &project_name,
            &engine_config,
            cancellation,
            progress,
        )
        .await;

        let findings: Vec<NewFinding> = outcome
            .findings
            .iter()
            .map(|finding| NewFinding {
                finding_key: finding.finding_key.clone(),
                severity: finding.severity.clone(),
                category: finding.category.clone(),
                title: finding.title.clone(),
                description: finding.description.clone(),
                path: finding.path.clone(),
                line_start: finding.line_start,
                line_end: finding.line_end,
                change_set_id: finding.change_set_id,
                hunk_index: finding.hunk_index,
                evidence: finding.evidence.clone(),
                explanation: finding.explanation.clone(),
                suggested_fix: finding.suggested_fix.clone(),
                confidence: finding.confidence,
                reference_status: finding.reference_status.as_str().to_string(),
                review_model: finding.review_model.clone(),
                created_at: Timestamp::now().as_millis(),
            })
            .collect();
        let inserted = match task_storage
            .ai_reviews()
            .insert_findings(review_id, &findings)
        {
            Ok(count) => count,
            Err(error) => {
                let _ = task_storage.ai_reviews().finish_review(
                    review_id,
                    "failed",
                    Timestamp::now().as_millis(),
                    outcome.tokens_input,
                    outcome.tokens_output,
                    outcome.actual_model.as_deref(),
                    None,
                    Some(&format!("findings could not be stored: {error}")),
                    false,
                );
                task_app.state::<ReviewService>().finish(review_id);
                emit_review_event(
                    &task_app,
                    request.project_id,
                    ReviewEventDto {
                        review_id,
                        status: "failed".to_string(),
                        stage: "finished".to_string(),
                        batch_index: 0,
                        batch_total: batch_count,
                        findings: 0,
                        message: Some("findings could not be stored".to_string()),
                    },
                );
                return;
            }
        };

        let status = match outcome.status {
            ReviewRunStatus::Completed => "completed",
            ReviewRunStatus::Cancelled => "cancelled",
            ReviewRunStatus::Failed => "failed",
        };
        let error = if outcome.errors.is_empty() {
            None
        } else {
            Some(outcome.errors.join("; "))
        };
        let _ = task_storage.ai_reviews().finish_review(
            review_id,
            status,
            Timestamp::now().as_millis(),
            outcome.tokens_input,
            outcome.tokens_output,
            outcome.actual_model.as_deref(),
            None,
            error.as_deref(),
            outcome.partial,
        );
        task_app.state::<ReviewService>().finish(review_id);
        emit_review_event(
            &task_app,
            request.project_id,
            ReviewEventDto {
                review_id,
                status: status.to_string(),
                stage: "finished".to_string(),
                batch_index: batch_count.saturating_sub(1),
                batch_total: batch_count,
                findings: inserted as usize,
                message: if outcome.warnings.is_empty() {
                    None
                } else {
                    Some(outcome.warnings.join("; "))
                },
            },
        );
    });

    Ok(ReviewStartedDto {
        review_id,
        batch_count,
    })
}

/// Command: cancel a running review.
#[tauri::command]
pub fn ai_review_cancel(app: AppHandle, review_id: i64) -> Result<bool, String> {
    let state = app.state::<AppState>();
    let storage = state.storage()?;
    if !app.state::<ReviewService>().cancel(review_id) {
        return Ok(false);
    }
    // The background task records the cancelled status once it observes the
    // token; finishing here as well keeps a quit from leaving it running.
    let review = storage
        .ai_reviews()
        .review(review_id)
        .map_err(|error| format!("cannot read review {review_id}: {error}"))?;
    let project = review.as_ref().map(|review| review.project_id).unwrap_or(0);
    if review.is_some_and(|review| review.status == "running") {
        let _ = storage.ai_reviews().finish_review(
            review_id,
            "cancelled",
            Timestamp::now().as_millis(),
            0,
            0,
            None,
            None,
            Some("the review was cancelled by the user"),
            false,
        );
    }
    emit_review_event(
        &app,
        project,
        ReviewEventDto {
            review_id,
            status: "cancelled".to_string(),
            stage: "finished".to_string(),
            batch_index: 0,
            batch_total: 0,
            findings: 0,
            message: Some(
                "the review was cancelled; already completed requests may still be charged"
                    .to_string(),
            ),
        },
    );
    Ok(true)
}

/// Command: review history of one project.
#[tauri::command]
pub fn ai_review_history(
    state: tauri::State<'_, AppState>,
    request: ReviewHistoryRequestDto,
) -> Result<Vec<ReviewSummaryDto>, String> {
    let storage = state.storage()?;
    project_id(request.project_id)?;
    let reviews = storage
        .ai_reviews()
        .list_reviews(request.project_id, request.limit)
        .map_err(|error| format!("cannot list reviews: {error}"))?;
    reviews
        .into_iter()
        .map(|review| summary_dto(storage, review))
        .collect()
}

/// Command: one review with its files and findings.
#[tauri::command]
pub fn ai_review_detail(
    state: tauri::State<'_, AppState>,
    review_id: i64,
) -> Result<ReviewDetailDto, String> {
    let storage = state.storage()?;
    let repository = storage.ai_reviews();
    let review = repository
        .review(review_id)
        .map_err(|error| format!("cannot read review {review_id}: {error}"))?
        .ok_or_else(|| format!("review {review_id} does not exist"))?;
    let summary = summary_dto(storage, review)?;
    let files = repository
        .review_files(review_id)
        .map_err(|error| format!("cannot read review files: {error}"))?
        .into_iter()
        .map(|file| ReviewCoveredFileDto {
            change_set_id: file.change_set_id,
            path: file.path,
            before_hash: file.before_hash,
            after_hash: file.after_hash,
        })
        .collect();
    let findings = repository
        .findings(review_id)
        .map_err(|error| format!("cannot read findings: {error}"))?
        .into_iter()
        .map(finding_dto)
        .collect();
    Ok(ReviewDetailDto {
        review: summary,
        files,
        findings,
    })
}

/// Command: read the recorded diff of one file of a stored review.
///
/// The diff is rebuilt from the recorded snapshots with the same builder the
/// review used, so the panel can never show content the model did not see. The
/// request is refused for a file the review never covered, which keeps the
/// command from reading arbitrary change sets.
#[tauri::command]
pub fn ai_review_file_diff(
    state: tauri::State<'_, AppState>,
    review_id: i64,
    change_set_id: i64,
    path: String,
) -> Result<ReviewFileDiffDto, String> {
    let storage = state.storage()?;
    let repository = storage.ai_reviews();
    let covered = repository
        .review_files(review_id)
        .map_err(|error| format!("cannot read review files: {error}"))?;
    let is_covered = covered
        .iter()
        .any(|file| file.change_set_id == change_set_id && file.path == path);
    if !is_covered {
        return Err(format!(
            "file {path} of change set {change_set_id} is not part of this review"
        ));
    }
    let review = repository
        .review(review_id)
        .map_err(|error| format!("cannot read review {review_id}: {error}"))?
        .ok_or_else(|| format!("review {review_id} does not exist"))?;
    let project = project_id(review.project_id)?;
    let change_set = storage
        .changes()
        .change_set(
            ChangeSetId::new(change_set_id)
                .map_err(|_| format!("change set {change_set_id} is not valid"))?,
        )
        .map_err(|error| format!("cannot read change set {change_set_id}: {error}"))?
        .ok_or_else(|| format!("change set {change_set_id} is not recorded"))?;
    if change_set.project() != project {
        return Err(format!(
            "change set {change_set_id} belongs to another project"
        ));
    }
    let change = change_set
        .changes()
        .iter()
        .find(|change| change.path().to_string_lossy().replace('\\', "/") == path)
        .ok_or_else(|| format!("change set {change_set_id} does not touch {path}"))?;
    let snapshots = storage
        .snapshots()
        .map_err(|error| format!("cannot open the snapshot store: {error}"))?;
    let read = |hash: Option<&ContentHash>| match hash {
        Some(hash) => snapshots
            .read_bytes_limited(hash, MAX_DECODED_FILE_BYTES + 1)
            .map_err(|error| error.to_string()),
        None => Ok(None),
    };
    let before = read(change.before().map(|state| &state.hash))?;
    let after = read(change.after().map(|state| &state.hash))?;
    let attribution = review_attribution(storage, change_set_id);
    let kind = ReviewChangeKind::from_stored(change.kind().as_str());
    let file = build_file(
        change_set_id,
        &path,
        kind,
        attribution,
        change_set.created_at().as_millis(),
        before.as_deref(),
        after.as_deref(),
        3,
    )?;
    Ok(ReviewFileDiffDto {
        review_id,
        change_set_id,
        path: file.path,
        language: file.language,
        change_kind: kind.as_str().to_string(),
        hunks: file.hunks,
    })
}

/// Command: change the user visible status of a finding.
#[tauri::command]
pub fn ai_finding_status(
    state: tauri::State<'_, AppState>,
    request: FindingStatusRequestDto,
) -> Result<ReviewFindingDto, String> {
    let storage = state.storage()?;
    let finding = storage
        .ai_reviews()
        .set_finding_status(
            request.finding_id,
            &request.status,
            request.note.as_deref(),
            Timestamp::now().as_millis(),
        )
        .map_err(|error| format!("cannot update the finding: {error}"))?;
    Ok(finding_dto(finding))
}

/// Command: audit trail of a finding status.
#[tauri::command]
pub fn ai_finding_history(
    state: tauri::State<'_, AppState>,
    finding_id: i64,
) -> Result<Vec<FindingStatusEventDto>, String> {
    let storage = state.storage()?;
    let events = storage
        .ai_reviews()
        .finding_status_events(finding_id)
        .map_err(|error| format!("cannot read the finding history: {error}"))?;
    Ok(events
        .into_iter()
        .map(|event| FindingStatusEventDto {
            from_status: event.from_status,
            to_status: event.to_status,
            note: event.note,
            at: event.at,
        })
        .collect())
}

/// Command: list configured providers with their declared models.
#[tauri::command]
pub async fn ai_provider_list(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<AiProviderDto>, String> {
    let storage = state.storage()?;
    let keychain = KeychainManager::new(KEYCHAIN_SERVICE).await;
    let repository = storage.ai_reviews();
    let providers = repository
        .list_providers()
        .map_err(|error| format!("cannot list providers: {error}"))?;
    let mut result = Vec::new();
    for provider in providers {
        let models = repository
            .models(provider.id)
            .map_err(|error| format!("cannot read provider models: {error}"))?;
        let has_api_key = keychain
            .has_api_key(&provider.id.to_string())
            .await
            .unwrap_or(false);
        result.push(AiProviderDto {
            id: provider.id,
            kind: provider.kind,
            label: provider.label,
            base_url: provider.base_url,
            default_model: provider.default_model,
            enabled: provider.enabled,
            is_local: provider.is_local,
            requires_key: provider.requires_key,
            has_api_key,
            models: models
                .into_iter()
                .map(|model| ProviderModelDto {
                    model: model.model,
                    verified_free: model.verified_free,
                    context_window: model.context_window,
                })
                .collect(),
        });
    }
    Ok(result)
}

/// Command: create or update a provider and optionally store its key.
#[tauri::command]
pub async fn ai_provider_save(
    state: tauri::State<'_, AppState>,
    request: AiProviderSaveRequestDto,
) -> Result<AiProviderDto, String> {
    let storage = state.storage()?;
    let keychain = KeychainManager::new(KEYCHAIN_SERVICE).await;
    let repository = storage.ai_reviews();
    let values = NewAiProvider {
        kind: request.kind.clone(),
        label: request.label.clone(),
        base_url: request.base_url.clone(),
        default_model: request.default_model.clone(),
        enabled: request.enabled,
        is_local: request.is_local,
        requires_key: request.requires_key,
    };
    let provider = match request.id {
        Some(id) => repository
            .update_provider(id, &values)
            .map_err(|error| format!("cannot update the provider: {error}"))?,
        None => repository
            .create_provider(&values)
            .map_err(|error| format!("cannot create the provider: {error}"))?,
    };
    let key_id = provider.id.to_string();
    if request.clear_api_key {
        let _ = keychain.delete_api_key(&key_id).await;
    }
    if let Some(key) = request.api_key.as_deref().map(str::trim) {
        if !key.is_empty() {
            keychain
                .set_api_key(&key_id, key)
                .await
                .map_err(|error| format!("cannot store the API key in the keychain: {error}"))?;
        }
    }
    let models = repository
        .models(provider.id)
        .map_err(|error| format!("cannot read provider models: {error}"))?;
    let has_api_key = keychain.has_api_key(&key_id).await.unwrap_or(false);
    Ok(AiProviderDto {
        id: provider.id,
        kind: provider.kind,
        label: provider.label,
        base_url: provider.base_url,
        default_model: provider.default_model,
        enabled: provider.enabled,
        is_local: provider.is_local,
        requires_key: provider.requires_key,
        has_api_key,
        models: models
            .into_iter()
            .map(|model| ProviderModelDto {
                model: model.model,
                verified_free: model.verified_free,
                context_window: model.context_window,
            })
            .collect(),
    })
}

/// Command: delete a provider and its stored key.
#[tauri::command]
pub async fn ai_provider_delete(
    state: tauri::State<'_, AppState>,
    provider_id: i64,
) -> Result<bool, String> {
    let storage = state.storage()?;
    let keychain = KeychainManager::new(KEYCHAIN_SERVICE).await;
    let removed = storage
        .ai_reviews()
        .delete_provider(provider_id)
        .map_err(|error| format!("cannot delete the provider: {error}"))?;
    if removed {
        let _ = keychain.delete_api_key(&provider_id.to_string()).await;
    }
    Ok(removed)
}

/// Command: replace the declared model list of a provider.
#[tauri::command]
pub fn ai_provider_models_save(
    state: tauri::State<'_, AppState>,
    request: AiProviderModelsSaveRequestDto,
) -> Result<Vec<ProviderModelDto>, String> {
    let storage = state.storage()?;
    let models: Vec<ProviderModelRecord> = request
        .models
        .iter()
        .map(|model| ProviderModelRecord {
            model: model.model.trim().to_string(),
            verified_free: model.verified_free,
            context_window: model.context_window,
        })
        .filter(|model| !model.model.is_empty())
        .collect();
    storage
        .ai_reviews()
        .replace_models(request.provider_id, &models)
        .map_err(|error| format!("cannot save provider models: {error}"))?;
    storage
        .ai_reviews()
        .models(request.provider_id)
        .map_err(|error| format!("cannot read provider models: {error}"))
        .map(|models| {
            models
                .into_iter()
                .map(|model| ProviderModelDto {
                    model: model.model,
                    verified_free: model.verified_free,
                    context_window: model.context_window,
                })
                .collect()
        })
}

/// Command: ask the provider for its model list and store it.
#[tauri::command]
pub async fn ai_provider_refresh_models(
    state: tauri::State<'_, AppState>,
    provider_id: i64,
) -> Result<Vec<ProviderModelDto>, String> {
    let storage = state.storage()?;
    let repository = storage.ai_reviews();
    let provider = repository
        .provider(provider_id)
        .map_err(|error| format!("cannot read the provider: {error}"))?
        .ok_or_else(|| format!("provider {provider_id} is not configured"))?;
    let keychain = KeychainManager::new(KEYCHAIN_SERVICE).await;
    let key = if provider.requires_key {
        Some(
            keychain
                .get_api_key(&provider.id.to_string())
                .await
                .map_err(|_| "no API key is stored for this provider".to_string())?,
        )
    } else {
        None
    };
    let adapter = model_provider(&provider, key, Duration::from_secs(30))?;
    let models = adapter
        .list_models()
        .await
        .map_err(|error| format!("the provider did not return a model list: {error}"))?;
    let records: Vec<ProviderModelRecord> = models
        .into_iter()
        .map(|model| ProviderModelRecord {
            model: model.id,
            verified_free: provider.is_local && model.verified_free,
            context_window: Some(model.context_window as i64),
        })
        .collect();
    repository
        .replace_models(provider.id, &records)
        .map_err(|error| format!("cannot store the model list: {error}"))?;
    Ok(records
        .into_iter()
        .map(|model| ProviderModelDto {
            model: model.model,
            verified_free: model.verified_free,
            context_window: model.context_window,
        })
        .collect())
}

/// Returns the catalog of review categories for the selector.
#[tauri::command]
pub fn ai_review_categories() -> Vec<String> {
    CATEGORIES.iter().map(|value| value.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use agentundo_core::{ChangeSet, FileChange, FileState};
    use agentundo_core::{ProjectRepository, SnapshotStore};
    use agentundo_storage::{DataPaths, ProviderModelRecord};

    /// Real storage, a registered project and a configured local provider.
    struct ReviewFixture {
        _temp: tempfile::TempDir,
        storage: Storage,
        project_id: i64,
        provider_id: i64,
        next_millis: i64,
    }

    impl ReviewFixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("temp dir");
            let root = temp.path().join("project");
            fs::create_dir_all(root.join("src")).expect("project dir");
            let paths = DataPaths::from_root(temp.path().join("data")).expect("paths");
            let storage = Storage::open(paths).expect("storage");
            let project = storage.projects().register(&root, None).expect("register");
            let provider = storage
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
            storage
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
            Self {
                _temp: temp,
                storage,
                project_id: project.id.get(),
                provider_id: provider.id,
                next_millis: 1_000,
            }
        }

        fn project(&self) -> ProjectId {
            ProjectId::new(self.project_id).expect("project id")
        }

        fn state(&self, content: &[u8]) -> FileState {
            let stored = self
                .storage
                .snapshots()
                .expect("snapshots")
                .store_bytes(content)
                .expect("snapshot");
            FileState::new(stored.hash, stored.size, false)
        }

        fn record(&mut self, changes: Vec<FileChange>) -> i64 {
            let created_at = Timestamp::from_millis(self.next_millis).expect("timestamp");
            self.next_millis += 1_000;
            let project = self.project();
            let changes_repository = self.storage.changes();
            let session = changes_repository
                .record_session(project, Some("codex"), None, created_at)
                .expect("session");
            let operation = changes_repository
                .record_operation(session, "agent", "agent", None, created_at)
                .expect("operation");
            let change_set = ChangeSet::new(project, session, operation, created_at, changes)
                .expect("change set");
            changes_repository
                .record_change_set(&change_set)
                .expect("records")
                .get()
        }

        fn record_modified(&mut self, path: &str, before: &[u8], after: &[u8]) -> i64 {
            let before = self.state(before);
            let after = self.state(after);
            self.record(vec![
                FileChange::modified(path, before, after).expect("change")
            ])
        }

        fn request(&self, scope: ReviewScopeDto) -> ReviewPreviewRequestDto {
            ReviewPreviewRequestDto {
                project_id: self.project_id,
                scope,
                categories: vec!["general".to_string()],
                profile_id: None,
                provider_id: self.provider_id,
                model: "test-model".to_string(),
            }
        }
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

    fn empty_scope(kind: &str) -> ReviewScopeDto {
        ReviewScopeDto {
            kind: kind.to_string(),
            value: None,
            agent_id: None,
            tool: None,
            router: None,
            router_unset: false,
            change_set_id: None,
            hunks: Vec::new(),
            selections: Vec::new(),
        }
    }

    #[test]
    fn preview_lists_files_without_any_api_call() {
        let mut fixture = ReviewFixture::new();
        let set = fixture.record_modified(
            "src/a.rs",
            b"fn a() {\n old();\n}\n",
            b"fn a() {\n new();\n}\n",
        );
        let preview = preview_for(&fixture.storage, &fixture.request(change_set_scope(set)))
            .expect("preview");
        assert_eq!(preview.change_set_count, 1);
        assert_eq!(preview.file_count, 1);
        assert_eq!(preview.files[0].path, "src/a.rs");
        assert_eq!(preview.files[0].insertions, 1);
        assert_eq!(preview.files[0].deletions, 1);
        assert!(preview.estimate.input_tokens > 0);
        assert!(preview.estimate.cost.is_none());
        assert!(!preview.estimate.price_known);
        assert!(preview.omitted.is_empty());
        assert!(!preview.requires_approval);
    }

    #[test]
    fn overlapping_multiple_selections_do_not_duplicate_a_file() {
        let mut fixture = ReviewFixture::new();
        let set = fixture.record_modified("src/a.rs", b"one\n", b"two\n");
        let scope = ReviewScopeDto {
            kind: "multiple".to_string(),
            value: None,
            agent_id: None,
            tool: None,
            router: None,
            router_unset: false,
            change_set_id: None,
            hunks: Vec::new(),
            selections: vec![
                change_set_scope(set),
                ReviewScopeDto {
                    kind: "file".to_string(),
                    value: Some("src/a.rs".to_string()),
                    agent_id: None,
                    tool: None,
                    router: None,
                    router_unset: false,
                    change_set_id: None,
                    hunks: Vec::new(),
                    selections: Vec::new(),
                },
            ],
        };
        let preview = preview_for(&fixture.storage, &fixture.request(scope)).expect("preview");
        assert_eq!(preview.file_count, 1);
        assert_eq!(preview.change_set_ids, vec![set]);
    }

    #[test]
    fn a_hunk_selection_keeps_only_the_selected_hunk() {
        let mut fixture = ReviewFixture::new();
        let mut before = String::new();
        let mut after = String::new();
        for line in 1..=30 {
            before.push_str(&format!("line {line}\n"));
            if line == 2 {
                after.push_str("line 2 changed\n");
            } else if line == 28 {
                after.push_str("line 28 changed\n");
            } else {
                after.push_str(&format!("line {line}\n"));
            }
        }
        let set = fixture.record_modified("src/big.rs", before.as_bytes(), after.as_bytes());
        let full = preview_for(&fixture.storage, &fixture.request(change_set_scope(set)))
            .expect("full preview");
        assert_eq!(full.files[0].hunk_count, 2);

        let scope = ReviewScopeDto {
            kind: "hunks".to_string(),
            value: Some("src/big.rs".to_string()),
            agent_id: None,
            tool: None,
            router: None,
            router_unset: false,
            change_set_id: Some(set),
            hunks: vec![0],
            selections: Vec::new(),
        };
        let preview = preview_for(&fixture.storage, &fixture.request(scope)).expect("hunk preview");
        assert_eq!(preview.files[0].hunk_count, 1);
        assert_eq!(preview.files[0].insertions, 1);
    }

    #[test]
    fn a_change_set_of_another_project_is_rejected() {
        let mut first = ReviewFixture::new();
        let mut second = ReviewFixture::new();
        let other = second.record_modified("src/other.rs", b"a\n", b"b\n");
        let error = preview_for(&first.storage, &first.request(change_set_scope(other)))
            .expect_err("cross project");
        assert!(error.contains("not recorded in this project"), "{error}");

        // A local selection still works, so the rejection is about the foreign id.
        let own = first.record_modified("src/own.rs", b"a\n", b"b\n");
        assert!(preview_for(&first.storage, &first.request(change_set_scope(own))).is_ok());
    }

    #[test]
    fn a_secret_is_reported_without_its_value() {
        let mut fixture = ReviewFixture::new();
        let set = fixture.record_modified(
            "src/env.rs",
            b"token = \"\"\n",
            b"token = \"ghp_1234567890abcdefghijklmnopqrstuvwxyz\"\n",
        );
        let preview = preview_for(&fixture.storage, &fixture.request(change_set_scope(set)))
            .expect("preview");
        let github = preview
            .secrets
            .iter()
            .find(|warning| warning.kind == "githubToken")
            .expect("github token warning");
        assert!(github.count >= 1);
        assert_eq!(github.paths, vec!["src/env.rs".to_string()]);
        let serialized = serde_json::to_string(&preview).expect("json");
        assert!(!serialized.contains("ghp_1234567890"));
    }

    #[test]
    fn an_external_unverified_model_needs_an_explicit_charge_acceptance() {
        let mut fixture = ReviewFixture::new();
        let set = fixture.record_modified("src/a.rs", b"a\n", b"b\n");
        let external = fixture
            .storage
            .ai_reviews()
            .create_provider(&NewAiProvider {
                kind: "openrouter".to_string(),
                label: "External".to_string(),
                base_url: "https://openrouter.ai/api/v1".to_string(),
                default_model: Some("paid-model".to_string()),
                enabled: true,
                is_local: false,
                requires_key: true,
            })
            .expect("external provider");
        fixture
            .storage
            .ai_reviews()
            .replace_models(
                external.id,
                &[ProviderModelRecord {
                    model: "paid-model".to_string(),
                    verified_free: false,
                    context_window: None,
                }],
            )
            .expect("models");
        let mut request = fixture.request(change_set_scope(set));
        request.provider_id = external.id;
        request.model = "paid-model".to_string();
        let preview = preview_for(&fixture.storage, &request).expect("preview");
        assert!(preview.requires_approval);
        assert!(!preview.provider_is_local);
        assert!(!preview.model_verified_free);

        let error = check_start_confirmation(&preview, false, false, true)
            .expect_err("unverified paid model");
        assert!(error.contains("not marked free"));
        check_start_confirmation(&preview, false, true, true).expect("accepted");
        let error = check_start_confirmation(&preview, true, true, false).expect_err("unconfirmed");
        assert!(error.contains("confirm"));
    }

    #[test]
    fn a_later_change_makes_a_stored_review_stale() {
        let mut fixture = ReviewFixture::new();
        let set = fixture.record_modified("src/a.rs", b"one\n", b"two\n");
        let repository = fixture.storage.ai_reviews();
        let review_id = repository
            .create_review(&NewReview {
                project_id: fixture.project_id,
                scope_json: "{\"kind\":\"change_set\"}".to_string(),
                categories_json: "[\"general\"]".to_string(),
                profile_id: None,
                provider_id: Some(fixture.provider_id),
                provider_label: "Local test".to_string(),
                model: "test-model".to_string(),
                fingerprint: "f".to_string(),
                started_at: 5_000,
                files: vec![ReviewFileRecord {
                    change_set_id: set,
                    path: "src/a.rs".to_string(),
                    before_hash: None,
                    after_hash: None,
                }],
            })
            .expect("review");
        assert!(!repository.is_stale(review_id).expect("fresh"));

        fixture.next_millis = 6_000;
        fixture.record_modified("src/a.rs", b"two\n", b"three\n");
        assert!(repository.is_stale(review_id).expect("stale"));
    }

    #[test]
    fn a_running_review_is_marked_interrupted_after_a_restart() {
        let fixture = ReviewFixture::new();
        let repository = fixture.storage.ai_reviews();
        let review_id = repository
            .create_review(&NewReview {
                project_id: fixture.project_id,
                scope_json: "{}".to_string(),
                categories_json: "[\"general\"]".to_string(),
                profile_id: None,
                provider_id: Some(fixture.provider_id),
                provider_label: "Local test".to_string(),
                model: "test-model".to_string(),
                fingerprint: "f".to_string(),
                started_at: 1_000,
                files: Vec::new(),
            })
            .expect("review");
        assert_eq!(repository.mark_interrupted(2_000).expect("sweep"), 1);
        let review = repository.review(review_id).expect("read").expect("row");
        assert_eq!(review.status, "interrupted");
        assert!(review.error.is_some());
    }

    #[test]
    fn a_finding_status_change_is_audited_and_persists() {
        let mut fixture = ReviewFixture::new();
        let set = fixture.record_modified("src/a.rs", b"a\n", b"b\n");
        let repository = fixture.storage.ai_reviews();
        let review_id = repository
            .create_review(&NewReview {
                project_id: fixture.project_id,
                scope_json: "{}".to_string(),
                categories_json: "[\"general\"]".to_string(),
                profile_id: None,
                provider_id: Some(fixture.provider_id),
                provider_label: "Local test".to_string(),
                model: "test-model".to_string(),
                fingerprint: "f".to_string(),
                started_at: 1_000,
                files: vec![ReviewFileRecord {
                    change_set_id: set,
                    path: "src/a.rs".to_string(),
                    before_hash: None,
                    after_hash: None,
                }],
            })
            .expect("review");
        repository
            .insert_findings(
                review_id,
                &[NewFinding {
                    finding_key: "f-1".to_string(),
                    severity: "high".to_string(),
                    category: "bugs".to_string(),
                    title: "One".to_string(),
                    description: "d".to_string(),
                    path: Some("src/a.rs".to_string()),
                    line_start: Some(1),
                    line_end: Some(1),
                    change_set_id: Some(set),
                    hunk_index: Some(0),
                    evidence: None,
                    explanation: None,
                    suggested_fix: None,
                    confidence: None,
                    reference_status: "verified".to_string(),
                    review_model: "test-model".to_string(),
                    created_at: 1_500,
                }],
            )
            .expect("findings");
        let finding = repository.findings(review_id).expect("findings")[0].clone();
        let updated = repository
            .set_finding_status(finding.id, "acknowledged", Some("seen"), 2_000)
            .expect("status");
        assert_eq!(updated.status, "acknowledged");
        let events = repository
            .finding_status_events(finding.id)
            .expect("history");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].from_status, "open");
        assert_eq!(events[0].to_status, "acknowledged");
    }

    #[test]
    fn history_survives_reopening_the_database() {
        let mut fixture = ReviewFixture::new();
        let set = fixture.record_modified("src/a.rs", b"a\n", b"b\n");
        fixture
            .storage
            .ai_reviews()
            .create_review(&NewReview {
                project_id: fixture.project_id,
                scope_json: "{}".to_string(),
                categories_json: "[\"general\"]".to_string(),
                profile_id: None,
                provider_id: Some(fixture.provider_id),
                provider_label: "Local test".to_string(),
                model: "test-model".to_string(),
                fingerprint: "f".to_string(),
                started_at: 1_000,
                files: vec![ReviewFileRecord {
                    change_set_id: set,
                    path: "src/a.rs".to_string(),
                    before_hash: None,
                    after_hash: None,
                }],
            })
            .expect("review");
        let data_dir = fixture.storage.paths().root().to_path_buf();
        drop(fixture.storage);
        let reopened =
            Storage::open(DataPaths::from_root(data_dir).expect("paths")).expect("reopen");
        let reviews = reopened
            .ai_reviews()
            .list_reviews(fixture.project_id, 10)
            .expect("history");
        assert_eq!(reviews.len(), 1);
    }

    #[test]
    fn an_empty_selection_is_refused_with_a_readable_error() {
        let fixture = ReviewFixture::new();
        let error = preview_for(&fixture.storage, &fixture.request(empty_scope("project")))
            .expect_err("empty project");
        assert!(error.contains("no recorded change"), "{error}");
    }
}
