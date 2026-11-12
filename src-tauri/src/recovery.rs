// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: recovery.rs
// Author: Ahmet Kiremitci
// Description: Typed recovery IPC commands backed by the real recovery engine

//! Recovery IPC surface.
//!
//! The desktop shell never exposes Rust domain types to the frontend. Every
//! command resolves the registered project root, calls a public API of
//! `agentundo-recovery` and projects the result into a camelCase DTO that
//! mirrors `ui/src/ipc/types.ts`.
//!
//! Commands that plan or apply a recovery run on Tauri's blocking thread pool:
//! planning reads files from disk and applying writes them, so both must stay
//! off the async executor. The cross-process project lock is acquired by the
//! engine inside a single command and is never held across two IPC calls.

use std::collections::BTreeMap;
use std::path::Path;

use agentundo_core::{Project, ProjectId, ProjectRepository, SessionId, Timestamp};
use agentundo_recovery::{
    ApplyOptions, ApplyOutcome, ApplyResult, ConflictInfo, ConflictOption, RecoveryEngine,
    Selection, UndoPlan,
};
use agentundo_storage::project_lock::{LOCK_DIR_NAME, LOCK_FILE_NAME};
use agentundo_storage::{
    RecoveryFileActionKind, RecoveryFileActionRecord, RecoveryFileActionStatus,
    RecoveryOperationKind, RecoveryOperationRecord, RecoveryOperationStatus, Storage,
};
use serde::{Deserialize, Serialize};

use crate::state::AppState;

/// Maximum number of change sets inspected when listing sessions.
const MAX_SESSION_CHANGE_SETS: usize = 10_000;
/// Default number of history rows when the caller sends `0`.
const DEFAULT_HISTORY_LIMIT: usize = 50;
/// Upper bound for a history query, so a bad limit cannot load the whole journal.
const MAX_HISTORY_LIMIT: usize = 500;

/// Writing direction of a recovery request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecoveryDirection {
    /// Revert recorded changes.
    Undo,
    /// Re-apply changes that a previous undo reverted.
    Redo,
}

/// Scope requested by the frontend.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryScopeRequestDto {
    /// `project`, `agent`, `session`, `file` or `operation`.
    pub kind: String,
    /// Scope value: an agent name, a session/operation id or a file path.
    #[serde(default)]
    pub value: Option<RecoveryScopeValueDto>,
}

/// Scope value that may arrive as a JSON string or a JSON number.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum RecoveryScopeValueDto {
    /// Text value, used for agent names and file paths.
    Text(String),
    /// Numeric value, used for session and operation identifiers.
    Number(i64),
}

impl RecoveryScopeValueDto {
    /// Returns the value as text.
    fn as_text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Number(number) => number.to_string(),
        }
    }

    /// Returns the value as a positive identifier.
    fn as_identifier(&self, field: &str) -> Result<i64, String> {
        let parsed = match self {
            Self::Number(number) => *number,
            Self::Text(text) => text.trim().parse::<i64>().map_err(|_| {
                format!("recovery scope {field} must be a positive identifier, got {text:?}")
            })?,
        };
        if parsed <= 0 {
            return Err(format!(
                "recovery scope {field} must be a positive identifier, got {parsed}"
            ));
        }
        Ok(parsed)
    }
}

/// Request of the `recovery_plan` command.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryPlanRequestDto {
    /// Undo or redo.
    pub direction: RecoveryDirection,
    /// Scope to plan for.
    pub scope: RecoveryScopeRequestDto,
}

/// Request of the `recovery_apply` command.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryApplyRequestDto {
    /// Undo or redo.
    pub direction: RecoveryDirection,
    /// Scope to apply.
    pub scope: RecoveryScopeRequestDto,
    /// Explicit permission to overwrite content that changed outside AgentUndo.
    #[serde(default)]
    pub allow_restore_anyway: bool,
    /// Explicit user confirmation; applying is refused while this is `false`.
    #[serde(default)]
    pub confirm: bool,
}

/// Scope echoed back to the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryScopeDto {
    /// `project`, `agent`, `session`, `file`, `operation` or `changeSet`.
    pub kind: String,
    /// Text form of the scope value, when the scope has one.
    pub value: Option<String>,
}

/// One planned file action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryPlannedFileDto {
    /// Project-relative path.
    pub path: String,
    /// `restore`, `delete`, `keep_current` or `restore_anyway`.
    pub action: String,
    /// Whether the file already matches the target state.
    pub is_idempotent: bool,
    /// Whether the file conflicts with the recorded state.
    pub has_conflict: bool,
    /// Explanation of the conflict, when one was detected.
    pub conflict_reason: Option<String>,
    /// Resolution options offered for this file.
    pub conflict_options: Vec<String>,
    /// Unified-style preview of the content change.
    pub diff_preview: String,
    /// Content hash observed on disk while planning.
    pub current_hash: Option<String>,
    /// Content hash the action restores.
    pub target_hash: Option<String>,
    /// Content hash recorded for the state the operation starts from.
    pub expected_hash: Option<String>,
    /// Executable bit the restored file must have.
    pub target_executable: bool,
}

