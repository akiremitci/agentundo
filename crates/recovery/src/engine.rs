// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: engine.rs
// Author: Ahmet Kiremitci
// Description: RecoveryEngine — planning, application, crash recovery and history

//! The recovery engine.
//!
//! Planning is read-only: it resolves the selection against the change
//! repository, inspects the files on disk, reads the recorded snapshots and
//! produces an [`UndoPlan`]. Applying journals the plan first, takes the
//! cross-process project lock, re-verifies every file with an exact content
//! hash compare-and-swap and only then touches the filesystem.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use agentundo_core::path::{normalize_relative, to_portable_string};
use agentundo_core::{
    ChangeSet, ChangeSetId, ContentHash, FileState, ProjectId, ProjectRepository, SessionId,
    SnapshotStore,
};
use agentundo_diff::generate_hunks;
use agentundo_storage::{
    NewFileAction, NewRecoveryOperation, ProjectLock, RecoveryFileActionKind,
    RecoveryFileActionStatus, RecoveryOperationKind, RecoveryOperationRecord,
    RecoveryOperationStatus, SqliteChangeRepository, SqliteProjectRepository,
    SqliteRecoveryJournalStore, SqliteSnapshotStore, Storage,
};
use serde::{Deserialize, Serialize};

use crate::apply_result::{ApplyOptions, ApplyOutcome, ApplyResult, FileApplyResult};
use crate::errors::{RecoveryError, RecoveryResult};
use crate::fs_ops::{self, CurrentContent, InspectError};
use crate::selection::Selection;
use crate::undo_plan::{
    ConflictInfo, ConflictOption, FileAction, FileActionType, PlanFingerprint, UndoPlan,
};

/// Maximum number of change sets a single selection may resolve to.
const MAX_SCOPE_CHANGE_SETS: usize = 10_000;
/// Maximum number of journal operations scanned when resolving redo history.
const MAX_HISTORY_OPERATIONS: usize = 10_000;

/// Behavioural configuration of the recovery engine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineConfig {
    /// Reject symlinked ancestors in addition to symlinked leaves while planning.
    ///
    /// A symlinked leaf is never followed, regardless of this setting. Disabling
    /// ancestor detection is not recommended: it weakens the path-traversal
    /// defence even though the canonical-root check still rejects escapes.
    pub detect_symlinks: bool,
    /// Maximum size of a file that planning or applying will read (10 MiB).
    pub max_file_size: u64,
    /// Restore the recorded executable bit after writing a file.
    pub preserve_permissions: bool,
    /// Run crash recovery when [`RecoveryEngine::crash_recover`] is called.
    pub enable_crash_recovery: bool,
    /// Number of context lines rendered in a plan's diff preview.
    pub preview_context_lines: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            detect_symlinks: true,
            max_file_size: 10 * 1024 * 1024,
            preserve_permissions: true,
            enable_crash_recovery: true,
            preview_context_lines: 3,
        }
    }
}

/// Counts of recovery operations per lifecycle state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryStatusSummary {
    /// Project the summary describes.
    pub project_id: ProjectId,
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
    /// Newest operation of the project, when any.
    pub latest: Option<RecoveryOperationRecord>,
}

impl RecoveryStatusSummary {
    /// Total number of operations in the project history.
    pub fn total(&self) -> usize {
        self.planned + self.applying + self.applied + self.failed + self.rolled_back
    }
}

/// Recovery engine bound to one [`Storage`] instance.
pub struct RecoveryEngine {
    journal: SqliteRecoveryJournalStore,
    changes: SqliteChangeRepository,
    snapshots: SqliteSnapshotStore,
    projects: SqliteProjectRepository,
    config: EngineConfig,
}

/// Intermediate target computed from one or more change sets.
struct TargetSpec {
    expected: Option<FileState>,
    target: Option<FileState>,
}

/// A plan entry prepared for application.
struct PlannedFile {
    path: String,
    relative: PathBuf,
    action: FileActionType,
    has_conflict: bool,
    current_hash: Option<ContentHash>,
    target_hash: Option<ContentHash>,
    target_executable: bool,
    is_idempotent: bool,
    target_bytes: Option<Vec<u8>>,
    current_bytes: Option<Vec<u8>>,
    journal_expected: Option<ContentHash>,
}

/// A file change already made by an in-flight apply, kept for rollback.
enum AppliedChange {
    Wrote {
        path: PathBuf,
        previous: Option<(Vec<u8>, bool)>,
    },
    Removed {
        path: PathBuf,
        previous: Vec<u8>,
        executable: bool,
    },
}

impl RecoveryEngine {
    /// Creates an engine backed by `storage`.
    pub fn new(storage: &Storage) -> RecoveryResult<Self> {
        let snapshots = storage.snapshots()?;
        Ok(Self {
            journal: storage.recovery_journal(),
            changes: storage.changes(),
            snapshots,
            projects: storage.projects(),
            config: EngineConfig::default(),
        })
    }

    /// Replaces the configuration and returns the engine.
    pub fn with_config(mut self, config: EngineConfig) -> Self {
        self.config = config;
        self
    }

    /// Returns the active configuration.
    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// Replaces the configuration.
    pub fn set_config(&mut self, config: EngineConfig) {
        self.config = config;
    }

    /// Plans an undo operation without writing anything.
    pub fn plan_undo(
        &self,
        selection: &Selection,
        project_root: &Path,
    ) -> RecoveryResult<UndoPlan> {
        self.build_plan(selection, project_root, false)
    }

