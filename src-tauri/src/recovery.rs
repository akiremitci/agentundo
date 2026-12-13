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

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use agentundo_core::path::{normalize_relative, to_portable_string};
use agentundo_core::{Project, ProjectId, ProjectRepository, SessionId, Timestamp};
use agentundo_recovery::{
    ApplyOptions, ApplyOutcome, ApplyResult, ConflictInfo, ConflictOption, PlanOptions,
    RecoveryEngine, Selection, UndoPlan,
};
use agentundo_storage::hierarchy::{
    HierarchyFilter, HierarchyLevel, HierarchyNode, HierarchyParent,
};
use agentundo_storage::project_lock::{
    inspect as inspect_project_lock, LockHolderInfo, LockLiveness,
};
use agentundo_storage::{
    RecoveryFileActionKind, RecoveryFileActionRecord, RecoveryFileActionStatus,
    RecoveryOperationKind, RecoveryOperationRecord, RecoveryOperationStatus, Storage,
};
use serde::{Deserialize, Serialize};
use tauri::Manager;

use crate::monitor::Monitor;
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
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryScopeRequestDto {
    /// `project`, `agent`, `session`, `session_tree`, `task`, `file` or
    /// `operation`.
    ///
    /// `session_tree` and `task` are the snake_case tags of
    /// [`Selection::SessionTree`] and [`Selection::Task`], so the wire vocabulary
    /// stays identical to the JSON the engine journals.
    pub kind: String,
    /// Scope value: an agent name, a task reference, a session/operation id or a
    /// file path.
    #[serde(default)]
    pub value: Option<RecoveryScopeValueDto>,
    /// Optional narrowing of a model scope to one agent.
    #[serde(default)]
    pub agent_id: Option<u64>,
    /// Optional narrowing of a model scope to one tool key.
    #[serde(default)]
    pub tool: Option<String>,
    /// Optional narrowing of a model scope to one router.
    #[serde(default)]
    pub router: Option<String>,
    /// Whether a model scope selects only records without a router.
    #[serde(default)]
    pub router_unset: bool,
    /// Change set a `file_change` scope narrows to.
    #[serde(default)]
    pub change_set_id: Option<u64>,
    /// Entries of a `multiple` scope.
    #[serde(default)]
    pub selections: Vec<RecoveryScopeRequestDto>,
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
    /// Explicit hunk selection per project-relative path.
    #[serde(default)]
    pub hunk_selections: Vec<RecoveryHunkSelectionDto>,
}

/// Hunk indices selected for one file of a plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryHunkSelectionDto {
    /// Project-relative portable path.
    pub path: String,
    /// Zero-based hunk indices selected by the user.
    pub indices: Vec<u32>,
}

/// Resolution the user picked for one conflicted file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryConflictResolutionKind {
    /// Keep the content that is currently on disk and skip this file.
    KeepCurrent,
    /// Overwrite the file after storing a safety snapshot.
    RestoreAnyway,
    /// Refuse the whole plan; nothing is written.
    Abort,
}

impl From<RecoveryConflictResolutionKind> for ConflictOption {
    fn from(kind: RecoveryConflictResolutionKind) -> Self {
        match kind {
            RecoveryConflictResolutionKind::KeepCurrent => Self::KeepCurrent,
            RecoveryConflictResolutionKind::RestoreAnyway => Self::RestoreAnyway,
            RecoveryConflictResolutionKind::Abort => Self::Abort,
        }
    }
}

/// Per-file conflict resolution carried by an apply request.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryConflictResolutionDto {
    /// Project-relative path this resolution applies to.
    pub path: String,
    /// Resolution chosen for the path.
    pub resolution: RecoveryConflictResolutionKind,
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
    ///
    /// Kept for backward compatibility with callers that predate per-file
    /// resolutions; an explicit entry in `resolutions` always wins.
    #[serde(default)]
    pub allow_restore_anyway: bool,
    /// Fingerprint of the plan the user previewed.
    ///
    /// A mismatch makes the engine refuse the apply with
    /// [`ApplyResult::Conflict`] before anything is written. The desktop UI
    /// always sends the fingerprint of the plan it is showing.
    #[serde(default)]
    pub fingerprint: Option<String>,
    /// Per-file conflict resolutions keyed by project-relative path.
    #[serde(default)]
    pub resolutions: Vec<RecoveryConflictResolutionDto>,
    /// Hunk selection the previewed plan used.
    ///
    /// Apply rebuilds the plan from the same selection, so the fingerprint it
    /// verifies describes exactly what the user reviewed. Omitting it would
    /// silently widen a partial preview to the whole file.
    #[serde(default)]
    pub hunk_selections: Vec<RecoveryHunkSelectionDto>,
    /// Explicit user confirmation; applying is refused while this is `false`.
    #[serde(default)]
    pub confirm: bool,
}

/// Scope echoed back to the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryScopeDto {
    /// `project`, `agent`, `session`, `session_tree`, `task`, `file`,
    /// `operation` or `changeSet`.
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
    /// Permission bits the apply step will give the restored file.
    ///
    /// The bits are the recorded permissions masked to `0o7777`. `null` marks a
    /// legacy change whose bits were never recorded: the apply step then keeps
    /// the current bits of an existing file and falls back to a private default
    /// (`0600` for a file, `0700` for a directory) when the file is absent.
    pub target_mode: Option<u32>,
    /// Per-hunk view when the file can be restored at hunk level.
    pub merge: Option<RecoveryHunkMergeDto>,
}

/// Per-hunk view of a planned file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryHunkMergeDto {
    /// Snapshot hash of the recorded state the file was expected to be in.
    pub expected_snapshot: String,
    /// Snapshot hash of the recorded target state.
    pub target_snapshot: String,
    /// Every recorded hunk with its safety and selection state.
    pub hunks: Vec<RecoveryHunkDto>,
}

/// One recorded hunk of a hunk level restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryHunkDto {
    /// Zero-based index in the recorded diff.
    pub index: u32,
    /// Unified header of this hunk.
    pub header: String,
    /// Unified diff body of this hunk only.
    pub diff: String,
    /// Whether the previewed plan restores this hunk.
    pub selected: bool,
    /// Whether the hunk can be restored without guessing.
    pub safe: bool,
    /// Why the hunk cannot be selected; `null` when it is safe.
    pub reason: Option<String>,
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

/// Liveness of the process recorded by a project lock.
///
/// Mirrors [`LockLiveness`] so the frontend receives a stable, snake_case
/// vocabulary instead of depending on the storage crate's enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LockLivenessDto {
    /// The recorded process exists.
    Alive,
    /// The recorded process provably no longer exists.
    Dead,
    /// The liveness probe could not decide.
    Unknown,
}

impl From<LockLiveness> for LockLivenessDto {
    fn from(liveness: LockLiveness) -> Self {
        match liveness {
            LockLiveness::Alive => Self::Alive,
            LockLiveness::Dead => Self::Dead,
            LockLiveness::Unknown => Self::Unknown,
        }
    }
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
    /// Whether a cross-process project lock is currently present.
    ///
    /// A lock file whose content cannot be parsed counts as held: an
    /// unattributable lock is still a lock, and hiding it would invite a second
    /// writer.
    pub lock_held: bool,
    /// Pid recorded by the lock holder, when the lock is attributable.
    pub lock_holder_pid: Option<u32>,
    /// Age of the lock in milliseconds, when the lock is attributable.
    pub lock_holder_age_ms: Option<u64>,
    /// Whether the recorded pid is this very process, when attributable.
    pub lock_holder_owns_process: Option<bool>,
    /// Liveness of the recorded lock owner, when the lock is attributable.
    pub lock_holder_liveness: Option<LockLivenessDto>,
    /// Whether the next lock acquisition would take this lock over as stale.
    ///
    /// Computed with exactly the rule the acquisition path applies, so a
    /// `true` here means the lock will not block the next recovery run.
    pub lock_stale: bool,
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

/// Parent node whose children the tracking tree loads.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryTreeRequestDto {
    /// Parent level: omitted for the tool level, then `tool`, `agent`, `model`,
    /// `segment`. Change set leaves have no children.
    #[serde(default)]
    pub level: Option<String>,
    /// Effective tool key of the parent.
    #[serde(default)]
    pub tool: Option<String>,
    /// Effective tool instance key of the parent.
    #[serde(default)]
    pub instance: Option<String>,
    /// Effective agent id of the parent.
    #[serde(default)]
    pub agent_id: Option<i64>,
    /// Effective provider of the parent.
    #[serde(default)]
    pub provider: Option<String>,
    /// Effective model of the parent.
    #[serde(default)]
    pub model: Option<String>,
    /// Effective router of the parent.
    #[serde(default)]
    pub router: Option<String>,
    /// Execution segment id of the parent.
    #[serde(default)]
    pub segment_id: Option<i64>,
    /// Only change sets of one tool key; `unknown` selects unreported tools.
    #[serde(default)]
    pub filter_tool: Option<String>,
    /// Only change sets of one agent name; `unknown` selects unreported agents.
    #[serde(default)]
    pub filter_agent: Option<String>,
    /// Only change sets of one provider; `unknown` selects unreported ones.
    #[serde(default)]
    pub filter_provider: Option<String>,
    /// Only change sets of one model; `unknown` selects unreported ones.
    #[serde(default)]
    pub filter_model: Option<String>,
    /// Only change sets of one router; `unknown` selects unreported ones.
    #[serde(default)]
    pub filter_router: Option<String>,
    /// Case-insensitive search over file paths and identity labels.
    #[serde(default)]
    pub search: Option<String>,
    /// Inclusive lower bound of the change set time, in milliseconds.
    #[serde(default)]
    pub from_ms: Option<i64>,
    /// Inclusive upper bound of the change set time, in milliseconds.
    #[serde(default)]
    pub to_ms: Option<i64>,
    /// Page start.
    #[serde(default)]
    pub offset: usize,
    /// Page size; `0` uses the default.
    #[serde(default)]
    pub limit: usize,
}