/// One conflict raised by a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryPlanConflictDto {
    /// Project-relative path.
    pub path: String,
    /// Why the conflict occurred.
    pub reason: String,
    /// Resolution options offered for this path.
    pub options: Vec<String>,
}

/// Dry-run plan returned to the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryPlanDto {
    /// Undo or redo.
    pub direction: String,
    /// Whether the plan is a redo plan.
    pub is_redo: bool,
    /// Project the plan belongs to.
    pub project_id: i64,
    /// Scope the caller requested.
    pub requested_scope: RecoveryScopeDto,
    /// Scope the engine actually planned for.
    pub resolved_scope: RecoveryScopeDto,
    /// Change sets included in the plan.
    pub change_set_ids: Vec<u64>,
    /// Human readable plan summary.
    pub summary: String,
    /// Stable plan fingerprint.
    pub fingerprint: String,
    /// Per-file actions, ordered by path.
    pub files: Vec<RecoveryPlannedFileDto>,
    /// Conflicts detected while planning.
    pub conflicts: Vec<RecoveryPlanConflictDto>,
    /// Number of files that would be written or removed.
    pub actionable_count: usize,
    /// Number of files already in their target state.
    pub idempotent_count: usize,
}

/// One journaled file action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryFileActionDto {
    /// Project-relative path.
    pub path: String,
    /// `restore`, `delete` or `rename`.
    pub action: String,
    /// `pending`, `applied`, `skipped`, `conflict` or `failed`.
    pub status: String,
    /// Hash expected before the action ran.
    pub expected_current_hash: Option<String>,
    /// Hash the action restored.
    pub target_hash: Option<String>,
    /// Explanation recorded for a conflict.
    pub conflict_reason: Option<String>,
    /// When the action was applied.
    pub applied_at: Option<String>,
}

/// One journaled recovery operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryOperationDto {
    /// Journal row identifier.
    pub id: u64,
    /// Project the operation belongs to.
    pub project_id: i64,
    /// `undo` or `redo`.
    pub kind: String,
    /// `planned`, `applying`, `applied`, `failed` or `rolled_back`.
    pub status: String,
    /// JSON description of the selected scope.
    pub scope_json: String,
    /// Plan fingerprint recorded with the operation.
    pub fingerprint: String,
    /// Change set the operation targets, when any.
    pub target_change_set_id: Option<i64>,
    /// Journaled operation this redo reverts, when any.
    pub redo_of: Option<u64>,
    /// When the operation was planned.
    pub created_at: String,
    /// When the operation started writing to disk.
    pub started_at: Option<String>,
    /// When the operation reached a terminal state.
    pub finished_at: Option<String>,
    /// Failure or rollback explanation.
    pub error_message: Option<String>,
    /// Number of file actions in the operation.
    pub file_count: usize,
    /// Per-file outcomes.
    pub file_actions: Vec<RecoveryFileActionDto>,
}

/// Per-status counts and the newest operation of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryStatusDto {
    /// Project the summary describes.
    pub project_id: i64,
    /// Number of planned operations.
    pub planned: usize,
    /// Number of operations currently applying.
    pub applying: usize,
    /// Number of successfully applied operations.
    pub applied: usize,
    /// Number of failed operations.
    pub failed: usize,
    /// Number of rolled-back operations.
    pub rolled_back: usize,
    /// Total number of journaled operations.
    pub total: usize,
    /// Newest operation, when any.
    pub latest: Option<RecoveryOperationDto>,
    /// Whether the cross-process project lock file currently exists.
    pub lock_held: bool,
    /// Newest recorded change set of the project, when any.
    pub latest_change_set_id: Option<i64>,
}

/// A session that produced recorded changes in the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoverySessionDto {
    /// Session identifier.
    pub id: i64,
    /// Agent recorded on the session, when known.
    pub agent: Option<String>,
    /// Number of change sets recorded for the session.
    pub change_set_count: usize,
    /// Creation time of the newest change set of the session.
    pub latest_change_at: String,
}

/// Outcome of an apply attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryApplyOutcomeDto {
    /// `applied`, `conflict`, `rolled_back` or `failed`.
    pub result: String,
    /// Journal operation created for this attempt, when one was created.
    pub operation_id: Option<u64>,
    /// Human readable explanation of the result.
    pub message: String,
    /// Per-file outcomes keyed by project-relative path.
    pub file_results: BTreeMap<String, String>,
    /// Conflicts that blocked the attempt, or that were explicitly overridden.
    pub conflicts: Vec<RecoveryPlanConflictDto>,
    /// Safety snapshots taken before a restore-anyway overwrite.
    pub safety_snapshots: BTreeMap<String, String>,
    /// Number of safety snapshots taken.
    pub safety_snapshot_count: usize,
}