    /// Plans a redo operation without writing anything.
    ///
    /// Only change sets that a successfully applied undo operation previously
    /// reverted are redoable. When nothing matches, the returned plan is empty
    /// and its summary explains why.
    pub fn plan_redo(
        &self,
        selection: &Selection,
        project_root: &Path,
    ) -> RecoveryResult<UndoPlan> {
        self.build_plan(selection, project_root, true)
    }

    /// Applies an undo plan.
    ///
    /// Every planned file is re-verified against its planned current hash before
    /// the journal is opened. A stale plan therefore returns
    /// [`ApplyResult::Conflict`] without writing any file or journal row.
    pub fn apply_undo(
        &self,
        plan: &UndoPlan,
        project_root: &Path,
        options: ApplyOptions,
    ) -> RecoveryResult<ApplyOutcome> {
        if plan.is_redo {
            return Err(RecoveryError::Failed {
                message: "apply_undo requires an undo plan".to_string(),
            });
        }
        self.apply_plan(plan, project_root, options)
    }

    /// Applies a redo plan.
    ///
    /// Uses the same compare-and-swap and rollback guarantees as
    /// [`RecoveryEngine::apply_undo`].
    pub fn apply_redo(
        &self,
        plan: &UndoPlan,
        project_root: &Path,
        options: ApplyOptions,
    ) -> RecoveryResult<ApplyOutcome> {
        if !plan.is_redo {
            return Err(RecoveryError::Failed {
                message: "apply_redo requires a redo plan".to_string(),
            });
        }
        self.apply_plan(plan, project_root, options)
    }

    /// Reconciles journal operations left in the `applying` state.
    ///
    /// The engine never writes files here. Each file action is classified from
    /// its on-disk hash: equal to the target means applied, equal to the
    /// expected current hash means still pending, anything else is a conflict.
    /// Returns the refreshed operation records it examined.
    pub fn crash_recover(
        &self,
        project_root: &Path,
    ) -> RecoveryResult<Vec<RecoveryOperationRecord>> {
        if !self.config.enable_crash_recovery {
            return Ok(Vec::new());
        }

        let root = fs_ops::canonical_project_root(project_root).map_err(inspect_error)?;
        let project_id = self.project_id_for(project_root)?;
        let operations = self
            .journal
            .operations_by_status(RecoveryOperationStatus::Applying)?;

        let mut recovered = Vec::new();
        for operation in operations {
            if operation.project_id != project_id {
                continue;
            }

            let mut all_applied = true;
            let mut any_applied = false;
            let mut any_conflict = false;

            for action in &operation.file_actions {
                let classification = self.classify_journal_action(&root, action);
                match classification {
                    RecoveryFileActionStatus::Applied => {
                        any_applied = true;
                        if action.status != RecoveryFileActionStatus::Applied {
                            self.journal.mark_file_action_status(
                                operation.id,
                                &action.path,
                                RecoveryFileActionStatus::Applied,
                                None,
                            )?;
                        }
                    }
                    RecoveryFileActionStatus::Skipped => {
                        any_applied = true;
                    }
                    RecoveryFileActionStatus::Conflict => {
                        all_applied = false;
                        any_conflict = true;
                        self.journal.mark_file_action_status(
                            operation.id,
                            &action.path,
                            RecoveryFileActionStatus::Conflict,
                            Some(
                                "on-disk content matches neither the target nor the expected hash",
                            ),
                        )?;
                    }
                    _ => {
                        all_applied = false;
                    }
                }
            }

            let status = if any_conflict {
                RecoveryOperationStatus::Failed
            } else if all_applied {
                RecoveryOperationStatus::Applied
            } else if any_applied {
                // Partially applied operations cannot be completed by guessing.
                RecoveryOperationStatus::Failed
            } else {
                RecoveryOperationStatus::Applying
            };

            match status {
                RecoveryOperationStatus::Failed if any_conflict => {
                    self.journal.mark_status(
                        operation.id,
                        status,
                        Some("crash recovery found conflicting file content"),
                    )?;
                }
                RecoveryOperationStatus::Failed => {
                    self.journal.mark_status(
                        operation.id,
                        status,
                        Some("crash recovery found a partially applied operation"),
                    )?;
                }
                RecoveryOperationStatus::Applied => {
                    self.journal.mark_status(operation.id, status, None)?;
                }
                _ => {}
            }

            if let Some(record) = self.journal.get_operation(operation.id)? {
                recovered.push(record);
            }
        }

        Ok(recovered)
    }

    /// Returns the newest recovery operations of a project.
    pub fn history(
        &self,
        project_id: ProjectId,
        limit: usize,
    ) -> RecoveryResult<Vec<RecoveryOperationRecord>> {
        Ok(self.journal.list_recent_operations(project_id, limit)?)
    }

    /// Returns per-status counts and the newest operation of a project.
    pub fn status(&self, project_id: ProjectId) -> RecoveryResult<RecoveryStatusSummary> {
        let operations = self
            .journal
            .list_recent_operations(project_id, usize::MAX)?;

        let mut summary = RecoveryStatusSummary {
            project_id,
            planned: 0,
            applying: 0,
            applied: 0,
            failed: 0,
            rolled_back: 0,
            latest: operations.first().cloned(),
        };

        for operation in operations {
            match operation.status {
                RecoveryOperationStatus::Planned => summary.planned += 1,
                RecoveryOperationStatus::Applying => summary.applying += 1,
                RecoveryOperationStatus::Applied => summary.applied += 1,
                RecoveryOperationStatus::Failed => summary.failed += 1,
                RecoveryOperationStatus::RolledBack => summary.rolled_back += 1,
            }
        }

        Ok(summary)
    }