/// One aggregated node of the tracking tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryTreeNodeDto {
    /// Stable key inside the project.
    pub key: String,
    /// `tool`, `agent`, `model`, `segment` or `change_set`.
    pub level: String,
    /// Display label.
    pub label: String,
    /// Effective tool key.
    pub tool: Option<String>,
    /// Effective tool display name.
    pub tool_display: Option<String>,
    /// Effective tool instance key.
    pub instance: Option<String>,
    /// Effective agent id.
    pub agent_id: Option<i64>,
    /// Effective agent name.
    pub agent_name: Option<String>,
    /// Effective agent kind.
    pub agent_kind: Option<String>,
    /// Parent agent id.
    pub parent_agent_id: Option<i64>,
    /// Effective provider.
    pub provider: Option<String>,
    /// Effective model.
    pub model: Option<String>,
    /// Effective router.
    pub router: Option<String>,
    /// Execution segment id.
    pub segment_id: Option<i64>,
    /// Segment ordinal inside its session.
    pub ordinal: Option<u32>,
    /// Session id of a leaf.
    pub session_id: Option<i64>,
    /// Task reference of a leaf's session.
    pub task_ref: Option<String>,
    /// Change set id of a leaf.
    pub change_set_id: Option<i64>,
    /// Distinct sessions behind the node.
    pub session_count: u64,
    /// Distinct segments behind the node.
    pub segment_count: u64,
    /// Distinct operations behind the node.
    pub operation_count: u64,
    /// Change sets behind the node.
    pub change_set_count: u64,
    /// File changes behind the node.
    pub file_count: u64,
    /// Recorded insertions.
    pub insertions: u64,
    /// Recorded deletions.
    pub deletions: u64,
    /// Whether every file change carries line counts.
    pub line_stats_complete: bool,
    /// Earliest activity, in milliseconds.
    pub first_at: Option<i64>,
    /// Newest activity, in milliseconds.
    pub last_at: Option<i64>,
    /// Whether an undo can target this change set.
    pub undoable: bool,
    /// Whether a redo can target this change set.
    pub redoable: bool,
    /// Whether the newest undo moved only some recorded hunks.
    pub partially_undone: bool,
    /// Whether the identity was never reported by the tool.
    pub unknown_attribution: bool,
}

/// One page of tracking tree children.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryTreePageDto {
    /// Nodes of the requested level, newest activity first.
    pub nodes: Vec<RecoveryTreeNodeDto>,
    /// Total nodes of this level matching the query.
    pub total: u64,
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

/// Loads one level of the hierarchical tracking tree.
///
/// A level is loaded only when it is expanded, and change set leaves are
/// paginated, so a large history is never read as one tree. Every value is a
/// stored identity; unknown identities stay in their own group.
#[tauri::command]
pub async fn recovery_tree(
    state: tauri::State<'_, AppState>,
    project_id: i64,
    request: RecoveryTreeRequestDto,
) -> Result<RecoveryTreePageDto, String> {
    let storage = state.storage()?.clone();
    blocking(move || tree_for(&storage, project_id, &request)).await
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
    monitor: tauri::State<'_, Monitor>,
    app: tauri::AppHandle,
    project_id: i64,
    request: RecoveryApplyRequestDto,
) -> Result<RecoveryApplyOutcomeDto, String> {
    let storage = state.storage()?.clone();
    let monitor = monitor.inner().clone();
    // The watcher must not mistake the application's own writes for external
    // changes. Suppress it while the apply runs and for a short tail after it,
    // because filesystem events can arrive slightly late.
    monitor.suppress_for(Duration::from_secs(5));
    // A quit requested while this runs is deferred until the apply finished,
    // so an undo/redo is never cut in half. The guard releases the claim even
    // if this future is dropped, so a pending quit can never be lost.
    app.state::<crate::desktop::DesktopState>().begin_recovery();
    let guard = ApplyGuard(app.clone());
    let outcome = blocking(move || apply_for(&storage, project_id, &request)).await;
    monitor.suppress_for(Duration::from_secs(3));
    drop(guard);
    outcome
}

/// Releases the running-apply claim and finishes a deferred exit.
struct ApplyGuard(tauri::AppHandle);