/// Returns the recovery journal summary of a project.
#[tauri::command]
pub async fn recovery_status(
    state: tauri::State<'_, AppState>,
    project_id: i64,
) -> Result<RecoveryStatusDto, String> {
    let storage = state.storage()?.clone();
    blocking(move || status_for(&storage, project_id)).await
}

/// Returns the newest recovery operations of a project, newest first.
#[tauri::command]
pub async fn recovery_history(
    state: tauri::State<'_, AppState>,
    project_id: i64,
    limit: usize,
) -> Result<Vec<RecoveryOperationDto>, String> {
    let storage = state.storage()?.clone();
    blocking(move || history_for(&storage, project_id, limit)).await
}

/// Lists the sessions that recorded changes in a project, newest first.
#[tauri::command]
pub async fn list_sessions(
    state: tauri::State<'_, AppState>,
    project_id: i64,
) -> Result<Vec<RecoverySessionDto>, String> {
    let storage = state.storage()?.clone();
    blocking(move || sessions_for(&storage, project_id)).await
}

/// Plans an undo or redo operation without writing anything.
#[tauri::command]
pub async fn recovery_plan(
    state: tauri::State<'_, AppState>,
    project_id: i64,
    request: RecoveryPlanRequestDto,
) -> Result<RecoveryPlanDto, String> {
    let storage = state.storage()?.clone();
    blocking(move || plan_for(&storage, project_id, &request)).await
}

/// Applies an undo or redo operation after an explicit confirmation.
#[tauri::command]
pub async fn recovery_apply(
    state: tauri::State<'_, AppState>,
    project_id: i64,
    request: RecoveryApplyRequestDto,
) -> Result<RecoveryApplyOutcomeDto, String> {
    let storage = state.storage()?.clone();
    blocking(move || apply_for(&storage, project_id, &request)).await
}

/// Reconciles journal operations left in the `applying` state.
#[tauri::command]
pub async fn recovery_crash_recover(
    state: tauri::State<'_, AppState>,
    project_id: i64,
) -> Result<Vec<RecoveryOperationDto>, String> {
    let storage = state.storage()?.clone();
    blocking(move || crash_recover_for(&storage, project_id)).await
}

/// Runs a blocking recovery task on Tauri's blocking thread pool.
async fn blocking<T>(task: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String>
where
    T: Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| format!("recovery task could not be completed: {error}"))?
}

fn status_for(storage: &Storage, project_id: i64) -> Result<RecoveryStatusDto, String> {
    let project = load_project(storage, project_id)?;
    let engine = engine(storage)?;
    let summary = engine
        .status(project.id)
        .map_err(|error| format!("cannot read the recovery status: {error}"))?;
    let latest_change_set_id = storage
        .changes()
        .latest_change_set_id(project.id)
        .map_err(|error| format!("cannot read the latest change set: {error}"))?
        .map(|id| id.get());

    Ok(RecoveryStatusDto {
        project_id: project.id.get(),
        planned: summary.planned,
        applying: summary.applying,
        applied: summary.applied,
        failed: summary.failed,
        rolled_back: summary.rolled_back,
        total: summary.total(),
        latest: summary.latest.as_ref().map(RecoveryOperationDto::from),
        lock_held: lock_held(&project.root),
        latest_change_set_id,
    })
}

fn history_for(
    storage: &Storage,
    project_id: i64,
    limit: usize,
) -> Result<Vec<RecoveryOperationDto>, String> {
    let project = load_project(storage, project_id)?;
    let engine = engine(storage)?;
    let limit = match limit {
        0 => DEFAULT_HISTORY_LIMIT,
        value => value.min(MAX_HISTORY_LIMIT),
    };
    let operations = engine
        .history(project.id, limit)
        .map_err(|error| format!("cannot read the recovery history: {error}"))?;

    Ok(operations.iter().map(RecoveryOperationDto::from).collect())
}

fn sessions_for(storage: &Storage, project_id: i64) -> Result<Vec<RecoverySessionDto>, String> {
    let project = load_project(storage, project_id)?;
    let changes = storage.changes();
    let change_sets = changes
        .change_sets_for_project(project.id, MAX_SESSION_CHANGE_SETS)
        .map_err(|error| format!("cannot list the project change sets: {error}"))?;

    let mut sessions: BTreeMap<i64, (usize, Timestamp)> = BTreeMap::new();
    for change_set in &change_sets {
        let entry = sessions
            .entry(change_set.session().get())
            .or_insert((0, change_set.created_at()));
        entry.0 += 1;
        if change_set.created_at() > entry.1 {
            entry.1 = change_set.created_at();
        }
    }

    let mut rows = Vec::with_capacity(sessions.len());
    for (id, (change_set_count, latest)) in sessions {
        let session_id =
            SessionId::new(id).map_err(|error| format!("stored session id is invalid: {error}"))?;
        let agent = changes
            .session_agent_name(session_id)
            .map_err(|error| format!("cannot read session {id}: {error}"))?;
        rows.push(RecoverySessionDto {
            id,
            agent,
            change_set_count,
            latest_change_at: latest.to_rfc3339(),
        });
    }

    rows.sort_by(|left, right| {
        right
            .latest_change_at
            .cmp(&left.latest_change_at)
            .then_with(|| right.id.cmp(&left.id))
    });
    Ok(rows)
}