    fn build_plan(
        &self,
        selection: &Selection,
        project_root: &Path,
        is_redo: bool,
    ) -> RecoveryResult<UndoPlan> {
        let root = fs_ops::canonical_project_root(project_root).map_err(inspect_error)?;
        let project_id = self.project_id_for(project_root)?;
        let mut change_sets = self.resolve_change_sets(selection, project_id)?;
        if is_redo {
            change_sets = self.redoable_change_sets(selection, &change_sets)?;
        }
        sort_change_sets(&mut change_sets, is_redo);

        let mut plan = UndoPlan::new(selection.clone(), id_u64(project_id.get()), is_redo);
        plan.change_set_ids = change_sets
            .iter()
            .filter_map(ChangeSet::id)
            .map(|id| id_u64(id.get()))
            .collect();

        if is_redo && change_sets.is_empty() {
            plan.summary =
                "redo plan: no change sets match a previously applied undo operation".to_string();
            plan.fingerprint =
                PlanFingerprint::compute(&plan.selection, &plan.file_actions, plan.is_redo);
            return Ok(plan);
        }

        let only_path = match selection.file_path() {
            Some(path) => Some(normalize_relative(Path::new(path)).map_err(|_| {
                RecoveryError::PathEscape {
                    path: path.to_string(),
                }
            })?),
            None => None,
        };

        let specs = collect_targets(&change_sets, only_path.as_deref(), is_redo);

        for (portable, spec) in specs {
            let relative = PathBuf::from(&portable);
            let inspected = fs_ops::inspect_current(
                &root,
                &relative,
                self.config.detect_symlinks,
                self.config.max_file_size,
            );

            let (current_bytes, current_hash) = match inspected {
                Ok(CurrentContent::Absent) => (None, None),
                Ok(CurrentContent::Present { bytes, hash, .. }) => (Some(bytes), Some(hash)),
                Err(error) => {
                    self.insert_conflict_action(
                        &mut plan,
                        &portable,
                        FileAction {
                            path: portable.clone(),
                            action: FileActionType::KeepCurrent,
                            diff_preview: String::new(),
                            has_conflict: true,
                            conflict_reason: Some(error.message.clone()),
                            current_hash: None,
                            target_hash: spec.target.as_ref().map(|state| state.hash.to_string()),
                            expected_hash: spec
                                .expected
                                .as_ref()
                                .map(|state| state.hash.to_string()),
                            target_executable: spec
                                .target
                                .as_ref()
                                .is_some_and(|state| state.executable),
                            is_idempotent: false,
                        },
                        ConflictInfo {
                            path: portable.clone(),
                            reason: error.message,
                            options: vec![ConflictOption::KeepCurrent, ConflictOption::Abort],
                        },
                    );
                    continue;
                }
            };

            let file_action = self.classify_planned_file(
                &portable,
                &spec,
                current_bytes.as_deref(),
                current_hash.clone(),
            );

            if let Some(reason) = &file_action.conflict_reason {
                let options = if file_action.action == FileActionType::KeepCurrent {
                    vec![ConflictOption::KeepCurrent, ConflictOption::Abort]
                } else {
                    vec![
                        ConflictOption::KeepCurrent,
                        ConflictOption::RestoreAnyway,
                        ConflictOption::Abort,
                    ]
                };
                plan.conflicts.push(ConflictInfo {
                    path: portable.clone(),
                    reason: reason.clone(),
                    options,
                });
            }

            plan.file_actions.insert(portable, file_action);
        }

        plan.fingerprint =
            PlanFingerprint::compute(&plan.selection, &plan.file_actions, plan.is_redo);
        plan.summary = summarize(&plan);

        Ok(plan)
    }

    /// Resolves a selection into the newest matching change sets.
    fn resolve_change_sets(
        &self,
        selection: &Selection,
        project_id: ProjectId,
    ) -> RecoveryResult<Vec<ChangeSet>> {
        let sets = match selection {
            Selection::Agent { name } => {
                self.changes
                    .change_sets_for_agent(project_id, name, MAX_SCOPE_CHANGE_SETS)?
            }
            Selection::Session { id } => {
                let session_id = SessionId::new(to_sql_id(*id, "session")?)?;
                self.changes
                    .change_sets_for_session(session_id, MAX_SCOPE_CHANGE_SETS)?
            }
            Selection::File { path } => {
                let relative = normalize_relative(Path::new(path))
                    .map_err(|_| RecoveryError::PathEscape { path: path.clone() })?;
                self.changes
                    .change_sets_for_file(project_id, &relative, MAX_SCOPE_CHANGE_SETS)?
            }
            Selection::Operation { id } => {
                let operation_id = to_sql_id(*id, "operation")?;
                self.changes
                    .change_sets_for_project(project_id, MAX_SCOPE_CHANGE_SETS)?
                    .into_iter()
                    .filter(|change_set| change_set.operation().get() == operation_id)
                    .collect()
            }
            Selection::ChangeSet { id } => {
                let change_set_id = ChangeSetId::new(to_sql_id(*id, "change set")?)?;
                self.changes
                    .change_set(change_set_id)?
                    .into_iter()
                    .collect()
            }
        };

        Ok(sets)
    }