impl Drop for ApplyGuard {
    fn drop(&mut self) {
        let app = &self.0;
        app.state::<crate::desktop::DesktopState>()
            .finish_recovery(app);
    }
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

fn tree_for(
    storage: &Storage,
    project_id: i64,
    request: &RecoveryTreeRequestDto,
) -> Result<RecoveryTreePageDto, String> {
    let project = load_project(storage, project_id)?;
    let level = match request.level.as_deref() {
        None => None,
        Some("tool") => Some(HierarchyLevel::Tools),
        Some("agent") => Some(HierarchyLevel::Agents),
        Some("model") => Some(HierarchyLevel::Models),
        Some("segment") => Some(HierarchyLevel::Segments),
        Some("change_set") => Some(HierarchyLevel::ChangeSets),
        Some(other) => {
            return Err(format!(
                "unknown tree level {other:?}; expected tool, agent, model, segment or change_set"
            ))
        }
    };
    let parent = HierarchyParent {
        level,
        tool: request.tool.clone(),
        instance: request.instance.clone(),
        agent_id: request.agent_id,
        provider: request.provider.clone(),
        model: request.model.clone(),
        router: request.router.clone(),
        segment_id: request.segment_id,
    };
    let clean = |value: Option<&String>| {
        value
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let filter = HierarchyFilter {
        tool: clean(request.filter_tool.as_ref()),
        agent: clean(request.filter_agent.as_ref()),
        provider: clean(request.filter_provider.as_ref()),
        model: clean(request.filter_model.as_ref()),
        router: clean(request.filter_router.as_ref()),
        search: request
            .search
            .clone()
            .filter(|text| !text.trim().is_empty()),
        from_ms: request.from_ms,
        to_ms: request.to_ms,
    };
    let limit = match request.limit {
        0 => 50,
        limit => limit.min(200),
    };
    let page = storage
        .hierarchy()
        .children(project.id, &parent, &filter, request.offset, limit)
        .map_err(|error| format!("cannot load the tracking tree: {error}"))?;
    Ok(RecoveryTreePageDto {
        total: page.total,
        nodes: page.nodes.iter().map(tree_node_dto).collect(),
    })
}

fn tree_node_dto(node: &HierarchyNode) -> RecoveryTreeNodeDto {
    RecoveryTreeNodeDto {
        key: node.key.clone(),
        level: node.level.as_str().to_string(),
        label: node.label.clone(),
        tool: node.tool.clone(),
        tool_display: node.tool_display.clone(),
        instance: node.instance.clone(),
        agent_id: node.agent_id,
        agent_name: node.agent_name.clone(),
        agent_kind: node.agent_kind.clone(),
        parent_agent_id: node.parent_agent_id,
        provider: node.provider.clone(),
        model: node.model.clone(),
        router: node.router.clone(),
        segment_id: node.segment_id,
        ordinal: node.ordinal,
        session_id: node.session_id,
        task_ref: node.task_ref.clone(),
        change_set_id: node.change_set_id,
        session_count: node.session_count,
        segment_count: node.segment_count,
        operation_count: node.operation_count,
        change_set_count: node.change_set_count,
        file_count: node.file_count,
        insertions: node.insertions,
        deletions: node.deletions,
        line_stats_complete: node.line_stats_complete,
        first_at: node.first_at,
        last_at: node.last_at,
        undoable: node.undoable,
        redoable: node.redoable,
        partially_undone: node.partially_undone,
        unknown_attribution: node.unknown_attribution,
    }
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
    let lock = lock_snapshot(&project.root);

    Ok(RecoveryStatusDto {
        project_id: project.id.get(),
        planned: summary.planned,
        applying: summary.applying,
        applied: summary.applied,
        failed: summary.failed,
        rolled_back: summary.rolled_back,
        total: summary.total(),
        latest: summary.latest.as_ref().map(RecoveryOperationDto::from),
        lock_held: lock.is_held(),
        lock_holder_pid: lock.holder.as_ref().map(|holder| holder.pid),
        lock_holder_age_ms: lock
            .holder
            .as_ref()
            .map(|holder| u64::try_from(holder.age.as_millis()).unwrap_or(u64::MAX)),
        lock_holder_owns_process: lock
            .holder
            .as_ref()
            .map(|holder| holder.owns_lock_by_this_process),
        lock_holder_liveness: lock
            .holder
            .as_ref()
            .map(|holder| LockLivenessDto::from(holder.liveness)),
        // An unattributable lock cannot be proven stale, so it is reported as
        // not stale and stays visible as "held, owner unknown".
        lock_stale: lock.holder.as_ref().is_some_and(|holder| holder.stale),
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
    let options = plan_options(&request.hunk_selections)?;
    let plan = build_plan_with(
        &engine,
        request.direction,
        &selection,
        &project.root,
        &options,
    )?;

    Ok(plan_dto(request.direction, &request.scope, &plan))
}

/// Converts the request hunk selections into engine plan options.
///
/// A path is normalized exactly like the engine normalizes plan keys, and a
/// duplicate path is rejected: two different selections for one file would make
/// the previewed plan ambiguous.
fn plan_options(selections: &[RecoveryHunkSelectionDto]) -> Result<PlanOptions, String> {
    let mut options = PlanOptions::default();
    for selection in selections {
        let key = normalize_conflict_key(&selection.path).map_err(|error| {
            format!(
                "hunk selection path {:?} is not a safe project-relative path: {error}",
                selection.path
            )
        })?;
        if key.is_empty() {
            return Err("hunk selection path must not be empty".to_string());
        }
        let mut indices: Vec<usize> = selection
            .indices
            .iter()
            .map(|index| usize::try_from(*index).unwrap_or(usize::MAX))
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if options
            .hunk_selection
            .insert(key.clone(), indices)
            .is_some()
        {
            return Err(format!(
                "hunk selection path {key:?} was provided more than once; send exactly one                  selection per file"
            ));
        }
    }
    Ok(options)
}

fn apply_for(
    storage: &Storage,
    project_id: i64,
    request: &RecoveryApplyRequestDto,
) -> Result<RecoveryApplyOutcomeDto, String> {
    ensure_confirmed(request.confirm)?;
    let overrides = conflict_overrides(&request.resolutions)?;

    let project = load_project(storage, project_id)?;
    let requested_scope = requested_scope(&request.scope)?;
    let selection = resolve_selection(storage, project.id, requested_scope)?;
    let engine = engine(storage)?;
    let options_plan = plan_options(&request.hunk_selections)?;
    let plan = build_plan_with(
        &engine,
        request.direction,
        &selection,
        &project.root,
        &options_plan,
    )?;
    // Every resolution must address an actual conflict of the previewed plan.
    // Without this check a stale or mistyped path would silently fall through to
    // the global `allow_restore_anyway` override and overwrite a file the user
    // meant to keep. The plan is only read here: rejecting at this point
    // prevents any write.
    ensure_resolutions_match_plan(&overrides, &plan)?;
    let options = ApplyOptions {
        allow_restore_anyway: request.allow_restore_anyway,
        overrides,
        expected_fingerprint: request.fingerprint.clone(),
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

/// Converts the per-file resolutions of a request into engine overrides.
///
/// Paths are normalized exactly like the engine normalizes them, so a resolution
/// for `src/./lib.rs` lands on the same key as the plan entry `src/lib.rs`. A
/// path that is not a safe project-relative path, or that appears twice, is
/// rejected instead of silently resolved: two conflicting instructions for one
/// file mean the request is ambiguous.
///
/// Whether the resulting keys address real conflicts of the previewed plan is
/// checked separately by [`ensure_resolutions_match_plan`], because the plan is
/// not known yet at this point.
fn conflict_overrides(
    resolutions: &[RecoveryConflictResolutionDto],
) -> Result<BTreeMap<String, ConflictOption>, String> {
    let mut overrides: BTreeMap<String, ConflictOption> = BTreeMap::new();

    for resolution in resolutions {
        let key = normalize_conflict_key(&resolution.path).map_err(|error| {
            format!(
                "conflict resolution path {:?} is not a safe project-relative path: {error}",
                resolution.path
            )
        })?;
        if key.is_empty() {
            return Err("conflict resolution path must not be empty".to_string());
        }
        if overrides
            .insert(key.clone(), ConflictOption::from(resolution.resolution))
            .is_some()
        {
            return Err(format!(
                "conflict resolution path {key:?} was provided more than once; send exactly one \
                 resolution per file"
            ));
        }
    }

    Ok(overrides)
}

/// Normalizes a project-relative path to the key the engine uses for overrides.
///
/// A leading or trailing space is almost certainly an input slip and would
/// otherwise become part of the key, so it is trimmed before normalizing just
/// like the scope values are.
fn normalize_conflict_key(path: &str) -> Result<String, agentundo_core::CoreError> {
    let normalized = normalize_relative(Path::new(path.trim()))?;
    Ok(to_portable_string(&normalized))
}

/// Rejects resolutions that do not target a conflicted path of the plan.
///
/// The engine resolves a conflict through `overrides[path]`, then
/// `allow_restore_anyway`, then `KeepCurrent`. A resolution whose path does not
/// match any conflict would therefore be ignored and the global override could
/// overwrite a file the user meant to keep. Rejecting the whole request here
/// keeps the decision unambiguous and happens before the engine writes anything.
fn ensure_resolutions_match_plan(
    overrides: &BTreeMap<String, ConflictOption>,
    plan: &UndoPlan,
) -> Result<(), String> {
    if overrides.is_empty() {
        return Ok(());
    }

    // The conflicts are re-normalized so a path the engine rendered slightly
    // differently still matches the key produced from the request.
    let conflicted: BTreeSet<String> = plan
        .conflicts
        .iter()
        .map(|conflict| {
            normalize_conflict_key(&conflict.path)
                .unwrap_or_else(|_| conflict.path.trim().to_string())
        })
        .collect();

    for path in overrides.keys() {
        if !conflicted.contains(path) {
            let expected = if conflicted.is_empty() {
                "none".to_string()
            } else {
                conflicted.iter().cloned().collect::<Vec<_>>().join(", ")
            };
            return Err(format!(
                "resolution for {path:?} is not one of the plan's conflicted paths (expected: \
                 {expected})"
            ));
        }
    }

    Ok(())
}

fn engine(storage: &Storage) -> Result<RecoveryEngine, String> {
    RecoveryEngine::new(storage)
        .map_err(|error| format!("cannot create the recovery engine: {error}"))
}

fn build_plan_with(
    engine: &RecoveryEngine,
    direction: RecoveryDirection,
    selection: &Selection,
    project_root: &Path,
    options: &PlanOptions,
) -> Result<UndoPlan, String> {
    match direction {
        RecoveryDirection::Undo => engine.plan_undo_with(selection, project_root, options),
        RecoveryDirection::Redo => engine.plan_redo_with(selection, project_root, options),
    }
    .map_err(|error| format!("cannot plan the recovery operation: {error}"))
}

/// Loads the registered project and rejects unknown identifiers.
pub(crate) fn load_project(storage: &Storage, project_id: i64) -> Result<Project, String> {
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
        "session_tree" => {
            let id = required_identifier(scope, "session tree")?;
            Ok(RequestedScope::Selection(Selection::SessionTree {
                root_session_id: id,
            }))
        }
        "task" => {
            let task_ref = required_text(scope, "task")?;
            Ok(RequestedScope::Selection(Selection::Task { task_ref }))
        }
        "file" => {
            let path = required_text(scope, "file")?;
            Ok(RequestedScope::Selection(Selection::File { path }))
        }
        "operation" => {
            let id = required_identifier(scope, "operation")?;
            Ok(RequestedScope::Selection(Selection::Operation { id }))
        }
        "change_set" => {
            let id = required_identifier(scope, "change set")?;
            Ok(RequestedScope::Selection(Selection::ChangeSet { id }))
        }
        "tool" => {
            let key = required_text(scope, "tool")?;
            Ok(RequestedScope::Selection(Selection::Tool { key }))
        }
        "tool_instance" => {
            let id = required_identifier(scope, "tool instance")?;
            Ok(RequestedScope::Selection(Selection::ToolInstance { id }))
        }
        "agent_id" => {
            let id = required_identifier(scope, "agent")?;
            Ok(RequestedScope::Selection(Selection::AgentId { id }))
        }
        "agent_subtree" => {
            let id = required_identifier(scope, "agent")?;
            Ok(RequestedScope::Selection(Selection::AgentSubtree { id }))
        }
        "provider" => {
            let name = required_text(scope, "provider")?;
            Ok(RequestedScope::Selection(Selection::Provider { name }))
        }
        "router" => {
            let name = required_text(scope, "router")?;
            Ok(RequestedScope::Selection(Selection::Router { name }))
        }
        "router_unknown" => Ok(RequestedScope::Selection(Selection::RouterUnknown)),
        "model" => {
            let name = required_text(scope, "model")?;
            Ok(RequestedScope::Selection(Selection::Model {
                name,
                agent_id: scope.agent_id,
                tool: scope.tool.clone(),
                router: scope.router.clone(),
                router_unset: scope.router_unset,
            }))
        }
        "execution_segment" => {
            let id = required_identifier(scope, "execution segment")?;
            Ok(RequestedScope::Selection(Selection::ExecutionSegment {
                id,
            }))
        }
        "multiple" => {
            if scope.selections.is_empty() {
                return Err("recovery scope multiple requires at least one selection".to_string());
            }
            let mut selections = Vec::with_capacity(scope.selections.len());
            for entry in &scope.selections {
                match requested_scope(entry)? {
                    RequestedScope::Selection(selection) => selections.push(selection),
                    RequestedScope::Project => {
                        return Err("a multiple scope cannot contain the project scope".to_string())
                    }
                }
            }
            Ok(RequestedScope::Selection(Selection::Multiple {
                selections,
            }))
        }
        "file_change" => {
            let change_set_id = scope
                .change_set_id
                .ok_or_else(|| "recovery scope file_change requires a changeSetId".to_string())?;
            let path = required_text(scope, "file change")?;
            Ok(RequestedScope::Selection(Selection::FileChange {
                change_set_id,
                path,
            }))
        }
        other => Err(format!(
            "unknown recovery scope {other:?}; expected project, agent, agent_id, agent_subtree, \
             session, session_tree, task, file, file_change, operation, tool, tool_instance, \
             provider, router, model or execution_segment"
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

/// Snapshot of the project lock used by the status report.
struct LockSnapshot {
    /// Whether a lock is present, including an unattributable one.
    held: bool,
    /// Parsed holder, when the lock file could be attributed to a process.
    holder: Option<LockHolderInfo>,
}

impl LockSnapshot {
    fn is_held(&self) -> bool {
        self.held
    }
}

/// Inspects the project lock without acquiring it.
///
/// A malformed or unreadable lock file is reported as held with no holder: the
/// lock cannot be attributed, but it still must not be treated as free.
fn lock_snapshot(project_root: &Path) -> LockSnapshot {
    match inspect_project_lock(project_root) {
        Ok(Some(holder)) => LockSnapshot {
            held: true,
            holder: Some(holder),
        },
        Ok(None) => LockSnapshot {
            held: false,
            holder: None,
        },
        Err(_) => LockSnapshot {
            held: true,
            holder: None,
        },
    }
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
            target_mode: action.target_mode,
            merge: action.merge.as_ref().map(|merge| RecoveryHunkMergeDto {
                expected_snapshot: merge.expected_snapshot.clone(),
                target_snapshot: merge.target_snapshot.clone(),
                hunks: merge
                    .hunks
                    .iter()
                    .map(|hunk| RecoveryHunkDto {
                        index: hunk.index,
                        header: hunk.header.clone(),
                        diff: hunk.diff.clone(),
                        selected: hunk.selected,
                        safe: hunk.safe,
                        reason: hunk.reason.clone(),
                    })
                    .collect(),
            }),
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
        Selection::SessionTree { root_session_id } => RecoveryScopeDto {
            kind: "session_tree".to_string(),
            value: Some(root_session_id.to_string()),
        },
        Selection::Task { task_ref } => RecoveryScopeDto {
            kind: "task".to_string(),
            value: Some(task_ref.clone()),
        },
        // The newer identity scopes are reported by their stable kind; the
        // exact selection is preserved in the journal's `scope_json`.
        other => RecoveryScopeDto {
            kind: other.kind().to_string(),
            value: None,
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
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use agentundo_core::{ChangeSet, FileChange, FileState, SnapshotStore};
    use agentundo_recovery::FileActionType;
    use agentundo_storage::DataPaths;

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
            target_mode: Some(0o644),
            merge: None,
        }
    }

    fn legacy_file_action() -> RecoveryPlannedFileDto {
        RecoveryPlannedFileDto {
            path: "docs/legacy.md".to_string(),
            target_mode: None,
            ..sample_file_action()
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
            files: vec![sample_file_action(), legacy_file_action()],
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
        // Recorded bits reach the frontend as a number; a legacy record whose
        // bits were never stored is serialized as explicit `null`, so the UI can
        // tell "no recorded mode" from "mode 0000".
        assert_eq!(json["files"][0]["targetMode"], 0o644);
        assert_eq!(json["files"][1]["targetMode"], serde_json::Value::Null);
        // The key is always emitted, even for `null`, so the wire contract
        // stays `targetMode: number | null` and only the value is nullable.
        assert!(json["files"][0].get("targetMode").is_some());
        assert!(json["files"][1].get("targetMode").is_some());
        assert!(json["files"][0].get("target_mode").is_none());
        assert_eq!(json["conflicts"][0]["options"][1], "restore_anyway");
        assert!(json.get("requested_scope").is_none());
        assert!(json["files"][0].get("is_idempotent").is_none());
    }

    #[test]
    fn tracking_scopes_are_parsed_and_echoed() {
        let session_tree = requested_scope(&RecoveryScopeRequestDto {
            kind: "session_tree".to_string(),
            value: Some(RecoveryScopeValueDto::Number(12)),
            ..RecoveryScopeRequestDto::default()
        })
        .expect("session tree scope");
        assert_eq!(
            session_tree,
            RequestedScope::Selection(Selection::SessionTree {
                root_session_id: 12
            })
        );

        let task = requested_scope(&RecoveryScopeRequestDto {
            kind: "task".to_string(),
            value: Some(RecoveryScopeValueDto::Text("  AG-7  ".to_string())),
            ..RecoveryScopeRequestDto::default()
        })
        .expect("task scope");
        assert_eq!(
            task,
            RequestedScope::Selection(Selection::Task {
                task_ref: "AG-7".to_string()
            })
        );

        // The resolved scope echoes the engine's snake_case vocabulary, so the
        // plan panel and the journal use one set of kind names.
        assert_eq!(
            selection_dto(&Selection::SessionTree {
                root_session_id: 12
            }),
            RecoveryScopeDto {
                kind: "session_tree".to_string(),
                value: Some("12".to_string()),
            }
        );
        assert_eq!(
            selection_dto(&Selection::Task {
                task_ref: "AG-7".to_string()
            }),
            RecoveryScopeDto {
                kind: "task".to_string(),
                value: Some("AG-7".to_string()),
            }
        );

        // A scope that cannot be resolved is refused at the boundary instead of
        // reaching the engine with a guessed value.
        let missing_root = requested_scope(&RecoveryScopeRequestDto {
            kind: "session_tree".to_string(),
            value: None,
            ..RecoveryScopeRequestDto::default()
        })
        .expect_err("a session tree needs a root session");
        assert!(
            missing_root.contains("requires an identifier"),
            "{missing_root}"
        );

        let blank_task = requested_scope(&RecoveryScopeRequestDto {
            kind: "task".to_string(),
            value: Some(RecoveryScopeValueDto::Text("   ".to_string())),
            ..RecoveryScopeRequestDto::default()
        })
        .expect_err("a task scope needs a reference");
        assert!(blank_task.contains("must not be empty"), "{blank_task}");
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
            lock_held: true,
            lock_holder_pid: Some(4242),
            lock_holder_age_ms: Some(1_500),
            lock_holder_owns_process: Some(false),
            lock_holder_liveness: Some(LockLivenessDto::Dead),
            lock_stale: true,
            latest_change_set_id: Some(5),
        };

        let json = serde_json::to_value(&status).expect("serialises");

        assert_eq!(json["projectId"], 7);
        assert_eq!(json["rolledBack"], 0);
        assert_eq!(json["latestChangeSetId"], 5);
        assert_eq!(json["lockHeld"], true);
        assert_eq!(json["lockHolderPid"], 4242);
        assert_eq!(json["lockHolderAgeMs"], 1_500);
        assert_eq!(json["lockHolderOwnsProcess"], false);
        assert_eq!(json["lockHolderLiveness"], "dead");
        assert_eq!(json["lockStale"], true);
        assert!(json.get("project_id").is_none());
        assert!(json.get("latest_change_set_id").is_none());
        assert!(json.get("lock_holder_pid").is_none());
        assert!(json.get("lock_holder_liveness").is_none());
        assert!(json.get("lock_stale").is_none());
    }

    #[test]
    fn status_dto_omits_the_lock_holder_when_no_lock_is_attributable() {
        let status = RecoveryStatusDto {
            project_id: 7,
            planned: 0,
            applying: 0,
            applied: 0,
            failed: 0,
            rolled_back: 0,
            total: 0,
            latest: None,
            lock_held: false,
            lock_holder_pid: None,
            lock_holder_age_ms: None,
            lock_holder_owns_process: None,
            lock_holder_liveness: None,
            lock_stale: false,
            latest_change_set_id: None,
        };

        let json = serde_json::to_value(&status).expect("serialises");

        assert_eq!(json["lockHeld"], false);
        assert_eq!(json["lockHolderPid"], serde_json::Value::Null);
        assert_eq!(json["lockHolderAgeMs"], serde_json::Value::Null);
        assert_eq!(json["lockHolderLiveness"], serde_json::Value::Null);
        assert_eq!(json["lockStale"], false);
    }

    #[test]
    fn lock_liveness_dto_uses_snake_case_values() {
        for (liveness, expected) in [
            (LockLivenessDto::Alive, "alive"),
            (LockLivenessDto::Dead, "dead"),
            (LockLivenessDto::Unknown, "unknown"),
        ] {
            assert_eq!(
                serde_json::to_value(liveness).expect("serialises"),
                serde_json::Value::String(expected.to_string())
            );
        }
        assert_eq!(
            LockLivenessDto::from(LockLiveness::Dead),
            LockLivenessDto::Dead
        );
    }

    #[test]
    fn apply_request_accepts_fingerprint_and_per_file_resolutions() {
        let request: RecoveryApplyRequestDto = serde_json::from_str(
            r#"{
                "direction": "undo",
                "scope": {"kind": "project"},
                "confirm": true,
                "allowRestoreAnyway": false,
                "fingerprint": "sha256:abc",
                "resolutions": [
                    {"path": "src/lib.rs", "resolution": "keep_current"},
                    {"path": "docs/readme.md", "resolution": "restore_anyway"},
                    {"path": "notes.txt", "resolution": "abort"}
                ]
            }"#,
        )
        .expect("request deserialises");

        assert_eq!(request.fingerprint.as_deref(), Some("sha256:abc"));
        assert_eq!(request.resolutions.len(), 3);
        assert_eq!(
            request.resolutions[1].resolution,
            RecoveryConflictResolutionKind::RestoreAnyway
        );
        assert_eq!(
            request.resolutions[2].resolution,
            RecoveryConflictResolutionKind::Abort
        );
    }

    #[test]
    fn apply_request_defaults_the_new_fields() {
        // Legacy callers that predate the fingerprint and resolutions contract
        // must still deserialize; the engine then falls back to its old
        // behaviour instead of failing at the IPC boundary.
        let request: RecoveryApplyRequestDto = serde_json::from_str(
            r#"{"direction":"undo","scope":{"kind":"file","value":"src/lib.rs"},"confirm":true}"#,
        )
        .expect("legacy request deserialises");

        assert_eq!(request.fingerprint, None);
        assert!(request.resolutions.is_empty());
        assert!(!request.allow_restore_anyway);
    }

    #[test]
    fn conflict_resolutions_become_normalized_engine_overrides() {
        let overrides = conflict_overrides(&[
            RecoveryConflictResolutionDto {
                path: " src/./lib.rs ".to_string(),
                resolution: RecoveryConflictResolutionKind::KeepCurrent,
            },
            RecoveryConflictResolutionDto {
                path: "docs/readme.md".to_string(),
                resolution: RecoveryConflictResolutionKind::RestoreAnyway,
            },
            RecoveryConflictResolutionDto {
                path: "notes.txt".to_string(),
                resolution: RecoveryConflictResolutionKind::Abort,
            },
        ])
        .expect("resolutions convert");

        assert_eq!(
            overrides.get("src/lib.rs"),
            Some(&ConflictOption::KeepCurrent)
        );
        assert_eq!(
            overrides.get("docs/readme.md"),
            Some(&ConflictOption::RestoreAnyway)
        );
        assert_eq!(overrides.get("notes.txt"), Some(&ConflictOption::Abort));
        assert_eq!(overrides.len(), 3);
    }

    #[test]
    fn duplicate_conflict_resolution_paths_are_rejected() {
        let error = conflict_overrides(&[
            RecoveryConflictResolutionDto {
                path: "src/lib.rs".to_string(),
                resolution: RecoveryConflictResolutionKind::KeepCurrent,
            },
            // Same file after normalization: the request is ambiguous.
            RecoveryConflictResolutionDto {
                path: "./src/lib.rs".to_string(),
                resolution: RecoveryConflictResolutionKind::RestoreAnyway,
            },
        ])
        .expect_err("duplicate paths are rejected");

        assert!(error.contains("src/lib.rs"), "unexpected error: {error}");
        assert!(
            error.contains("more than once"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn unsafe_conflict_resolution_paths_are_rejected() {
        for path in ["", "   ", "../escape.txt", "/absolute.txt"] {
            assert!(
                conflict_overrides(&[RecoveryConflictResolutionDto {
                    path: path.to_string(),
                    resolution: RecoveryConflictResolutionKind::KeepCurrent,
                }])
                .is_err(),
                "path {path:?} should be rejected"
            );
        }

        assert!(conflict_overrides(&[]).expect("no resolutions").is_empty());
    }

    fn plan_with_conflicts(paths: &[&str]) -> UndoPlan {
        let mut plan = UndoPlan::new(Selection::ChangeSet { id: 5 }, 7, false);
        plan.conflicts = paths
            .iter()
            .map(|path| ConflictInfo {
                path: (*path).to_string(),
                reason: "content modified outside AgentUndo".to_string(),
                options: vec![ConflictOption::KeepCurrent, ConflictOption::RestoreAnyway],
            })
            .collect();
        plan
    }

    #[test]
    fn resolution_for_a_path_outside_the_plan_conflicts_is_rejected() {
        let overrides = conflict_overrides(&[
            RecoveryConflictResolutionDto {
                path: "src/Other.rs".to_string(),
                resolution: RecoveryConflictResolutionKind::KeepCurrent,
            },
            RecoveryConflictResolutionDto {
                path: "src/b.rs".to_string(),
                resolution: RecoveryConflictResolutionKind::RestoreAnyway,
            },
        ])
        .expect("resolutions convert");
        let plan = plan_with_conflicts(&["src/b.rs"]);

        // The unmatched entry is rejected before the plan reaches the engine,
        // so `allow_restore_anyway` can never overwrite the file it names.
        let error = ensure_resolutions_match_plan(&overrides, &plan)
            .expect_err("unmatched resolution is rejected");

        assert_eq!(
            error,
            "resolution for \"src/Other.rs\" is not one of the plan's conflicted paths \
             (expected: src/b.rs)"
        );
    }

    #[test]
    fn resolution_paths_are_compared_after_normalization() {
        let overrides = conflict_overrides(&[RecoveryConflictResolutionDto {
            path: " ./src/./b.rs ".to_string(),
            resolution: RecoveryConflictResolutionKind::KeepCurrent,
        }])
        .expect("resolutions convert");
        let plan = plan_with_conflicts(&["src/b.rs"]);

        assert!(ensure_resolutions_match_plan(&overrides, &plan).is_ok());
    }

    #[test]
    fn matching_resolutions_are_passed_to_the_engine() {
        let overrides = conflict_overrides(&[
            RecoveryConflictResolutionDto {
                path: "src/b.rs".to_string(),
                resolution: RecoveryConflictResolutionKind::RestoreAnyway,
            },
            RecoveryConflictResolutionDto {
                path: "src/c.rs".to_string(),
                resolution: RecoveryConflictResolutionKind::KeepCurrent,
            },
        ])
        .expect("resolutions convert");
        let plan = plan_with_conflicts(&["src/b.rs", "src/c.rs"]);

        ensure_resolutions_match_plan(&overrides, &plan).expect("matching resolutions pass");
        assert_eq!(overrides.len(), 2);
        assert_eq!(
            overrides.get("src/b.rs"),
            Some(&ConflictOption::RestoreAnyway)
        );
    }

    #[test]
    fn no_resolutions_still_allows_the_global_restore_override() {
        let overrides = conflict_overrides(&[]).expect("no resolutions");
        let plan = plan_with_conflicts(&["src/b.rs"]);

        // An empty resolution list keeps the legacy `allow_restore_anyway`
        // behaviour: there is no per-file instruction to validate.
        assert!(ensure_resolutions_match_plan(&overrides, &plan).is_ok());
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
            ..RecoveryScopeRequestDto::default()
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
            ..RecoveryScopeRequestDto::default()
        })
        .expect("session scope");
        assert_eq!(
            session,
            RequestedScope::Selection(Selection::Session { id: 9 })
        );

        let text_session = requested_scope(&RecoveryScopeRequestDto {
            kind: "session".to_string(),
            value: Some(RecoveryScopeValueDto::Text(" 11 ".to_string())),
            ..RecoveryScopeRequestDto::default()
        })
        .expect("numeric text scope");
        assert_eq!(
            text_session,
            RequestedScope::Selection(Selection::Session { id: 11 })
        );

        let file = requested_scope(&RecoveryScopeRequestDto {
            kind: "file".to_string(),
            value: Some(RecoveryScopeValueDto::Text(" src/lib.rs ".to_string())),
            ..RecoveryScopeRequestDto::default()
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
                ..RecoveryScopeRequestDto::default()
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
                ..RecoveryScopeRequestDto::default()
            },
            RecoveryScopeRequestDto {
                kind: "agent".to_string(),
                value: None,
                ..RecoveryScopeRequestDto::default()
            },
            RecoveryScopeRequestDto {
                kind: "agent".to_string(),
                value: Some(RecoveryScopeValueDto::Text("   ".to_string())),
                ..RecoveryScopeRequestDto::default()
            },
            RecoveryScopeRequestDto {
                kind: "session".to_string(),
                value: Some(RecoveryScopeValueDto::Text("not-a-number".to_string())),
                ..RecoveryScopeRequestDto::default()
            },
            RecoveryScopeRequestDto {
                kind: "operation".to_string(),
                value: Some(RecoveryScopeValueDto::Number(0)),
                ..RecoveryScopeRequestDto::default()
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
    fn lock_snapshot_treats_a_missing_lock_as_free() {
        // The project root does not have to exist: `ProjectLock::inspect`
        // reports an absent lock file as "not held" instead of failing.
        let root = std::env::temp_dir().join(format!(
            "agentundo-desktop-lock-absent-{}",
            std::process::id()
        ));
        let snapshot = lock_snapshot(&root);

        assert!(!snapshot.is_held());
        assert!(snapshot.holder.is_none());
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

    // --- End-to-end IPC tests -------------------------------------------------
    //
    // The tests below drive the real command implementations (`plan_for` and
    // `apply_for`) against a real SQLite store and a real project directory on
    // disk, so the whole IPC boundary is exercised: scope resolution, plan
    // projection, fingerprint round trip, journal writes and file writes.
    //
    // `tempfile` is not a dev-dependency of this crate and adding one is out of
    // scope, so the fixture owns a uniquely named directory below the platform
    // temp dir and deletes it on drop.

    /// Self-cleaning temporary directory used by the end-to-end tests.
    struct TestRoot {
        /// Directory removed when the fixture is dropped.
        path: PathBuf,
    }

    impl TestRoot {
        /// Creates a fresh, uniquely named directory for one test.
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "agentundo-ipc-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("creates the temporary directory");
            Self { path }
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Real storage plus a real project directory wired like the desktop app.
    struct IpcFixture {
        /// Kept alive so the directory outlives the storage handle.
        _temp: TestRoot,
        /// Registered project root that the commands read and write.
        root: PathBuf,
        /// Storage opened on a real SQLite database in the temp dir.
        storage: Storage,
        /// Identifier of the registered project.
        project_id: i64,
        /// Next change set timestamp, so recorded order is deterministic.
        next_millis: i64,
    }

    impl IpcFixture {
        /// Creates the data directory, the project directory and registers it.
        fn new() -> Self {
            let temp = TestRoot::new("e2e");
            let root = temp.path.join("project");
            fs::create_dir_all(root.join("src")).expect("creates the project directory");
            let paths = DataPaths::from_root(temp.path.join("data")).expect("data paths");
            let storage = Storage::open(paths).expect("opens storage");
            let project = storage.projects().register(&root, None).expect("registers");
            Self {
                _temp: temp,
                root,
                storage,
                project_id: project.id.get(),
                next_millis: 1_000,
            }
        }

        /// Returns the registered project identifier.
        fn project(&self) -> ProjectId {
            ProjectId::new(self.project_id).expect("project id")
        }

        /// Writes a project file, creating parent directories as needed.
        fn write(&self, relative: &str, content: &[u8]) {
            let path = self.root.join(relative);
            fs::create_dir_all(path.parent().expect("parent")).expect("creates parent");
            fs::write(path, content).expect("writes file");
        }

        /// Reads a project file back.
        fn read(&self, relative: &str) -> Vec<u8> {
            fs::read(self.root.join(relative)).expect("reads file")
        }

        /// Sets the permission bits of a project file.
        #[cfg(unix)]
        fn set_mode(&self, relative: &str, mode: u32) {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(self.root.join(relative), fs::Permissions::from_mode(mode))
                .expect("sets permissions");
        }

        /// Returns the permission bits of a project file, masked to `0o7777`.
        #[cfg(unix)]
        fn mode(&self, relative: &str) -> u32 {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(self.root.join(relative))
                .expect("metadata")
                .permissions()
                .mode()
                & 0o7777
        }

        /// Stores the content and builds the recorded state for it.
        ///
        /// `mode` of `None` records a legacy state whose permission bits were
        /// never stored, exactly like a row written before migration 003.
        fn state(&self, content: &[u8], mode: Option<u32>) -> FileState {
            let stored = self
                .storage
                .snapshots()
                .expect("opens the snapshot store")
                .store_bytes(content)
                .expect("stores the snapshot");
            let executable = mode.is_some_and(|mode| mode & 0o111 != 0);
            let state = FileState::new(stored.hash, stored.size, executable);
            match mode {
                Some(mode) => state.with_mode(mode),
                None => state,
            }
        }

        /// Records one change set the way the CLI does: snapshots first, then a
        /// session, an operation and the finalized change set.
        fn record(&mut self, changes: Vec<FileChange>) -> i64 {
            let created_at = Timestamp::from_millis(self.next_millis).expect("timestamp");
            self.next_millis += 1_000;
            let project = self.project();
            let changes_repository = self.storage.changes();
            let session = changes_repository
                .record_session(project, Some("codex"), None, created_at)
                .expect("records the session");
            let operation = changes_repository
                .record_operation(session, "agent", "agent", None, created_at)
                .expect("records the operation");
            let change_set = ChangeSet::new(project, session, operation, created_at, changes)
                .expect("builds the change set");
            changes_repository
                .record_change_set(&change_set)
                .expect("records the change set")
                .get()
        }

        /// Returns the journaled recovery operations, newest first.
        fn journal_operations(&self) -> Vec<RecoveryOperationRecord> {
            self.storage
                .recovery_journal()
                .list_recent_operations(self.project(), 100)
                .expect("lists the recovery operations")
        }

        /// Counts the stored snapshot blobs, so a test can prove no safety
        /// snapshot was taken.
        fn blob_files(&self) -> usize {
            let mut files = Vec::new();
            collect_files(&self.storage.paths().blobs_dir(), &mut files);
            files.len()
        }

        /// Returns every atomic-write temp file left behind in the project.
        fn temp_leftovers(&self) -> Vec<PathBuf> {
            let mut files = Vec::new();
            collect_files(&self.root, &mut files);
            files
                .into_iter()
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(".agentundo-tmp-"))
                })
                .collect()
        }
    }

    /// Collects every regular file below `dir` into `files`.
    fn collect_files(dir: &Path, files: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_files(&path, files);
            } else {
                files.push(path);
            }
        }
    }

    /// Builds a project-scoped plan request.
    fn plan_request(direction: RecoveryDirection) -> RecoveryPlanRequestDto {
        RecoveryPlanRequestDto {
            direction,
            scope: RecoveryScopeRequestDto {
                kind: "project".to_string(),
                value: None,
                ..RecoveryScopeRequestDto::default()
            },
            hunk_selections: Vec::new(),
        }
    }

    /// Builds a project-scoped apply request.
    fn apply_request(
        direction: RecoveryDirection,
        fingerprint: Option<&str>,
        resolutions: &[(&str, RecoveryConflictResolutionKind)],
        confirm: bool,
    ) -> RecoveryApplyRequestDto {
        RecoveryApplyRequestDto {
            direction,
            scope: RecoveryScopeRequestDto {
                kind: "project".to_string(),
                value: None,
                ..RecoveryScopeRequestDto::default()
            },
            allow_restore_anyway: false,
            fingerprint: fingerprint.map(str::to_string),
            resolutions: resolutions
                .iter()
                .map(|(path, resolution)| RecoveryConflictResolutionDto {
                    path: (*path).to_string(),
                    resolution: *resolution,
                })
                .collect(),
            hunk_selections: Vec::new(),
            confirm,
        }
    }

    /// Records `src/a.rs` as `0600` -> `0644` modified and leaves v2 on disk.
    fn undo_fixture() -> IpcFixture {
        let mut fixture = IpcFixture::new();
        fixture.write("src/a.rs", b"version one\n");
        #[cfg(unix)]
        fixture.set_mode("src/a.rs", 0o600);
        let before = fixture.state(b"version one\n", Some(0o600));
        let after = fixture.state(b"version two\n", Some(0o644));
        fixture.record(vec![
            FileChange::modified("src/a.rs", before, after).expect("modified change")
        ]);
        fixture.write("src/a.rs", b"version two\n");
        #[cfg(unix)]
        fixture.set_mode("src/a.rs", 0o644);
        fixture
    }

    #[test]
    fn undo_plan_and_apply_round_trip_through_the_ipc_boundary() {
        let fixture = undo_fixture();

        let plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Undo),
        )
        .expect("plans the undo");

        assert_eq!(plan.direction, "undo");
        assert!(!plan.is_redo);
        assert_eq!(plan.project_id, fixture.project_id);
        assert_eq!(plan.requested_scope.kind, "project");
        assert_eq!(plan.resolved_scope.kind, "changeSet");
        assert_eq!(plan.change_set_ids, vec![1]);
        assert_eq!(plan.files.len(), 1);
        let file = &plan.files[0];
        assert_eq!(file.path, "src/a.rs");
        assert_eq!(file.action, "restore");
        assert_eq!(file.target_mode, Some(0o600));
        assert!(!file.target_executable);
        assert!(file.target_hash.is_some());
        assert!(!file.is_idempotent);
        assert!(plan.conflicts.is_empty());
        assert_eq!(plan.actionable_count, 1);
        assert!(plan.fingerprint.starts_with("sha256:"));

        let outcome = apply_for(
            &fixture.storage,
            fixture.project_id,
            &apply_request(RecoveryDirection::Undo, Some(&plan.fingerprint), &[], true),
        )
        .expect("applies the undo");

        assert_eq!(outcome.result, "applied", "{}", outcome.message);
        assert_eq!(
            outcome.file_results.get("src/a.rs").map(String::as_str),
            Some("applied")
        );
        assert!(outcome.operation_id.is_some());
        assert!(outcome.safety_snapshots.is_empty());
        assert!(outcome.conflicts.is_empty());

        assert_eq!(fixture.read("src/a.rs"), b"version one\n".to_vec());
        #[cfg(unix)]
        assert_eq!(fixture.mode("src/a.rs"), 0o600);
        let leftovers = fixture.temp_leftovers();
        assert!(leftovers.is_empty(), "temp leftovers: {leftovers:?}");

        let operations = fixture.journal_operations();
        assert_eq!(operations.len(), 1);
        assert_eq!(operations[0].kind, RecoveryOperationKind::Undo);
        assert_eq!(operations[0].status, RecoveryOperationStatus::Applied);
        assert_eq!(operations[0].file_actions.len(), 1);
        assert_eq!(operations[0].file_actions[0].path, "src/a.rs");
    }

    #[test]
    fn apply_without_confirmation_is_rejected_and_writes_nothing() {
        let fixture = undo_fixture();
        let plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Undo),
        )
        .expect("plans the undo");
        let blobs = fixture.blob_files();

        let error = apply_for(
            &fixture.storage,
            fixture.project_id,
            &apply_request(RecoveryDirection::Undo, Some(&plan.fingerprint), &[], false),
        )
        .expect_err("an unconfirmed apply is rejected");

        assert!(error.contains("explicit confirmation"), "{error}");
        assert_eq!(fixture.read("src/a.rs"), b"version two\n".to_vec());
        assert!(fixture.journal_operations().is_empty());
        assert_eq!(fixture.blob_files(), blobs);
        assert!(fixture.temp_leftovers().is_empty());
    }

    #[test]
    fn apply_with_a_tampered_fingerprint_is_rejected_and_writes_nothing() {
        let fixture = undo_fixture();
        let blobs = fixture.blob_files();

        let outcome = apply_for(
            &fixture.storage,
            fixture.project_id,
            &apply_request(RecoveryDirection::Undo, Some("sha256:tampered"), &[], true),
        )
        .expect("returns a conflict outcome");

        assert_eq!(outcome.result, "conflict");
        assert!(outcome.operation_id.is_none());
        assert!(
            outcome.message.contains("preview it again"),
            "{}",
            outcome.message
        );
        assert_eq!(fixture.read("src/a.rs"), b"version two\n".to_vec());
        assert!(fixture.journal_operations().is_empty());
        assert_eq!(fixture.blob_files(), blobs);
    }

    #[test]
    fn resolution_outside_the_plan_conflicts_is_rejected_before_any_write() {
        let fixture = undo_fixture();
        let plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Undo),
        )
        .expect("plans the undo");
        // The fixture has no conflict, so `src/other.rs` cannot be one of the
        // plan's conflicted paths.
        assert!(plan.conflicts.is_empty());
        let blobs = fixture.blob_files();

        let error = apply_for(
            &fixture.storage,
            fixture.project_id,
            &apply_request(
                RecoveryDirection::Undo,
                Some(&plan.fingerprint),
                &[("src/other.rs", RecoveryConflictResolutionKind::KeepCurrent)],
                true,
            ),
        )
        .expect_err("a resolution outside the plan is rejected");

        assert_eq!(
            error,
            "resolution for \"src/other.rs\" is not one of the plan's conflicted paths \
             (expected: none)"
        );
        assert_eq!(fixture.read("src/a.rs"), b"version two\n".to_vec());
        assert!(fixture.journal_operations().is_empty());
        assert_eq!(fixture.blob_files(), blobs);
        assert!(fixture.temp_leftovers().is_empty());
    }

    #[test]
    fn one_restore_anyway_resolution_restores_only_that_file() {
        let mut fixture = IpcFixture::new();
        fixture.write("src/a.rs", b"a one\n");
        fixture.write("src/b.rs", b"b one\n");
        #[cfg(unix)]
        {
            fixture.set_mode("src/a.rs", 0o600);
            fixture.set_mode("src/b.rs", 0o600);
        }
        let a_before = fixture.state(b"a one\n", Some(0o600));
        let a_after = fixture.state(b"a two\n", Some(0o644));
        let b_before = fixture.state(b"b one\n", Some(0o600));
        let b_after = fixture.state(b"b two\n", Some(0o644));
        fixture.record(vec![
            FileChange::modified("src/a.rs", a_before, a_after).expect("a modified"),
            FileChange::modified("src/b.rs", b_before, b_after).expect("b modified"),
        ]);
        fixture.write("src/a.rs", b"a two\n");
        fixture.write("src/b.rs", b"b two\n");
        // Both files drift after the recording, so both conflict.
        fixture.write("src/a.rs", b"a tampered\n");
        fixture.write("src/b.rs", b"b tampered\n");

        let plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Undo),
        )
        .expect("plans the undo");
        assert_eq!(plan.conflicts.len(), 2);

        let outcome = apply_for(
            &fixture.storage,
            fixture.project_id,
            &apply_request(
                RecoveryDirection::Undo,
                Some(&plan.fingerprint),
                &[("src/a.rs", RecoveryConflictResolutionKind::RestoreAnyway)],
                true,
            ),
        )
        .expect("applies the resolved undo");

        assert_eq!(outcome.result, "applied", "{}", outcome.message);
        assert_eq!(
            outcome.file_results.get("src/a.rs").map(String::as_str),
            Some("applied")
        );
        assert_eq!(
            outcome.file_results.get("src/b.rs").map(String::as_str),
            Some("skipped")
        );
        // The safety snapshot of the overwritten content is journaled.
        assert_eq!(outcome.safety_snapshot_count, 1);
        assert!(outcome.safety_snapshots.contains_key("src/a.rs"));

        assert_eq!(fixture.read("src/a.rs"), b"a one\n".to_vec());
        // The unrivaled file keeps the content the user chose to keep.
        assert_eq!(fixture.read("src/b.rs"), b"b tampered\n".to_vec());

        // Both files of the plan are journaled: a.rs as applied, b.rs as a
        // conflict, so the history never reports a complete undo of the change
        // set while b.rs still holds the user's content.
        let operations = fixture.journal_operations();
        assert_eq!(operations.len(), 1);
        assert_eq!(operations[0].file_actions.len(), 2);
        let applied = operations[0]
            .file_actions
            .iter()
            .find(|action| action.path == "src/a.rs")
            .expect("applied action");
        assert_eq!(
            applied.status,
            agentundo_storage::RecoveryFileActionStatus::Applied
        );
        let kept = operations[0]
            .file_actions
            .iter()
            .find(|action| action.path == "src/b.rs")
            .expect("kept action");
        assert_eq!(
            kept.status,
            agentundo_storage::RecoveryFileActionStatus::Conflict
        );
        #[cfg(unix)]
        assert_eq!(fixture.mode("src/a.rs"), 0o600);
        assert!(fixture.temp_leftovers().is_empty());
    }