fn plan_for(
    storage: &Storage,
    project_id: i64,
    request: &RecoveryPlanRequestDto,
) -> Result<RecoveryPlanDto, String> {
    let project = load_project(storage, project_id)?;
    let requested_scope = requested_scope(&request.scope)?;
    let selection = resolve_selection(storage, project.id, requested_scope)?;
    let engine = engine(storage)?;
    let plan = build_plan(&engine, request.direction, &selection, &project.root)?;

    Ok(plan_dto(request.direction, &request.scope, &plan))
}

fn apply_for(
    storage: &Storage,
    project_id: i64,
    request: &RecoveryApplyRequestDto,
) -> Result<RecoveryApplyOutcomeDto, String> {
    ensure_confirmed(request.confirm)?;

    let project = load_project(storage, project_id)?;
    let requested_scope = requested_scope(&request.scope)?;
    let selection = resolve_selection(storage, project.id, requested_scope)?;
    let engine = engine(storage)?;
    let plan = build_plan(&engine, request.direction, &selection, &project.root)?;
    let options = ApplyOptions {
        allow_restore_anyway: request.allow_restore_anyway,
    };

    let outcome = match request.direction {
        RecoveryDirection::Undo => engine.apply_undo(&plan, &project.root, options),
        RecoveryDirection::Redo => engine.apply_redo(&plan, &project.root, options),
    }
    .map_err(|error| format!("cannot apply the recovery plan: {error}"))?;

    Ok(apply_outcome_dto(outcome))
}

fn crash_recover_for(
    storage: &Storage,
    project_id: i64,
) -> Result<Vec<RecoveryOperationDto>, String> {
    let project = load_project(storage, project_id)?;
    let engine = engine(storage)?;
    let recovered = engine
        .crash_recover(&project.root)
        .map_err(|error| format!("crash recovery failed: {error}"))?;

    Ok(recovered.iter().map(RecoveryOperationDto::from).collect())
}

/// Rejects an apply request that did not carry explicit user confirmation.
fn ensure_confirmed(confirm: bool) -> Result<(), String> {
    if confirm {
        Ok(())
    } else {
        Err(
            "recovery apply requires explicit confirmation; review the plan and confirm it first"
                .to_string(),
        )
    }
}

fn engine(storage: &Storage) -> Result<RecoveryEngine, String> {
    RecoveryEngine::new(storage)
        .map_err(|error| format!("cannot create the recovery engine: {error}"))
}

fn build_plan(
    engine: &RecoveryEngine,
    direction: RecoveryDirection,
    selection: &Selection,
    project_root: &Path,
) -> Result<UndoPlan, String> {
    match direction {
        RecoveryDirection::Undo => engine.plan_undo(selection, project_root),
        RecoveryDirection::Redo => engine.plan_redo(selection, project_root),
    }
    .map_err(|error| format!("cannot plan the recovery operation: {error}"))
}

/// Loads the registered project and rejects unknown identifiers.
fn load_project(storage: &Storage, project_id: i64) -> Result<Project, String> {
    let id = ProjectId::new(project_id)
        .map_err(|_| format!("project id must be a positive number, got {project_id}"))?;
    storage
        .projects()
        .get(id)
        .map_err(|error| format!("cannot read project {project_id}: {error}"))?
        .ok_or_else(|| format!("project {project_id} is not registered with AgentUndo"))
}

/// Scope as interpreted from the request.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RequestedScope {
    /// The newest change set of the project.
    Project,
    /// A concrete engine selection.
    Selection(Selection),
}

fn requested_scope(scope: &RecoveryScopeRequestDto) -> Result<RequestedScope, String> {
    match scope.kind.as_str() {
        "project" => Ok(RequestedScope::Project),
        "agent" => {
            let name = required_text(scope, "agent")?;
            Ok(RequestedScope::Selection(Selection::Agent { name }))
        }
        "session" => {
            let id = required_identifier(scope, "session")?;
            Ok(RequestedScope::Selection(Selection::Session { id }))
        }
        "file" => {
            let path = required_text(scope, "file")?;
            Ok(RequestedScope::Selection(Selection::File { path }))
        }
        "operation" => {
            let id = required_identifier(scope, "operation")?;
            Ok(RequestedScope::Selection(Selection::Operation { id }))
        }
        other => Err(format!(
            "unknown recovery scope {other:?}; expected project, agent, session, file or operation"
        )),
    }
}

fn resolve_selection(
    storage: &Storage,
    project_id: ProjectId,
    requested: RequestedScope,
) -> Result<Selection, String> {
    match requested {
        RequestedScope::Project => {
            let latest = storage
                .changes()
                .latest_change_set_id(project_id)
                .map_err(|error| format!("cannot read the latest change set: {error}"))?
                .ok_or_else(|| {
                    "project has no recorded change sets to recover; record an agent change set first"
                        .to_string()
                })?;
            let id = u64::try_from(latest.get())
                .map_err(|_| format!("stored change set id is out of range: {latest}"))?;
            Ok(Selection::ChangeSet { id })
        }
        RequestedScope::Selection(selection) => Ok(selection),
    }
}