    /// Keeps only change sets that an applied undo operation reverted.
    fn redoable_change_sets(
        &self,
        selection: &Selection,
        candidates: &[ChangeSet],
    ) -> RecoveryResult<Vec<ChangeSet>> {
        let undo_operations = self
            .journal
            .operations_by_status(RecoveryOperationStatus::Applied)?
            .into_iter()
            .filter(|operation| operation.kind == RecoveryOperationKind::Undo);

        let requested_scope = selection.to_scope_json();
        let mut undone_ids = BTreeSet::new();
        let mut undone_scopes = BTreeSet::new();

        for operation in undo_operations {
            match operation.target_change_set_id {
                Some(id) => {
                    undone_ids.insert(id_u64(id.get()));
                }
                None => {
                    undone_scopes.insert(operation.scope_json);
                }
            }
        }

        Ok(candidates
            .iter()
            .filter(|change_set| {
                change_set
                    .id()
                    .map(|id| undone_ids.contains(&id_u64(id.get())))
                    .unwrap_or(false)
                    || undone_scopes.contains(&requested_scope)
            })
            .cloned()
            .collect())
    }

    /// Classifies one file against its target and expected states.
    fn classify_planned_file(
        &self,
        portable: &str,
        spec: &TargetSpec,
        current_bytes: Option<&[u8]>,
        current_hash: Option<ContentHash>,
    ) -> FileAction {
        let expected_hash = spec.expected.as_ref().map(|state| state.hash.to_string());
        let target_hash = spec.target.as_ref().map(|state| state.hash.to_string());
        let target_executable = spec.target.as_ref().is_some_and(|state| state.executable);

        let mut action = FileAction {
            path: portable.to_string(),
            action: FileActionType::Restore,
            diff_preview: String::new(),
            has_conflict: false,
            conflict_reason: None,
            current_hash: current_hash.as_ref().map(ToString::to_string),
            target_hash,
            expected_hash,
            target_executable,
            is_idempotent: false,
        };

        let Some(target_state) = &spec.target else {
            action.action = FileActionType::Delete;
            match (&current_hash, spec.expected.as_ref()) {
                (None, _) => {
                    action.is_idempotent = true;
                    action.diff_preview = "(file is already absent)".to_string();
                }
                (Some(current), Some(expected)) if *current == expected.hash => {
                    action.diff_preview =
                        render_preview(current_bytes, None, self.config.preview_context_lines);
                }
                (Some(_), _) => {
                    action.has_conflict = true;
                    action.conflict_reason = Some(
                        "file was modified outside AgentUndo and cannot be deleted safely"
                            .to_string(),
                    );
                }
            }
            return action;
        };

        if target_state.size > self.config.max_file_size {
            action.action = FileActionType::KeepCurrent;
            action.has_conflict = true;
            action.conflict_reason = Some(format!(
                "target snapshot is larger than the configured limit: {} bytes (max: {})",
                target_state.size, self.config.max_file_size
            ));
            return action;
        }

        if current_hash.as_ref() == Some(&target_state.hash) {
            action.is_idempotent = true;
            action.diff_preview = "(file already matches the target content)".to_string();
            return action;
        }

        let target_bytes = match self.snapshots.read(&target_state.hash) {
            Ok(bytes) => bytes,
            Err(error) => {
                action.action = FileActionType::KeepCurrent;
                action.has_conflict = true;
                action.conflict_reason = Some(format!("target snapshot is not available: {error}"));
                return action;
            }
        };

        match &current_hash {
            None => {
                if spec.expected.is_some() {
                    action.has_conflict = true;
                    action.conflict_reason = Some(
                        "file is missing but the recorded state expected it to exist".to_string(),
                    );
                }
                action.diff_preview =
                    render_preview(None, Some(&target_bytes), self.config.preview_context_lines);
            }
            Some(current) => {
                if spec
                    .expected
                    .as_ref()
                    .is_none_or(|expected| expected.hash != *current)
                {
                    action.has_conflict = true;
                    action.conflict_reason = Some(
                        "current content does not match the recorded state; the file was modified outside AgentUndo"
                            .to_string(),
                    );
                }
                action.diff_preview = render_preview(
                    Some(current_bytes.unwrap_or_default()),
                    Some(&target_bytes),
                    self.config.preview_context_lines,
                );
            }
        }

        action
    }

    fn insert_conflict_action(
        &self,
        plan: &mut UndoPlan,
        portable: &str,
        file_action: FileAction,
        conflict: ConflictInfo,
    ) {
        plan.file_actions.insert(portable.to_string(), file_action);
        plan.conflicts.push(conflict);
    }

    fn project_id_for(&self, project_root: &Path) -> RecoveryResult<ProjectId> {
        self.projects
            .find_by_root(project_root)?
            .map(|project| project.id)
            .ok_or_else(|| RecoveryError::Failed {
                message: format!(
                    "project root {} is not registered with AgentUndo",
                    project_root.display()
                ),
            })
    }