    #[test]
    fn redo_plan_and_apply_round_trip_through_the_ipc_boundary() {
        let fixture = undo_fixture();
        let undo_plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Undo),
        )
        .expect("plans the undo");
        let undo_outcome = apply_for(
            &fixture.storage,
            fixture.project_id,
            &apply_request(
                RecoveryDirection::Undo,
                Some(&undo_plan.fingerprint),
                &[],
                true,
            ),
        )
        .expect("applies the undo");
        assert_eq!(undo_outcome.result, "applied", "{}", undo_outcome.message);
        assert_eq!(fixture.read("src/a.rs"), b"version one\n".to_vec());

        let redo_plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Redo),
        )
        .expect("plans the redo");
        assert_eq!(redo_plan.direction, "redo");
        assert!(redo_plan.is_redo);
        assert_eq!(redo_plan.files.len(), 1);
        assert_eq!(redo_plan.files[0].path, "src/a.rs");
        assert_eq!(redo_plan.files[0].action, "restore");
        assert_eq!(redo_plan.files[0].target_mode, Some(0o644));
        assert!(redo_plan.fingerprint.starts_with("sha256:"));

        let redo_outcome = apply_for(
            &fixture.storage,
            fixture.project_id,
            &apply_request(
                RecoveryDirection::Redo,
                Some(&redo_plan.fingerprint),
                &[],
                true,
            ),
        )
        .expect("applies the redo");

        assert_eq!(redo_outcome.result, "applied");
        assert_eq!(
            redo_outcome
                .file_results
                .get("src/a.rs")
                .map(String::as_str),
            Some("applied")
        );
        assert_eq!(fixture.read("src/a.rs"), b"version two\n".to_vec());
        #[cfg(unix)]
        assert_eq!(fixture.mode("src/a.rs"), 0o644);
        assert!(fixture.temp_leftovers().is_empty());

        let operations = fixture.journal_operations();
        assert_eq!(operations.len(), 2);
        // Newest first: the redo reverts the undo it was planned from.
        assert_eq!(operations[0].kind, RecoveryOperationKind::Redo);
        assert_eq!(operations[1].kind, RecoveryOperationKind::Undo);
        assert_eq!(operations[0].redo_of, Some(operations[1].id));
    }

    #[test]
    fn plan_dto_exposes_idempotent_rows_so_the_ui_can_hide_the_mode() {
        let mut fixture = IpcFixture::new();
        let before = fixture.state(b"same content\n", Some(0o644));
        let after = fixture.state(b"changed content\n", Some(0o644));
        fixture.record(vec![
            FileChange::modified("src/same.rs", before, after).expect("recorded change")
        ]);
        // The file already matches the undo target, so the engine skips it and
        // never applies the recorded mode.
        fixture.write("src/same.rs", b"same content\n");

        let plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Undo),
        )
        .expect("plans the undo");

        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].action, "restore");
        assert!(plan.files[0].is_idempotent);
        assert_eq!(plan.idempotent_count, 1);

        // The row keeps its recorded mode; the explicit idempotent flag is what
        // lets the UI know the bits will not be written.
        let json = serde_json::to_value(&plan).expect("serialises");
        assert_eq!(json["files"][0]["isIdempotent"], true);
        assert!(json["files"][0].get("targetMode").is_some());
        assert_eq!(json["files"][0]["targetMode"], 0o644);
    }

    #[test]
    fn legacy_change_without_recorded_mode_plans_a_null_target_mode() {
        let mut fixture = IpcFixture::new();
        // Both sides are recorded without permission bits, like a row written
        // before migration 003; no raw SQL is needed for that.
        let before = fixture.state(b"legacy before\n", None);
        let after = fixture.state(b"legacy after\n", None);
        assert_eq!(before.recorded_mode(), None);
        assert_eq!(after.recorded_mode(), None);
        fixture.record(vec![
            FileChange::modified("docs/legacy.md", before, after).expect("legacy change")
        ]);
        fixture.write("docs/legacy.md", b"legacy after\n");

        let plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Undo),
        )
        .expect("plans the undo");

        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].path, "docs/legacy.md");
        assert_eq!(plan.files[0].action, "restore");
        assert_eq!(plan.files[0].target_mode, None);
        assert!(!plan.files[0].target_executable);
    }

    #[test]
    fn plan_json_exposes_target_mode_as_number_and_null_with_camel_case_names() {
        let mut fixture = IpcFixture::new();
        let moded_before = fixture.state(b"moded one\n", Some(0o600));
        let moded_after = fixture.state(b"moded two\n", Some(0o644));
        let legacy_before = fixture.state(b"legacy one\n", None);
        let legacy_after = fixture.state(b"legacy two\n", None);
        fixture.record(vec![
            FileChange::modified("src/moded.rs", moded_before, moded_after).expect("moded change"),
            FileChange::modified("docs/legacy.md", legacy_before, legacy_after)
                .expect("legacy change"),
        ]);
        fixture.write("src/moded.rs", b"moded two\n");
        fixture.write("docs/legacy.md", b"legacy two\n");

        let plan = plan_for(
            &fixture.storage,
            fixture.project_id,
            &plan_request(RecoveryDirection::Undo),
        )
        .expect("plans the undo");
        assert_eq!(plan.files.len(), 2);

        let json = serde_json::to_value(&plan).expect("serialises");
        assert_eq!(json["direction"], "undo");
        assert_eq!(json["isRedo"], false);
        assert_eq!(json["projectId"], fixture.project_id);
        assert_eq!(json["requestedScope"]["kind"], "project");
        assert_eq!(json["resolvedScope"]["kind"], "changeSet");
        assert_eq!(json["changeSetIds"], serde_json::json!([1]));
        assert_eq!(json["actionableCount"], 2);
        assert_eq!(json["idempotentCount"], 0);
        assert!(json["fingerprint"].is_string());

        let files = json["files"].as_array().expect("files array");
        let moded = files
            .iter()
            .find(|file| file["path"] == "src/moded.rs")
            .expect("moded file in the plan");
        let legacy = files
            .iter()
            .find(|file| file["path"] == "docs/legacy.md")
            .expect("legacy file in the plan");

        // Recorded bits cross the boundary as a number, legacy bits as an
        // explicit `null` that the UI can distinguish from mode `0000`.
        assert_eq!(moded["targetMode"], serde_json::json!(0o600));
        assert!(legacy["targetMode"].is_null());
        assert!(moded.get("targetMode").is_some());
        assert!(legacy.get("targetMode").is_some());
        assert_eq!(moded["targetExecutable"], false);
        assert!(moded["targetHash"].is_string());
        assert!(moded["expectedHash"].is_string());
        assert!(moded["currentHash"].is_string());
        assert!(moded["diffPreview"].is_string());
        assert!(moded["conflictOptions"].is_array());
        assert_eq!(moded["isIdempotent"], false);
        assert_eq!(moded["hasConflict"], false);
        assert!(moded["conflictReason"].is_null());

        for snake_case in ["target_mode", "target_hash", "is_idempotent"] {
            assert!(
                moded.get(snake_case).is_none(),
                "unexpected snake_case key {snake_case}"
            );
        }
        for snake_case in ["project_id", "change_set_ids", "actionable_count"] {
            assert!(
                json.get(snake_case).is_none(),
                "unexpected snake_case key {snake_case}"
            );
        }
    }
}