fn required_text(scope: &RecoveryScopeRequestDto, field: &str) -> Result<String, String> {
    let Some(value) = &scope.value else {
        return Err(format!("recovery scope {field} requires a value"));
    };
    let text = value.as_text();
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("recovery scope {field} must not be empty"));
    }
    Ok(text.to_string())
}

fn required_identifier(scope: &RecoveryScopeRequestDto, field: &str) -> Result<u64, String> {
    let Some(value) = &scope.value else {
        return Err(format!("recovery scope {field} requires an identifier"));
    };
    let id = value.as_identifier(field)?;
    u64::try_from(id).map_err(|_| format!("recovery scope {field} is out of range: {id}"))
}

fn lock_held(project_root: &Path) -> bool {
    project_root
        .join(LOCK_DIR_NAME)
        .join(LOCK_FILE_NAME)
        .is_file()
}

fn plan_dto(
    direction: RecoveryDirection,
    requested: &RecoveryScopeRequestDto,
    plan: &UndoPlan,
) -> RecoveryPlanDto {
    let conflicts_by_path: BTreeMap<&str, &ConflictInfo> = plan
        .conflicts
        .iter()
        .map(|conflict| (conflict.path.as_str(), conflict))
        .collect();

    let files = plan
        .file_actions
        .values()
        .map(|action| RecoveryPlannedFileDto {
            path: action.path.clone(),
            action: action.action.as_str().to_string(),
            is_idempotent: action.is_idempotent,
            has_conflict: action.has_conflict,
            conflict_reason: action.conflict_reason.clone(),
            conflict_options: conflicts_by_path
                .get(action.path.as_str())
                .map(|conflict| {
                    conflict
                        .options
                        .iter()
                        .map(|option| conflict_option_str(*option).to_string())
                        .collect()
                })
                .unwrap_or_default(),
            diff_preview: action.diff_preview.clone(),
            current_hash: action.current_hash.clone(),
            target_hash: action.target_hash.clone(),
            expected_hash: action.expected_hash.clone(),
            target_executable: action.target_executable,
        })
        .collect();

    let conflicts = plan
        .conflicts
        .iter()
        .map(RecoveryPlanConflictDto::from)
        .collect();

    RecoveryPlanDto {
        direction: direction_str(direction).to_string(),
        is_redo: plan.is_redo,
        project_id: i64::try_from(plan.project_id).unwrap_or(i64::MAX),
        requested_scope: requested_scope_dto(requested),
        resolved_scope: selection_dto(&plan.selection),
        change_set_ids: plan.change_set_ids.clone(),
        summary: plan.summary.clone(),
        fingerprint: plan.fingerprint.as_string(),
        files,
        conflicts,
        actionable_count: plan.actionable_count(),
        idempotent_count: plan.idempotent_count(),
    }
}

fn apply_outcome_dto(outcome: ApplyOutcome) -> RecoveryApplyOutcomeDto {
    let file_results = outcome
        .file_results
        .iter()
        .map(|(path, result)| (path.clone(), file_apply_result_str(*result).to_string()))
        .collect();
    let safety_snapshot_count = outcome.safety_snapshots.len();
    let conflicts = outcome
        .conflicts
        .iter()
        .map(RecoveryPlanConflictDto::from)
        .collect();

    RecoveryApplyOutcomeDto {
        result: apply_result_str(outcome.result).to_string(),
        operation_id: outcome.operation_id,
        message: outcome.message,
        file_results,
        conflicts,
        safety_snapshots: outcome.safety_snapshots,
        safety_snapshot_count,
    }
}

fn requested_scope_dto(scope: &RecoveryScopeRequestDto) -> RecoveryScopeDto {
    RecoveryScopeDto {
        kind: scope.kind.clone(),
        value: scope.value.as_ref().map(RecoveryScopeValueDto::as_text),
    }
}

fn selection_dto(selection: &Selection) -> RecoveryScopeDto {
    match selection {
        Selection::Agent { name } => RecoveryScopeDto {
            kind: "agent".to_string(),
            value: Some(name.clone()),
        },
        Selection::Session { id } => RecoveryScopeDto {
            kind: "session".to_string(),
            value: Some(id.to_string()),
        },
        Selection::File { path } => RecoveryScopeDto {
            kind: "file".to_string(),
            value: Some(path.clone()),
        },
        Selection::Operation { id } => RecoveryScopeDto {
            kind: "operation".to_string(),
            value: Some(id.to_string()),
        },
        Selection::ChangeSet { id } => RecoveryScopeDto {
            kind: "changeSet".to_string(),
            value: Some(id.to_string()),
        },
    }
}

fn direction_str(direction: RecoveryDirection) -> &'static str {
    match direction {
        RecoveryDirection::Undo => "undo",
        RecoveryDirection::Redo => "redo",
    }
}