    fn apply_plan(
        &self,
        plan: &UndoPlan,
        project_root: &Path,
        options: ApplyOptions,
    ) -> RecoveryResult<ApplyOutcome> {
        let root = fs_ops::canonical_project_root(project_root).map_err(inspect_error)?;
        let project_id = self.project_id_for(project_root)?;
        if id_u64(project_id.get()) != plan.project_id {
            return Err(RecoveryError::Failed {
                message: "plan belongs to a different project".to_string(),
            });
        }

        let _lock = ProjectLock::acquire(&root).map_err(|error| RecoveryError::JournalError {
            message: format!(
                "cannot apply recovery plan because the project is locked by another operation: {error}"
            ),
        })?;

        let mut files = Vec::new();
        let mut conflicts = Vec::new();
        let mut drift = Vec::new();
        let mut fatal_conflict = false;

        for (path, file_action) in &plan.file_actions {
            let relative = match normalize_relative(Path::new(path)) {
                Ok(relative) => relative,
                Err(_) => {
                    drift.push((path.clone(), "path is not a safe relative path".to_string()));
                    continue;
                }
            };

            let expected_current = parse_hash(file_action.current_hash.as_deref(), path)?;
            let target = parse_hash(file_action.target_hash.as_deref(), path)?;

            let inspected = fs_ops::inspect_current(
                &root,
                &relative,
                self.config.detect_symlinks,
                self.config.max_file_size,
            );
            let current = match inspected {
                Ok(current) => current,
                Err(error) => {
                    drift.push((path.clone(), error.message));
                    continue;
                }
            };

            if current.hash() != expected_current {
                drift.push((
                    path.clone(),
                    "content changed after the plan was computed".to_string(),
                ));
                continue;
            }

            let mut target_bytes = None;
            let mut fatal = file_action.action == FileActionType::KeepCurrent;

            if let Some(hash) = &target {
                match self.snapshots.read(hash) {
                    Ok(bytes) => {
                        if u64::try_from(bytes.len()).unwrap_or(u64::MAX)
                            > self.config.max_file_size
                        {
                            fatal = true;
                            conflicts.push(ConflictInfo {
                                path: path.clone(),
                                reason: format!(
                                    "target snapshot is larger than the configured limit: {} bytes",
                                    bytes.len()
                                ),
                                options: vec![ConflictOption::KeepCurrent, ConflictOption::Abort],
                            });
                        } else {
                            target_bytes = Some(bytes);
                        }
                    }
                    Err(error) => {
                        fatal = true;
                        conflicts.push(ConflictInfo {
                            path: path.clone(),
                            reason: format!("target snapshot is not available: {error}"),
                            options: vec![ConflictOption::KeepCurrent, ConflictOption::Abort],
                        });
                    }
                }
            }

            if file_action.has_conflict {
                conflicts.push(ConflictInfo {
                    path: path.clone(),
                    reason: file_action
                        .conflict_reason
                        .clone()
                        .unwrap_or_else(|| "planned conflict".to_string()),
                    options: if fatal {
                        vec![ConflictOption::KeepCurrent, ConflictOption::Abort]
                    } else {
                        vec![
                            ConflictOption::KeepCurrent,
                            ConflictOption::RestoreAnyway,
                            ConflictOption::Abort,
                        ]
                    },
                });
            } else if fatal {
                conflicts.push(ConflictInfo {
                    path: path.clone(),
                    reason: "the plan cannot restore this file automatically".to_string(),
                    options: vec![ConflictOption::KeepCurrent, ConflictOption::Abort],
                });
            }

            fatal_conflict |= fatal;

            files.push(PlannedFile {
                path: path.clone(),
                relative,
                action: file_action.action,
                has_conflict: file_action.has_conflict,
                current_hash: expected_current,
                target_hash: target,
                target_executable: file_action.target_executable,
                is_idempotent: file_action.is_idempotent,
                target_bytes,
                current_bytes: current.bytes().map(ToOwned::to_owned),
                journal_expected: None,
            });
        }

        if !drift.is_empty() {
            let mut file_results = BTreeMap::new();
            for (path, _) in &drift {
                file_results.insert(path.clone(), FileApplyResult::Conflict);
            }
            let details = drift
                .iter()
                .map(|(path, reason)| format!("{path}: {reason}"))
                .collect::<Vec<_>>()
                .join("; ");
            return Ok(ApplyOutcome {
                result: ApplyResult::Conflict,
                operation_id: None,
                message: format!("plan is stale; no files were changed: {details}"),
                file_results,
                conflicts,
                safety_snapshots: BTreeMap::new(),
            });
        }

        if fatal_conflict || (!conflicts.is_empty() && !options.allow_restore_anyway) {
            let mut file_results = BTreeMap::new();
            for conflict in &conflicts {
                file_results.insert(conflict.path.clone(), FileApplyResult::Conflict);
            }
            return Ok(ApplyOutcome {
                result: ApplyResult::Conflict,
                operation_id: None,
                message: if options.allow_restore_anyway {
                    "plan contains conflicts that cannot be restored safely".to_string()
                } else {
                    "plan contains conflicts; pass allow_restore_anyway to override".to_string()
                },
                file_results,
                conflicts,
                safety_snapshots: BTreeMap::new(),
            });
        }

        // A restore-anyway overwrite must be able to recover the current content:
        // store it before the journal references its hash.
        let mut safety_snapshots = BTreeMap::new();
        for file in &mut files {
            if file.is_idempotent || !file.has_conflict {
                continue;
            }
            let Some(bytes) = file.current_bytes.as_deref() else {
                continue;
            };
            let stored = self.snapshots.store_bytes(bytes)?;
            safety_snapshots.insert(file.path.clone(), stored.hash.to_string());
            file.journal_expected = Some(stored.hash);
        }

        let journal_actions: Vec<NewFileAction> = files
            .iter()
            .filter(|file| !file.is_idempotent)
            .filter(|file| file.action != FileActionType::KeepCurrent)
            .map(|file| NewFileAction {
                path: file.path.clone(),
                action: match file.action {
                    FileActionType::Delete => RecoveryFileActionKind::Delete,
                    _ => RecoveryFileActionKind::Restore,
                },
                expected_current_hash: if file.has_conflict {
                    file.journal_expected.clone()
                } else {
                    file.current_hash.clone()
                },
                target_hash: file.target_hash.clone(),
            })
            .collect();

        let target_change_set_id = match plan.selection.change_set_id() {
            Some(id) => Some(ChangeSetId::new(to_sql_id(id, "change set")?)?),
            None => None,
        };

        let redo_of = if plan.is_redo {
            self.redo_predecessor(project_id, plan, target_change_set_id)?
        } else {
            None
        };

        let operation_id = self.journal.create_operation_with_actions(
            NewRecoveryOperation {
                project_id,
                kind: if plan.is_redo {
                    RecoveryOperationKind::Redo
                } else {
                    RecoveryOperationKind::Undo
                },
                scope_json: plan.selection.to_scope_json(),
                fingerprint: plan.fingerprint.to_string(),
                target_change_set_id,
                redo_of,
            },
            &journal_actions,
        )?;

        self.journal
            .mark_status(operation_id, RecoveryOperationStatus::Applying, None)?;

        let mut applied: Vec<AppliedChange> = Vec::new();
        let mut file_results = BTreeMap::new();
        let mut failure: Option<String> = None;

        for file in &files {
            if file.is_idempotent {
                file_results.insert(file.path.clone(), FileApplyResult::Skipped);
                continue;
            }
            if file.action == FileActionType::KeepCurrent {
                file_results.insert(file.path.clone(), FileApplyResult::Conflict);
                continue;
            }

            match self.apply_file(&root, file, &mut applied) {
                Ok(result) => {
                    let status = match result {
                        FileApplyResult::Applied => RecoveryFileActionStatus::Applied,
                        FileApplyResult::Skipped => RecoveryFileActionStatus::Skipped,
                        FileApplyResult::Conflict => RecoveryFileActionStatus::Conflict,
                        FileApplyResult::Failed => RecoveryFileActionStatus::Failed,
                    };
                    self.journal
                        .mark_file_action_status(operation_id, &file.path, status, None)?;
                    file_results.insert(file.path.clone(), result);
                }
                Err(error) => {
                    let message = error.to_string();
                    self.journal.mark_file_action_status(
                        operation_id,
                        &file.path,
                        RecoveryFileActionStatus::Failed,
                        Some(&message),
                    )?;
                    file_results.insert(file.path.clone(), FileApplyResult::Failed);
                    failure = Some(message);
                    break;
                }
            }
        }

        if let Some(message) = failure {
            let rollback_errors = rollback(&applied, self.config.preserve_permissions);
            if rollback_errors.is_empty() {
                self.journal.mark_status(
                    operation_id,
                    RecoveryOperationStatus::RolledBack,
                    Some(&message),
                )?;
                return Ok(ApplyOutcome {
                    result: ApplyResult::RolledBack,
                    operation_id: Some(operation_id),
                    message: format!("apply failed and was rolled back: {message}"),
                    file_results,
                    conflicts,
                    safety_snapshots,
                });
            }

            let combined = format!(
                "{message}; rollback also failed: {}",
                rollback_errors.join("; ")
            );
            self.journal.mark_status(
                operation_id,
                RecoveryOperationStatus::Failed,
                Some(&combined),
            )?;
            return Ok(ApplyOutcome {
                result: ApplyResult::Failed,
                operation_id: Some(operation_id),
                message: combined,
                file_results,
                conflicts,
                safety_snapshots,
            });
        }

        self.journal
            .mark_status(operation_id, RecoveryOperationStatus::Applied, None)?;

        Ok(ApplyOutcome {
            result: ApplyResult::Applied,
            operation_id: Some(operation_id),
            message: format!(
                "{} applied {} file action(s)",
                if plan.is_redo { "redo" } else { "undo" },
                file_results.len()
            ),
            file_results,
            conflicts,
            safety_snapshots,
        })
    }