fn apply_result_str(result: ApplyResult) -> &'static str {
    match result {
        ApplyResult::Applied => "applied",
        ApplyResult::Conflict => "conflict",
        ApplyResult::RolledBack => "rolled_back",
        ApplyResult::Failed => "failed",
    }
}

fn file_apply_result_str(result: agentundo_recovery::FileApplyResult) -> &'static str {
    match result {
        agentundo_recovery::FileApplyResult::Applied => "applied",
        agentundo_recovery::FileApplyResult::Skipped => "skipped",
        agentundo_recovery::FileApplyResult::Conflict => "conflict",
        agentundo_recovery::FileApplyResult::Failed => "failed",
    }
}

fn conflict_option_str(option: ConflictOption) -> &'static str {
    match option {
        ConflictOption::KeepCurrent => "keep_current",
        ConflictOption::RestoreAnyway => "restore_anyway",
        ConflictOption::Abort => "abort",
    }
}

fn operation_kind_str(kind: RecoveryOperationKind) -> &'static str {
    match kind {
        RecoveryOperationKind::Undo => "undo",
        RecoveryOperationKind::Redo => "redo",
    }
}

fn operation_status_str(status: RecoveryOperationStatus) -> &'static str {
    match status {
        RecoveryOperationStatus::Planned => "planned",
        RecoveryOperationStatus::Applying => "applying",
        RecoveryOperationStatus::Applied => "applied",
        RecoveryOperationStatus::Failed => "failed",
        RecoveryOperationStatus::RolledBack => "rolled_back",
    }
}

fn file_action_kind_str(kind: RecoveryFileActionKind) -> &'static str {
    match kind {
        RecoveryFileActionKind::Restore => "restore",
        RecoveryFileActionKind::Delete => "delete",
        RecoveryFileActionKind::Rename => "rename",
    }
}

fn file_action_status_str(status: RecoveryFileActionStatus) -> &'static str {
    match status {
        RecoveryFileActionStatus::Pending => "pending",
        RecoveryFileActionStatus::Applied => "applied",
        RecoveryFileActionStatus::Skipped => "skipped",
        RecoveryFileActionStatus::Conflict => "conflict",
        RecoveryFileActionStatus::Failed => "failed",
    }
}

fn timestamp_str(value: Timestamp) -> String {
    value.to_rfc3339()
}

impl From<&RecoveryOperationRecord> for RecoveryOperationDto {
    fn from(record: &RecoveryOperationRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id.get(),
            kind: operation_kind_str(record.kind).to_string(),
            status: operation_status_str(record.status).to_string(),
            scope_json: record.scope_json.clone(),
            fingerprint: record.fingerprint.clone(),
            target_change_set_id: record.target_change_set_id.map(|id| id.get()),
            redo_of: record.redo_of,
            created_at: timestamp_str(record.created_at),
            started_at: record.started_at.map(timestamp_str),
            finished_at: record.finished_at.map(timestamp_str),
            error_message: record.error_message.clone(),
            file_count: record.file_actions.len(),
            file_actions: record
                .file_actions
                .iter()
                .map(RecoveryFileActionDto::from)
                .collect(),
        }
    }
}

impl From<&RecoveryFileActionRecord> for RecoveryFileActionDto {
    fn from(record: &RecoveryFileActionRecord) -> Self {
        Self {
            path: record.path.clone(),
            action: file_action_kind_str(record.action).to_string(),
            status: file_action_status_str(record.status).to_string(),
            expected_current_hash: record
                .expected_current_hash
                .as_ref()
                .map(|hash| hash.to_string()),
            target_hash: record.target_hash.as_ref().map(|hash| hash.to_string()),
            conflict_reason: record.conflict_reason.clone(),
            applied_at: record.applied_at.map(timestamp_str),
        }
    }
}