    fn apply_file(
        &self,
        root: &Path,
        file: &PlannedFile,
        applied: &mut Vec<AppliedChange>,
    ) -> RecoveryResult<FileApplyResult> {
        let inspected = fs_ops::inspect_current(
            root,
            &file.relative,
            self.config.detect_symlinks,
            self.config.max_file_size,
        )
        .map_err(|error| RecoveryError::Conflict {
            message: error.message,
        })?;

        let expected = if file.has_conflict {
            file.journal_expected.clone()
        } else {
            file.current_hash.clone()
        };
        if inspected.hash() != expected {
            return Err(RecoveryError::Conflict {
                message: format!(
                    "{} changed while the recovery operation was running",
                    file.path
                ),
            });
        }

        let absolute = root.join(&file.relative);

        match file.action {
            FileActionType::Delete => {
                let Some(bytes) = inspected.bytes() else {
                    return Ok(FileApplyResult::Skipped);
                };
                let previous = bytes.to_vec();
                let executable = inspected.executable();
                fs_ops::remove_file(&absolute)?;
                applied.push(AppliedChange::Removed {
                    path: absolute,
                    previous,
                    executable,
                });
                Ok(FileApplyResult::Applied)
            }
            FileActionType::Restore | FileActionType::RestoreAnyway => {
                let target_bytes =
                    file.target_bytes
                        .as_ref()
                        .ok_or_else(|| RecoveryError::Failed {
                            message: format!("no target content is available for {}", file.path),
                        })?;
                let target_hash =
                    file.target_hash
                        .as_ref()
                        .ok_or_else(|| RecoveryError::Failed {
                            message: format!("no target hash is available for {}", file.path),
                        })?;

                let previous = inspected
                    .bytes()
                    .map(|bytes| (bytes.to_vec(), inspected.executable()));

                fs_ops::atomic_write(
                    &absolute,
                    target_bytes,
                    file.target_executable,
                    self.config.preserve_permissions,
                )?;

                // Record the change before verification so a failed verification
                // still restores the previous content during rollback.
                applied.push(AppliedChange::Wrote {
                    path: absolute.clone(),
                    previous,
                });

                if !fs_ops::verify_content_hash(&absolute, target_hash)? {
                    return Err(RecoveryError::Failed {
                        message: format!(
                            "{} was written but its content hash does not match the target",
                            file.path
                        ),
                    });
                }

                if self.config.preserve_permissions
                    && file.target_executable != fs_ops::is_executable_path(&absolute)?
                {
                    return Err(RecoveryError::PermissionError {
                        message: format!(
                            "{} was written but its executable bit does not match the target",
                            file.path
                        ),
                    });
                }

                Ok(FileApplyResult::Applied)
            }
            FileActionType::KeepCurrent => Ok(FileApplyResult::Skipped),
        }
    }