impl From<&ConflictInfo> for RecoveryPlanConflictDto {
    fn from(conflict: &ConflictInfo) -> Self {
        Self {
            path: conflict.path.clone(),
            reason: conflict.reason.clone(),
            options: conflict
                .options
                .iter()
                .map(|option| conflict_option_str(*option).to_string())
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use agentundo_recovery::FileActionType;

    use super::*;

    fn sample_file_action() -> RecoveryPlannedFileDto {
        RecoveryPlannedFileDto {
            path: "src/lib.rs".to_string(),
            action: FileActionType::Restore.as_str().to_string(),
            is_idempotent: false,
            has_conflict: true,
            conflict_reason: Some("modified outside AgentUndo".to_string()),
            conflict_options: vec!["keep_current".to_string(), "restore_anyway".to_string()],
            diff_preview: "@@ -1,1 +1,1 @@\n-old\n+new\n".to_string(),
            current_hash: Some("a".repeat(64)),
            target_hash: Some("b".repeat(64)),
            expected_hash: Some("c".repeat(64)),
            target_executable: false,
        }
    }

    #[test]
    fn plan_dto_uses_the_frontend_field_names() {
        let plan = RecoveryPlanDto {
            direction: "undo".to_string(),
            is_redo: false,
            project_id: 7,
            requested_scope: RecoveryScopeDto {
                kind: "project".to_string(),
                value: None,
            },
            resolved_scope: RecoveryScopeDto {
                kind: "changeSet".to_string(),
                value: Some("12".to_string()),
            },
            change_set_ids: vec![12],
            summary: "undo plan: 1 change set(s)".to_string(),
            fingerprint: "sha256:abc".to_string(),
            files: vec![sample_file_action()],
            conflicts: vec![RecoveryPlanConflictDto {
                path: "src/lib.rs".to_string(),
                reason: "modified outside AgentUndo".to_string(),
                options: vec!["keep_current".to_string(), "restore_anyway".to_string()],
            }],
            actionable_count: 1,
            idempotent_count: 0,
        };

        let json = serde_json::to_value(&plan).expect("serialises");

        assert_eq!(json["direction"], "undo");
        assert_eq!(json["isRedo"], false);
        assert_eq!(json["projectId"], 7);
        assert_eq!(json["requestedScope"]["kind"], "project");
        assert_eq!(json["resolvedScope"]["kind"], "changeSet");
        assert_eq!(json["changeSetIds"], serde_json::json!([12]));
        assert_eq!(json["fingerprint"], "sha256:abc");
        assert_eq!(json["actionableCount"], 1);
        assert_eq!(json["idempotentCount"], 0);
        assert_eq!(json["files"][0]["path"], "src/lib.rs");
        assert_eq!(json["files"][0]["isIdempotent"], false);
        assert_eq!(json["files"][0]["hasConflict"], true);
        assert_eq!(json["files"][0]["conflictOptions"][0], "keep_current");
        assert_eq!(
            json["files"][0]["diffPreview"],
            "@@ -1,1 +1,1 @@\n-old\n+new\n"
        );
        assert_eq!(json["files"][0]["targetExecutable"], false);
        assert_eq!(json["conflicts"][0]["options"][1], "restore_anyway");
        assert!(json.get("requested_scope").is_none());
        assert!(json["files"][0].get("is_idempotent").is_none());
    }

    #[test]
    fn status_dto_uses_the_frontend_field_names() {
        let status = RecoveryStatusDto {
            project_id: 7,
            planned: 1,
            applying: 0,
            applied: 2,
            failed: 0,
            rolled_back: 0,
            total: 3,
            latest: None,
            lock_held: false,
            latest_change_set_id: Some(5),
        };

        let json = serde_json::to_value(&status).expect("serialises");

        assert_eq!(json["projectId"], 7);
        assert_eq!(json["rolledBack"], 0);
        assert_eq!(json["latestChangeSetId"], 5);
        assert_eq!(json["lockHeld"], false);
        assert!(json.get("project_id").is_none());
        assert!(json.get("latest_change_set_id").is_none());
    }

    #[test]
    fn apply_outcome_uses_the_frontend_field_names() {
        let mut file_results = BTreeMap::new();
        file_results.insert("src/lib.rs".to_string(), "applied".to_string());
        let mut safety_snapshots = BTreeMap::new();
        safety_snapshots.insert("src/lib.rs".to_string(), "d".repeat(64));

        let outcome = RecoveryApplyOutcomeDto {
            result: "applied".to_string(),
            operation_id: Some(42),
            message: "undo applied 1 file action(s)".to_string(),
            file_results,
            conflicts: Vec::new(),
            safety_snapshots,
            safety_snapshot_count: 1,
        };

        let json = serde_json::to_value(&outcome).expect("serialises");

        assert_eq!(json["operationId"], 42);
        assert_eq!(json["fileResults"]["src/lib.rs"], "applied");
        assert_eq!(json["safetySnapshotCount"], 1);
        assert!(json.get("operation_id").is_none());
    }

    #[test]
    fn session_and_operation_dtos_use_the_frontend_field_names() {
        let session = RecoverySessionDto {
            id: 3,
            agent: Some("codex".to_string()),
            change_set_count: 2,
            latest_change_at: "1970-01-01T00:00:01.000Z".to_string(),
        };
        let json = serde_json::to_value(&session).expect("serialises");
        assert_eq!(json["changeSetCount"], 2);
        assert_eq!(json["latestChangeAt"], "1970-01-01T00:00:01.000Z");
        assert!(json.get("change_set_count").is_none());

        let operation = RecoveryOperationDto {
            id: 1,
            project_id: 7,
            kind: "undo".to_string(),
            status: "applied".to_string(),
            scope_json: "{\"kind\":\"agent\",\"name\":\"codex\"}".to_string(),
            fingerprint: "sha256:abc".to_string(),
            target_change_set_id: Some(2),
            redo_of: None,
            created_at: "1970-01-01T00:00:01.000Z".to_string(),
            started_at: None,
            finished_at: Some("1970-01-01T00:00:02.000Z".to_string()),
            error_message: None,
            file_count: 1,
            file_actions: vec![RecoveryFileActionDto {
                path: "src/lib.rs".to_string(),
                action: "restore".to_string(),
                status: "applied".to_string(),
                expected_current_hash: None,
                target_hash: None,
                conflict_reason: None,
                applied_at: None,
            }],
        };
        let json = serde_json::to_value(&operation).expect("serialises");
        assert_eq!(json["projectId"], 7);
        assert_eq!(json["scopeJson"], "{\"kind\":\"agent\",\"name\":\"codex\"}");
        assert_eq!(json["targetChangeSetId"], 2);
        assert_eq!(json["fileCount"], 1);
        assert_eq!(json["fileActions"][0]["path"], "src/lib.rs");
        assert_eq!(json["finishedAt"], "1970-01-01T00:00:02.000Z");
    }

    #[test]
    fn scope_requests_map_onto_engine_selections() {
        let agent = requested_scope(&RecoveryScopeRequestDto {
            kind: "agent".to_string(),
            value: Some(RecoveryScopeValueDto::Text("codex".to_string())),
        })
        .expect("agent scope");
        assert_eq!(
            agent,
            RequestedScope::Selection(Selection::Agent {
                name: "codex".to_string()
            })
        );

        let session = requested_scope(&RecoveryScopeRequestDto {
            kind: "session".to_string(),
            value: Some(RecoveryScopeValueDto::Number(9)),
        })
        .expect("session scope");
        assert_eq!(
            session,
            RequestedScope::Selection(Selection::Session { id: 9 })
        );

        let text_session = requested_scope(&RecoveryScopeRequestDto {
            kind: "session".to_string(),
            value: Some(RecoveryScopeValueDto::Text(" 11 ".to_string())),
        })
        .expect("numeric text scope");
        assert_eq!(
            text_session,
            RequestedScope::Selection(Selection::Session { id: 11 })
        );

        let file = requested_scope(&RecoveryScopeRequestDto {
            kind: "file".to_string(),
            value: Some(RecoveryScopeValueDto::Text(" src/lib.rs ".to_string())),
        })
        .expect("file scope");
        assert_eq!(
            file,
            RequestedScope::Selection(Selection::File {
                path: "src/lib.rs".to_string()
            })
        );

        assert_eq!(
            requested_scope(&RecoveryScopeRequestDto {
                kind: "project".to_string(),
                value: None,
            })
            .expect("project scope"),
            RequestedScope::Project
        );
    }

    #[test]
    fn invalid_scope_requests_are_rejected() {
        for scope in [
            RecoveryScopeRequestDto {
                kind: "unknown".to_string(),
                value: None,
            },
            RecoveryScopeRequestDto {
                kind: "agent".to_string(),
                value: None,
            },
            RecoveryScopeRequestDto {
                kind: "agent".to_string(),
                value: Some(RecoveryScopeValueDto::Text("   ".to_string())),
            },
            RecoveryScopeRequestDto {
                kind: "session".to_string(),
                value: Some(RecoveryScopeValueDto::Text("not-a-number".to_string())),
            },
            RecoveryScopeRequestDto {
                kind: "operation".to_string(),
                value: Some(RecoveryScopeValueDto::Number(0)),
            },
        ] {
            assert!(
                requested_scope(&scope).is_err(),
                "scope {scope:?} should be rejected"
            );
        }
    }

    #[test]
    fn scope_values_deserialize_from_text_and_numbers() {
        let number: RecoveryScopeValueDto = serde_json::from_str("42").expect("number value");
        assert_eq!(number, RecoveryScopeValueDto::Number(42));

        let text: RecoveryScopeValueDto = serde_json::from_str("\"codex\"").expect("text value");
        assert_eq!(text, RecoveryScopeValueDto::Text("codex".to_string()));

        let request: RecoveryPlanRequestDto = serde_json::from_str(
            "{\"direction\":\"undo\",\"scope\":{\"kind\":\"session\",\"value\":3}}",
        )
        .expect("request deserialises");
        assert_eq!(request.direction, RecoveryDirection::Undo);
        assert_eq!(request.scope.kind, "session");
    }

    #[test]
    fn apply_requires_explicit_confirmation() {
        // Confirmation is checked before any storage access, so this guard does
        // not need a database to prove that applying is gated.
        assert!(!ensure_confirmed(false).expect_err("unconfirmed").is_empty());
        assert!(ensure_confirmed(true).is_ok());
    }

    #[test]
    fn direction_and_status_strings_match_the_frontend_vocabulary() {
        assert_eq!(direction_str(RecoveryDirection::Undo), "undo");
        assert_eq!(direction_str(RecoveryDirection::Redo), "redo");
        assert_eq!(
            operation_status_str(RecoveryOperationStatus::RolledBack),
            "rolled_back"
        );
        assert_eq!(
            file_action_status_str(RecoveryFileActionStatus::Skipped),
            "skipped"
        );
        assert_eq!(
            conflict_option_str(ConflictOption::RestoreAnyway),
            "restore_anyway"
        );
    }
}