    fn redo_predecessor(
        &self,
        project_id: ProjectId,
        plan: &UndoPlan,
        target_change_set_id: Option<ChangeSetId>,
    ) -> RecoveryResult<Option<u64>> {
        let scope_json = plan.selection.to_scope_json();
        let operations = self
            .journal
            .list_recent_operations(project_id, MAX_HISTORY_OPERATIONS)?;

        Ok(operations
            .into_iter()
            .find(|operation| {
                operation.kind == RecoveryOperationKind::Undo
                    && operation.status == RecoveryOperationStatus::Applied
                    && match target_change_set_id {
                        Some(id) => operation.target_change_set_id == Some(id),
                        None => operation.scope_json == scope_json,
                    }
            })
            .map(|operation| operation.id))
    }

    fn classify_journal_action(
        &self,
        root: &Path,
        action: &agentundo_storage::RecoveryFileActionRecord,
    ) -> RecoveryFileActionStatus {
        let relative = match normalize_relative(Path::new(&action.path)) {
            Ok(relative) => relative,
            Err(_) => return RecoveryFileActionStatus::Conflict,
        };
        let current = match fs_ops::inspect_current(
            root,
            &relative,
            self.config.detect_symlinks,
            self.config.max_file_size,
        ) {
            Ok(current) => current,
            Err(_) => return RecoveryFileActionStatus::Conflict,
        };

        let current_hash = current.hash();

        match (&action.target_hash, &action.expected_current_hash) {
            // Delete action: absence is the target.
            (None, _) if current_hash.is_none() => RecoveryFileActionStatus::Applied,
            (None, Some(expected)) if current_hash.as_ref() == Some(expected) => {
                RecoveryFileActionStatus::Pending
            }
            (None, None) => RecoveryFileActionStatus::Conflict,
            // Restore action.
            (Some(target), _) if current_hash.as_ref() == Some(target) => {
                RecoveryFileActionStatus::Applied
            }
            (Some(_), Some(expected)) if current_hash.as_ref() == Some(expected) => {
                RecoveryFileActionStatus::Pending
            }
            _ => RecoveryFileActionStatus::Conflict,
        }
    }
}

/// Collects the final target and expected state for every path.
fn collect_targets(
    change_sets: &[ChangeSet],
    only_path: Option<&Path>,
    is_redo: bool,
) -> BTreeMap<String, TargetSpec> {
    let mut specs: BTreeMap<String, TargetSpec> = BTreeMap::new();

    for change_set in change_sets {
        for change in change_set.changes() {
            if only_path.is_some_and(|only| only != change.path()) {
                continue;
            }

            let portable = to_portable_string(change.path());
            let (expected, target) = if is_redo {
                (change.before(), change.after())
            } else {
                (change.after(), change.before())
            };

            match specs.get_mut(&portable) {
                Some(spec) => {
                    // Change sets are ordered so the last write is the final
                    // target: oldest-first for redo, newest-first for undo.
                    spec.target = target.cloned();
                }
                None => {
                    specs.insert(
                        portable,
                        TargetSpec {
                            expected: expected.cloned(),
                            target: target.cloned(),
                        },
                    );
                }
            }
        }
    }

    specs
}

fn sort_change_sets(change_sets: &mut [ChangeSet], is_redo: bool) {
    change_sets.sort_by(|left, right| {
        let ordering = left
            .created_at()
            .cmp(&right.created_at())
            .then_with(|| left.id().cmp(&right.id()));
        if is_redo {
            ordering
        } else {
            ordering.reverse()
        }
    });
}

fn summarize(plan: &UndoPlan) -> String {
    let mut restore = 0;
    let mut delete = 0;
    let mut skipped = 0;
    let mut keep = 0;

    for action in plan.file_actions.values() {
        if action.is_idempotent {
            skipped += 1;
        } else {
            match action.action {
                FileActionType::Restore | FileActionType::RestoreAnyway => restore += 1,
                FileActionType::Delete => delete += 1,
                FileActionType::KeepCurrent => keep += 1,
            }
        }
    }

    format!(
        "{} plan: {} change set(s), {restore} restore, {delete} delete, {skipped} already at target, {} conflict(s), {keep} blocked",
        if plan.is_redo { "redo" } else { "undo" },
        plan.change_set_ids.len(),
        plan.conflicts.len()
    )
}

/// Renders a unified-style preview from the exact diff of two byte strings.
fn render_preview(current: Option<&[u8]>, target: Option<&[u8]>, context_lines: usize) -> String {
    match (current, target) {
        (Some(current), Some(target)) => {
            if current == target {
                return "(file already matches the target content)".to_string();
            }
            match generate_hunks(current, target) {
                Ok(hunks) => {
                    let mut rendered = String::new();
                    for hunk in &hunks {
                        rendered.push_str(&format!(
                            "@@ -{},{} +{} @@\n",
                            hunk.change_range.start,
                            hunk.before_lines.len(),
                            hunk.change_range.start + hunk.after_lines.len()
                        ));
                        for line in trailing(&hunk.context_before, context_lines) {
                            rendered.push_str(&format!(" {}\n", display_line(line)));
                        }
                        for line in &hunk.before_lines {
                            rendered.push_str(&format!("-{}\n", display_line(line)));
                        }
                        for line in &hunk.after_lines {
                            rendered.push_str(&format!("+{}\n", display_line(line)));
                        }
                        for line in leading(&hunk.context_after, context_lines) {
                            rendered.push_str(&format!(" {}\n", display_line(line)));
                        }
                    }
                    rendered
                }
                Err(error) => format!("(diff unavailable: {error})"),
            }
        }
        (None, Some(target)) => {
            let mut rendered = String::new();
            for line in split_display_lines(target) {
                rendered.push_str(&format!("+{line}\n"));
            }
            rendered
        }
        (Some(current), None) => {
            let mut rendered = String::new();
            for line in split_display_lines(current) {
                rendered.push_str(&format!("-{line}\n"));
            }
            rendered
        }
        (None, None) => "(no content change)".to_string(),
    }
}

fn trailing(lines: &[Vec<u8>], count: usize) -> &[Vec<u8>] {
    let start = lines.len().saturating_sub(count);
    &lines[start..]
}

fn leading(lines: &[Vec<u8>], count: usize) -> &[Vec<u8>] {
    let end = lines.len().min(count);
    &lines[..end]
}

fn split_display_lines(content: &[u8]) -> Vec<String> {
    content
        .split_inclusive(|byte| *byte == b'\n')
        .map(display_line)
        .collect()
}

fn display_line(line: &[u8]) -> String {
    String::from_utf8_lossy(line)
        .trim_end_matches('\n')
        .trim_end_matches('\r')
        .to_string()
}

fn parse_hash(value: Option<&str>, path: &str) -> RecoveryResult<Option<ContentHash>> {
    value
        .map(|value| {
            ContentHash::parse(value).map_err(|error| RecoveryError::Failed {
                message: format!("plan has an invalid content hash for {path}: {error}"),
            })
        })
        .transpose()
}

fn rollback(applied: &[AppliedChange], preserve_permissions: bool) -> Vec<String> {
    let mut errors = Vec::new();

    for change in applied.iter().rev() {
        match change {
            AppliedChange::Wrote {
                path,
                previous: Some((bytes, executable)),
            } => {
                if let Err(error) =
                    fs_ops::atomic_write(path, bytes, *executable, preserve_permissions)
                {
                    errors.push(format!("cannot restore {}: {error}", path.display()));
                } else if let Err(error) =
                    fs_ops::verify_content_hash(path, &ContentHash::from_bytes(bytes))
                {
                    errors.push(format!(
                        "restored content of {} failed verification: {error}",
                        path.display()
                    ));
                }
            }
            AppliedChange::Wrote {
                path,
                previous: None,
            } => {
                if let Err(error) = fs_ops::remove_file(path) {
                    if error.kind() != std::io::ErrorKind::NotFound {
                        errors.push(format!("cannot remove {}: {error}", path.display()));
                    }
                }
            }
            AppliedChange::Removed {
                path,
                previous,
                executable,
            } => {
                if let Err(error) =
                    fs_ops::atomic_write(path, previous, *executable, preserve_permissions)
                {
                    errors.push(format!("cannot restore {}: {error}", path.display()));
                } else if let Err(error) =
                    fs_ops::verify_content_hash(path, &ContentHash::from_bytes(previous))
                {
                    errors.push(format!(
                        "restored content of {} failed verification: {error}",
                        path.display()
                    ));
                }
            }
        }
    }

    errors
}

fn inspect_error(error: InspectError) -> RecoveryError {
    RecoveryError::Failed {
        message: error.message,
    }
}

fn id_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn to_sql_id(value: u64, entity: &str) -> RecoveryResult<i64> {
    i64::try_from(value).map_err(|_| RecoveryError::Failed {
        message: format!("{entity} id is out of range: {value}"),
    })
}
