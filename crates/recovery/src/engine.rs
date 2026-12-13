// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: engine.rs
// Author: Ahmet Kiremitci
// Description: RecoveryEngine — planning, application, crash recovery and history

//! The recovery engine.
//!
//! Planning is read-only: it resolves the selection against the change
//! repository, inspects the files on disk, reads the recorded snapshots and
//! produces an [`UndoPlan`] together with a stable [`PlanFingerprint`]. Applying
//! journals the plan first, takes the cross-process project lock, re-verifies
//! every file with an exact content hash compare-and-swap and only then touches
//! the filesystem.
//!
//! Conflicts are resolved per file through [`ApplyOptions::overrides`]; a
//! "keep current" choice skips only that file, while an explicit "abort" refuses
//! the whole plan before anything is written.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use agentundo_core::path::{normalize_relative, to_portable_string};
use agentundo_core::{
    ChangeSet, ChangeSetId, ContentHash, FileState, ProjectId, ProjectRepository, SessionId,
    SnapshotStore,
};
use agentundo_diff::{
    apply_selected_hunks, evaluate_hunks, generate_hunks, ApplyDirection, Hunk, HunkApplicability,
};
use agentundo_storage::hierarchy::ScopeQuery;
use agentundo_storage::{
    NewFileAction, NewRecoveryOperation, ProjectLock, RecoveryFileActionKind,
    RecoveryFileActionStatus, RecoveryOperationKind, RecoveryOperationRecord,
    RecoveryOperationStatus, SqliteChangeRepository, SqliteProjectRepository,
    SqliteRecoveryJournalStore, SqliteSnapshotStore, Storage,
};
use serde::{Deserialize, Serialize};

use crate::anchor::{AnchoredRoot, DestinationState, RemoveError};
use crate::apply_result::{ApplyOptions, ApplyOutcome, ApplyResult, FileApplyResult};
use crate::errors::{RecoveryError, RecoveryResult};
use crate::fs_ops::{self, CurrentContent, InspectError};
use crate::selection::Selection;
use crate::undo_plan::{
    ConflictInfo, ConflictOption, FileAction, FileActionType, HunkChoice, HunkMerge,
    PlanFingerprint, UndoPlan,
};

/// Maximum number of change sets a single selection may resolve to.
const MAX_SCOPE_CHANGE_SETS: usize = 10_000;
/// Maximum number of journal operations scanned when resolving redo history.
const MAX_HISTORY_OPERATIONS: usize = 10_000;

/// How a caller narrows a hunk level merge.
///
/// The selected hunks are part of the plan: the merged content hash is covered
/// by [`PlanFingerprint`], so apply only accepts the exact selection that was
/// previewed. An absent path selects every safely applicable hunk; an explicit
/// empty list selects none and keeps the file untouched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanOptions {
    /// Selected hunk indices per project-relative portable path.
    pub hunk_selection: BTreeMap<String, Vec<usize>>,
}

/// Behavioural configuration of the recovery engine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineConfig {
    /// Reject symlinked ancestors in addition to symlinked leaves while planning.
    ///
    /// A symlinked leaf is never followed, regardless of this setting. Disabling
    /// ancestor detection is not recommended: it weakens the path-traversal
    /// defence even though the canonical-root check still rejects escapes.
    pub detect_symlinks: bool,
    /// Maximum size of a file that planning, applying or rollback will read
    /// (10 MiB by default).
    ///
    /// Every read the engine performs on a project file is bounded by this value:
    /// planning inspections, compare-and-swap and absence validation before a
    /// write, the content verification before a delete, and rollback verification
    /// reads. The size is taken from the metadata of the already opened file, so
    /// an oversized file is refused *before* its bytes are read: a write is
    /// refused as `NotPublished` and a delete as `NotRemoved`, and an inspection
    /// or verification read fails instead of buffering the file. The limit is
    /// never a silent pass.
    pub max_file_size: u64,
    /// Restore the recorded permission bits after writing a file.
    ///
    /// When enabled, the final bits are resolved from the recorded mode of the
    /// restored state: recorded bits are applied without their setuid/setgid/
    /// sticky bits, a legacy record keeps the current bits of an existing file
    /// unchanged, and a legacy record restored to an absent path falls back to
    /// `0o600` (`0o700` when it was recorded executable).
    ///
    /// When disabled, the file keeps the bits the atomic write produced: the
    /// temporary file is always created `0o600`, so a restore never widens
    /// permissions and never re-applies a recorded mode.
    ///
    /// This setting only affects a forward apply. A rollback deliberately
    /// ignores it and always restores the real pre-operation bits, because a
    /// rollback restores the state that existed before the batch, not a new
    /// goal state.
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
    /// Recorded permission bits of the target state; `None` for legacy records.
    target_mode: Option<u32>,
    is_idempotent: bool,
    target_bytes: Option<Vec<u8>>,
    current_bytes: Option<Vec<u8>>,
    journal_expected: Option<ContentHash>,
    /// Set when the per-file conflict resolution keeps this file untouched.
    skip_reason: Option<String>,
    /// Whether the conflict was explicitly resolved with `RestoreAnyway`.
    restore_anyway: bool,
}

/// Result of a successful hunk level merge during planning.
struct MergedFile {
    /// Selection and per-hunk safety offered to the caller.
    merge: HunkMerge,
    /// Content after applying exactly the selected hunks.
    merged: Vec<u8>,
    /// Number of selected hunks.
    selected: usize,
    /// Number of hunks that can be applied safely.
    safe: usize,
}

/// A file change already made by an in-flight apply, kept for rollback.
///
/// Each variant records the content **and the permission bits** the change left
/// on disk, so a rollback can verify that nothing else touched the file before it
/// overwrites it again and can put the real pre-operation bits back.
///
/// The path is stored project-relative: a rollback re-enters the anchored layer
/// instead of writing an absolute path that could resolve somewhere else. The
/// absolute form is only kept as a rendered message (`path`).
enum AppliedChange {
    Wrote {
        path: String,
        relative: PathBuf,
        previous: Option<(Vec<u8>, Option<u32>)>,
        written: ContentHash,
    },
    Removed {
        path: String,
        relative: PathBuf,
        previous: Vec<u8>,
        mode: Option<u32>,
    },
}

/// Result of a best-effort rollback of an interrupted batch.
#[derive(Default)]
struct RollbackReport {
    errors: Vec<String>,
    skipped: Vec<String>,
}

impl RollbackReport {
    /// Returns whether every applied change was reverted successfully.
    fn is_clean(&self) -> bool {
        self.errors.is_empty() && self.skipped.is_empty()
    }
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
        self.plan_undo_with(selection, project_root, &PlanOptions::default())
    }

    /// Plans an undo with an explicit hunk level selection.
    ///
    /// When the recorded state no longer matches the file exactly, hunks that
    /// still locate uniquely are merged and the rest of the file is preserved.
    /// The requested selection is part of the resulting fingerprint.
    pub fn plan_undo_with(
        &self,
        selection: &Selection,
        project_root: &Path,
        options: &PlanOptions,
    ) -> RecoveryResult<UndoPlan> {
        self.build_plan(selection, project_root, false, options)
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
        self.plan_redo_with(selection, project_root, &PlanOptions::default())
    }

    /// Plans a redo with an explicit hunk level selection.
    pub fn plan_redo_with(
        &self,
        selection: &Selection,
        project_root: &Path,
        options: &PlanOptions,
    ) -> RecoveryResult<UndoPlan> {
        self.build_plan(selection, project_root, true, options)
    }

    /// Applies an undo plan.
    ///
    /// Every planned file is re-verified against its planned current hash before
    /// the journal is opened. A stale plan therefore returns
    /// [`ApplyResult::Conflict`] without writing any file or journal row, and so
    /// does a plan whose fingerprint no longer matches
    /// [`ApplyOptions::expected_fingerprint`].
    ///
    /// Conflicted files are resolved independently: a `KeepCurrent` resolution
    /// leaves that file untouched and skips it, `RestoreAnyway` overwrites it
    /// only after storing a safety snapshot (and never deletes it), and `Abort`
    /// refuses the whole plan before any write. A plan with nothing actionable
    /// creates no journal operation.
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
    ///
    /// The whole reconciliation holds the cross-process project lock, so it can
    /// never rewrite the journal of an operation that is still being applied by
    /// another process. When the lock is held the call fails with
    /// [`RecoveryError::Failed`] and writes nothing.
    pub fn crash_recover(
        &self,
        project_root: &Path,
    ) -> RecoveryResult<Vec<RecoveryOperationRecord>> {
        if !self.config.enable_crash_recovery {
            return Ok(Vec::new());
        }

        let anchor =
            AnchoredRoot::open(project_root, self.config.detect_symlinks).map_err(inspect_error)?;
        let root = anchor.canonical_root().to_path_buf();

        // Crash recovery rewrites journal rows of in-flight operations. Running
        // it while a live apply holds the project lock would mark that
        // operation as failed or conflicting, so the lock is mandatory here too.
        let _lock = ProjectLock::acquire(&root).map_err(|error| RecoveryError::Failed {
            message: format!(
                "project is locked by a live operation; retry after it finishes: {error}"
            ),
        })?;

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
                let classification = self.classify_journal_action(&anchor, action);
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
        options: &PlanOptions,
    ) -> RecoveryResult<UndoPlan> {
        let anchor =
            AnchoredRoot::open(project_root, self.config.detect_symlinks).map_err(inspect_error)?;
        let project_id = self.project_id_for(project_root)?;
        // A file scope is stored in normalized portable form so `./src/a.rs`
        // and `src/a.rs` produce the same plan, scope and fingerprint.
        let selection = canonical_selection(selection)?;
        // A redo of a partial undo re-applies exactly the hunks the undo moved,
        // not the whole change set. The recorded selection is the only source of
        // that decision; deriving it from the current content would guess.
        let redo_options;
        let options = if is_redo && options.hunk_selection.is_empty() {
            redo_options = PlanOptions {
                hunk_selection: self.redo_hunk_selection(&selection, project_id)?,
            };
            &redo_options
        } else {
            options
        };
        let mut change_sets = self.resolve_change_sets(&selection, project_id)?;
        if is_redo {
            change_sets = self.redoable_change_sets(&selection, &change_sets)?;
        }
        sort_change_sets(&mut change_sets, is_redo);

        let mut plan = UndoPlan::new(selection.clone(), id_u64(project_id.get()), is_redo);
        plan.change_set_ids = change_sets
            .iter()
            .filter_map(ChangeSet::id)
            .map(|id| id_u64(id.get()))
            .collect();

        if is_redo && change_sets.is_empty() {
            plan.summary = format!(
                "{} redo plan: no change sets match a previously applied undo operation",
                plan.selection.kind()
            );
            plan.fingerprint =
                PlanFingerprint::compute(&plan.selection, &plan.file_actions, plan.is_redo);
            return Ok(plan);
        }

        let only_path = match &selection {
            Selection::File { path } => Some(PathBuf::from(path)),
            Selection::FileChange { path, .. } => Some(PathBuf::from(path)),
            _ => None,
        };

        let specs = collect_targets(&change_sets, only_path.as_deref(), is_redo);

        for (portable, spec) in specs {
            let relative = PathBuf::from(&portable);
            let inspected = anchor.inspect(&relative, self.config.max_file_size);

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
                            target_mode: spec
                                .target
                                .as_ref()
                                .and_then(|state| state.recorded_mode()),
                            is_idempotent: false,
                            merge: None,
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
                is_redo,
                options,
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
            Selection::SessionTree { root_session_id } => {
                // The storage query walks `sessions.parent_session_id` inside
                // `project_id` only, so a session that points at a parent in
                // another project can never leak that project's history here.
                let root = SessionId::new(to_sql_id(*root_session_id, "root session")?)?;
                self.changes.change_sets_for_session_tree(
                    project_id,
                    root,
                    MAX_SCOPE_CHANGE_SETS,
                )?
            }
            Selection::Task { task_ref } => {
                // Both the session and the change set must belong to the
                // project, so two projects that use the same task reference
                // never mix their histories.
                self.changes
                    .change_sets_for_task(project_id, task_ref, MAX_SCOPE_CHANGE_SETS)?
            }
            Selection::Project => self.changes.change_sets_for_scope(
                project_id,
                &ScopeQuery::default(),
                MAX_SCOPE_CHANGE_SETS,
            )?,
            Selection::Tool { key } => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    tool: Some(key.clone()),
                    ..ScopeQuery::default()
                },
            )?,
            Selection::ToolInstance { id } => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    instance: Some(to_sql_id(*id, "tool instance")?),
                    ..ScopeQuery::default()
                },
            )?,
            Selection::AgentId { id } => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    agent: Some(to_sql_id(*id, "agent")?),
                    ..ScopeQuery::default()
                },
            )?,
            Selection::AgentSubtree { id } => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    agent: Some(to_sql_id(*id, "agent")?),
                    agent_subtree: true,
                    ..ScopeQuery::default()
                },
            )?,
            Selection::Provider { name } => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    provider: Some(name.trim().to_string()),
                    ..ScopeQuery::default()
                },
            )?,
            Selection::Router { name } => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    router: Some(name.trim().to_string()),
                    ..ScopeQuery::default()
                },
            )?,
            Selection::RouterUnknown => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    router_unset: true,
                    ..ScopeQuery::default()
                },
            )?,
            Selection::Model {
                name,
                agent_id,
                tool,
                router,
                router_unset,
            } => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    model: Some(name.trim().to_string()),
                    agent: agent_id.map(|id| to_sql_id(id, "agent")).transpose()?,
                    tool: tool.as_ref().map(|tool| tool.trim().to_string()),
                    router: router.as_ref().map(|router| router.trim().to_string()),
                    router_unset: *router_unset,
                    ..ScopeQuery::default()
                },
            )?,
            Selection::ExecutionSegment { id } => self.scope_change_sets(
                project_id,
                ScopeQuery {
                    segment: Some(to_sql_id(*id, "execution segment")?),
                    ..ScopeQuery::default()
                },
            )?,
            Selection::FileChange {
                change_set_id,
                path,
            } => {
                let normalized = normalize_relative(Path::new(path))
                    .map_err(|_| RecoveryError::PathEscape { path: path.clone() })?;
                self.scope_change_sets(
                    project_id,
                    ScopeQuery {
                        change_set: Some(to_sql_id(*change_set_id, "change set")?),
                        path: Some(to_portable_string(&normalized)),
                        ..ScopeQuery::default()
                    },
                )?
            }
            Selection::Multiple { selections } => {
                // Every entry is resolved with the same project boundary. A
                // change set reached twice is applied once; the union keeps the
                // newest-first order a single scope returns.
                let mut unique: BTreeMap<u64, ChangeSet> = BTreeMap::new();
                for entry in selections {
                    for change_set in self.resolve_change_sets(entry, project_id)? {
                        if let Some(id) = change_set.id() {
                            unique.entry(id_u64(id.get())).or_insert(change_set);
                        }
                    }
                }
                let mut merged: Vec<ChangeSet> = unique.into_values().collect();
                merged.sort_by(|left, right| {
                    right.created_at().cmp(&left.created_at()).then_with(|| {
                        right
                            .id()
                            .map(|id| id.get())
                            .cmp(&left.id().map(|id| id.get()))
                    })
                });
                if merged.len() > MAX_SCOPE_CHANGE_SETS {
                    return Err(RecoveryError::Failed {
                        message: format!(
                            "the selection resolves to more than {MAX_SCOPE_CHANGE_SETS} change sets"
                        ),
                    });
                }
                merged
            }
        };

        Ok(sets)
    }

    /// Resolves one identity scope with the shared safety bound.
    fn scope_change_sets(
        &self,
        project_id: ProjectId,
        scope: ScopeQuery,
    ) -> RecoveryResult<Vec<ChangeSet>> {
        self.changes
            .change_sets_for_scope(project_id, &scope, MAX_SCOPE_CHANGE_SETS)
            .map_err(RecoveryError::from)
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

    /// Loads the hunk selection of the undo a redo would revert.
    ///
    /// Only the newest applied undo of the exact same scope is considered, and
    /// only when it was partial. An absent selection means an ordinary full
    /// redo.
    fn redo_hunk_selection(
        &self,
        selection: &Selection,
        project_id: ProjectId,
    ) -> RecoveryResult<BTreeMap<String, Vec<usize>>> {
        let scope_json = selection.to_scope_json();
        let target_change_set_id = selection.change_set_id();
        let operations = self
            .journal
            .list_recent_operations(project_id, MAX_HISTORY_OPERATIONS)?;
        let Some(operation) = operations.into_iter().find(|operation| {
            operation.kind == RecoveryOperationKind::Undo
                && operation.status == RecoveryOperationStatus::Applied
                && operation.partial
                && match target_change_set_id {
                    Some(id) => {
                        operation.target_change_set_id.map(|stored| stored.get()) == Some(id as i64)
                    }
                    None => operation.scope_json == scope_json,
                }
        }) else {
            return Ok(BTreeMap::new());
        };

        let mut grouped: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (path, index) in self.journal.hunk_selections(operation.id)? {
            grouped.entry(path).or_default().push(index);
        }
        for indices in grouped.values_mut() {
            indices.sort_unstable();
            indices.dedup();
        }
        Ok(grouped)
    }

    /// Classifies one file against its target and expected states.
    fn classify_planned_file(
        &self,
        portable: &str,
        spec: &TargetSpec,
        current_bytes: Option<&[u8]>,
        current_hash: Option<ContentHash>,
        is_redo: bool,
        options: &PlanOptions,
    ) -> FileAction {
        let expected_hash = spec.expected.as_ref().map(|state| state.hash.to_string());
        let target_hash = spec.target.as_ref().map(|state| state.hash.to_string());
        let target_executable = spec.target.as_ref().is_some_and(|state| state.executable);
        let target_mode = spec.target.as_ref().and_then(|state| state.recorded_mode());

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
            target_mode,
            is_idempotent: false,
            merge: None,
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
                let mismatch = spec
                    .expected
                    .as_ref()
                    .is_none_or(|expected| expected.hash != *current);
                let requested = options.hunk_selection.get(portable);
                let direction = if is_redo {
                    ApplyDirection::Redo
                } else {
                    ApplyDirection::Undo
                };

                // The per-hunk view is always computed when both recorded
                // snapshots are available, so the review panel can offer a
                // subset even for a file that still matches exactly. A full
                // selection reproduces the recorded target byte for byte.
                {
                    if let Some(current_bytes) = current_bytes {
                        if let Some(merged) =
                            self.merge_planned_file(spec, current_bytes, direction, requested)
                        {
                            action.merge = Some(merged.merge);
                            if merged.safe == 0 {
                                // Nothing can be separated safely: keep the
                                // established file level conflict, keep the
                                // recorded target so an explicit "restore
                                // anyway" still works, and expose the per-hunk
                                // reasons for the review panel.
                                if mismatch {
                                    action.has_conflict = true;
                                    action.conflict_reason = Some(
                                        "current content does not match the recorded state; the file was modified outside AgentUndo"
                                            .to_string(),
                                    );
                                } else {
                                    action.action = FileActionType::KeepCurrent;
                                    action.has_conflict = true;
                                    action.conflict_reason = Some(
                                        "the selected hunks cannot be applied safely; the file is kept"
                                            .to_string(),
                                    );
                                }
                                return action;
                            }
                            action.target_hash =
                                Some(ContentHash::from_bytes(&merged.merged).to_string());
                            action.diff_preview = render_preview(
                                Some(current_bytes),
                                Some(&merged.merged),
                                self.config.preview_context_lines,
                            );
                            if merged.selected == 0 {
                                action.action = FileActionType::KeepCurrent;
                                action.is_idempotent = true;
                                action.diff_preview =
                                    "(no hunk selected; the file is kept unchanged)".to_string();
                            } else if merged.merged == current_bytes {
                                action.is_idempotent = true;
                                action.diff_preview =
                                    "(every selected hunk is already applied)".to_string();
                            }
                            return action;
                        }
                    }
                }

                if mismatch {
                    action.has_conflict = true;
                    action.conflict_reason = Some(
                        "current content does not match the recorded state; the file was modified outside AgentUndo"
                            .to_string(),
                    );
                } else if requested.is_some() {
                    // The user asked for a narrowing that cannot be honoured.
                    // Falling back to a full restore would silently undo more
                    // than requested, so the file is kept instead.
                    action.action = FileActionType::KeepCurrent;
                    action.has_conflict = true;
                    action.conflict_reason = Some(
                        "the selected hunks cannot be applied safely; the file is kept".to_string(),
                    );
                    return action;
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

    /// Attempts a hunk level merge of a file whose current content drifted.
    ///
    /// Returns `None` when the merge is not available at all: one of the two
    /// recorded snapshots is missing, either side is binary, the recorded states
    /// are identical, or the diff cannot be computed. In that case the caller
    /// keeps the existing file level conflict behaviour.
    fn merge_planned_file(
        &self,
        spec: &TargetSpec,
        current_bytes: &[u8],
        direction: ApplyDirection,
        requested: Option<&Vec<usize>>,
    ) -> Option<MergedFile> {
        let expected_state = spec.expected.as_ref()?;
        let target_state = spec.target.as_ref()?;
        if expected_state.size > self.config.max_file_size
            || target_state.size > self.config.max_file_size
        {
            return None;
        }
        let expected_bytes = self.snapshots.read(&expected_state.hash).ok()?;
        let target_bytes = self.snapshots.read(&target_state.hash).ok()?;
        if is_binary_bytes(current_bytes)
            || is_binary_bytes(&expected_bytes)
            || is_binary_bytes(&target_bytes)
        {
            return None;
        }

        // The recorded diff always runs from the oldest recorded state to the
        // newest. Undo replaces the newest side with the oldest one; redo the
        // other way round.
        let (old_bytes, new_bytes) = match direction {
            ApplyDirection::Undo => (target_bytes.as_slice(), expected_bytes.as_slice()),
            ApplyDirection::Redo => (expected_bytes.as_slice(), target_bytes.as_slice()),
        };
        let hunks = generate_hunks(old_bytes, new_bytes).ok()?;
        if hunks.is_empty() {
            return None;
        }

        let evaluations = evaluate_hunks(current_bytes, &hunks, direction);
        let mut choices = Vec::with_capacity(hunks.len());
        let mut selected = Vec::new();
        for (index, (hunk, evaluation)) in hunks.iter().zip(&evaluations).enumerate() {
            let reason = match evaluation.applicability {
                HunkApplicability::Safe => None,
                HunkApplicability::Missing => {
                    Some("the recorded lines are no longer present exactly".to_string())
                }
                HunkApplicability::Ambiguous => Some(
                    "the recorded lines occur more than once; choosing one would guess".to_string(),
                ),
                HunkApplicability::Overlapping => {
                    Some("this hunk overlaps another selectable hunk of the same file".to_string())
                }
            };
            let is_selected = match requested {
                Some(list) => list.contains(&index) && reason.is_none(),
                None => reason.is_none(),
            };
            if is_selected {
                selected.push(index);
            }
            choices.push(HunkChoice {
                index: u32::try_from(index).unwrap_or(u32::MAX),
                header: format!(
                    "@@ -{},{} +{},{} @@",
                    hunk.change_range.start + 1,
                    hunk.before_lines.len(),
                    hunk.change_range.start + 1,
                    hunk.after_lines.len()
                ),
                diff: render_hunk(hunk, self.config.preview_context_lines),
                selected: is_selected,
                safe: reason.is_none(),
                reason,
            });
        }

        let safe = evaluations
            .iter()
            .filter(|evaluation| evaluation.is_safe())
            .count();
        let merged = if selected.is_empty() {
            // Nothing is selected: the plan must expose the choices and the
            // reasons without touching the file, so no diff is applied.
            current_bytes.to_vec()
        } else {
            apply_selected_hunks(current_bytes, &hunks, direction, &selected).ok()?
        };
        Some(MergedFile {
            merge: HunkMerge {
                expected_snapshot: expected_state.hash.to_string(),
                target_snapshot: target_state.hash.to_string(),
                hunks: choices,
            },
            merged,
            selected: selected.len(),
            safe,
        })
    }

    /// Recomputes a planned hunk merge during apply.
    ///
    /// The result must be byte-identical to the reviewed plan (its hash equals
    /// `expected_target`), otherwise apply refuses the file instead of writing
    /// content that was never previewed.
    fn merge_for_apply(
        &self,
        merge: &HunkMerge,
        is_redo: bool,
        current_bytes: &[u8],
        expected_target: &Option<ContentHash>,
    ) -> Result<Vec<u8>, String> {
        let expected_snapshot = ContentHash::parse(&merge.expected_snapshot)
            .map_err(|error| format!("recorded expected snapshot hash is invalid: {error}"))?;
        let target_snapshot = ContentHash::parse(&merge.target_snapshot)
            .map_err(|error| format!("recorded target snapshot hash is invalid: {error}"))?;
        let expected_bytes = self
            .snapshots
            .read(&expected_snapshot)
            .map_err(|error| format!("recorded expected snapshot is not available: {error}"))?;
        let target_bytes = self
            .snapshots
            .read(&target_snapshot)
            .map_err(|error| format!("recorded target snapshot is not available: {error}"))?;
        if is_binary_bytes(current_bytes)
            || is_binary_bytes(&expected_bytes)
            || is_binary_bytes(&target_bytes)
        {
            return Err("hunk level merging is never applied to binary content".to_string());
        }

        let direction = if is_redo {
            ApplyDirection::Redo
        } else {
            ApplyDirection::Undo
        };
        let (old_bytes, new_bytes) = match direction {
            ApplyDirection::Undo => (target_bytes.as_slice(), expected_bytes.as_slice()),
            ApplyDirection::Redo => (expected_bytes.as_slice(), target_bytes.as_slice()),
        };
        let hunks = generate_hunks(old_bytes, new_bytes)
            .map_err(|error| format!("recorded diff cannot be recomputed: {error}"))?;
        let selected: Vec<usize> = merge
            .hunks
            .iter()
            .filter(|hunk| hunk.selected)
            .map(|hunk| hunk.index as usize)
            .filter(|index| *index < hunks.len())
            .collect();
        if selected.len() != merge.hunks.iter().filter(|hunk| hunk.selected).count() {
            return Err("a selected hunk no longer exists in the recorded diff".to_string());
        }

        let merged = apply_selected_hunks(current_bytes, &hunks, direction, &selected)
            .map_err(|error| format!("the selected hunks no longer apply safely: {error}"))?;
        let merged_hash = ContentHash::from_bytes(&merged);
        if expected_target.as_ref() != Some(&merged_hash) {
            return Err(
                "the merged content changed after the plan was computed; preview it again"
                    .to_string(),
            );
        }
        Ok(merged)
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
        let anchor =
            AnchoredRoot::open(project_root, self.config.detect_symlinks).map_err(inspect_error)?;
        let root = anchor.canonical_root().to_path_buf();
        let project_id = self.project_id_for(project_root)?;
        if id_u64(project_id.get()) != plan.project_id {
            return Err(RecoveryError::Failed {
                message: "plan belongs to a different project".to_string(),
            });
        }

        // The confirmation is bound to the reviewed plan: a fingerprint mismatch
        // refuses the apply before the lock is taken, so nothing is written and
        // no journal row is created.
        if let Some(expected) = &options.expected_fingerprint {
            let matches = *expected == plan.fingerprint.to_string()
                || *expected == plan.fingerprint.as_string();
            if !matches {
                return Ok(ApplyOutcome {
                    result: ApplyResult::Conflict,
                    operation_id: None,
                    message: "the plan changed since it was reviewed; preview it again".to_string(),
                    file_results: BTreeMap::new(),
                    conflicts: plan.conflicts.clone(),
                    safety_snapshots: BTreeMap::new(),
                });
            }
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

            let inspected = anchor.inspect(&relative, self.config.max_file_size);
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

            if let Some(merge) = file_action
                .merge
                .as_ref()
                .filter(|merge| merge.hunks.iter().any(|hunk| hunk.safe))
            {
                // Recompute the merge from the file's current content and
                // require the exact reviewed result. The plan's target hash is
                // the hash of the merged content, so a different current file or
                // a different selection fails here instead of writing a guess.
                match current.bytes() {
                    None => {
                        drift.push((
                            path.clone(),
                            "a hunk merge needs the current content but the file is missing"
                                .to_string(),
                        ));
                        continue;
                    }
                    Some(current_bytes) => {
                        match self.merge_for_apply(merge, plan.is_redo, current_bytes, &target) {
                            Ok(merged) => {
                                // The journal references snapshot hashes, and the
                                // merged content is a new object. Recording it
                                // keeps the audit trail intact and makes the
                                // written content auditable later.
                                self.snapshots.store_bytes(&merged)?;
                                self.snapshots.store_bytes(current_bytes)?;
                                target_bytes = Some(merged);
                            }
                            Err(reason) => {
                                drift.push((path.clone(), reason));
                                continue;
                            }
                        }
                    }
                }
            } else if let Some(hash) = &target {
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
                target_mode: file_action.target_mode,
                is_idempotent: file_action.is_idempotent,
                target_bytes,
                current_bytes: current.bytes().map(ToOwned::to_owned),
                journal_expected: None,
                skip_reason: None,
                restore_anyway: false,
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

        if fatal_conflict {
            let mut file_results = BTreeMap::new();
            for conflict in &conflicts {
                file_results.insert(conflict.path.clone(), FileApplyResult::Conflict);
            }
            return Ok(ApplyOutcome {
                result: ApplyResult::Conflict,
                operation_id: None,
                message: "plan contains conflicts that cannot be restored safely".to_string(),
                file_results,
                conflicts,
                safety_snapshots: BTreeMap::new(),
            });
        }

        // An explicit `Abort` on any path aborts the whole plan before any
        // write: an unresolved decision must never be guessed around.
        if let Some(path) = files.iter().find_map(|file| {
            matches!(
                options.overrides.get(&file.path),
                Some(ConflictOption::Abort)
            )
            .then(|| file.path.clone())
        }) {
            let mut file_results = BTreeMap::new();
            for file in &files {
                file_results.insert(file.path.clone(), FileApplyResult::Conflict);
            }
            return Ok(ApplyOutcome {
                result: ApplyResult::Conflict,
                operation_id: None,
                message: format!(
                    "{path} was marked Abort; the whole plan was aborted and no files were changed"
                ),
                file_results,
                conflicts,
                safety_snapshots: BTreeMap::new(),
            });
        }

        // Resolve every conflicted file on its own. A `KeepCurrent` choice only
        // skips that file; the remaining files of the plan still apply.
        let mut notes = Vec::new();
        for file in &mut files {
            if file.is_idempotent || !file.has_conflict {
                continue;
            }
            // An explicitly supplied map is authoritative: a conflicted file
            // without an entry is kept, even when the legacy global override is
            // set. The global fallback only applies when no map was supplied at
            // all.
            let resolution = match options.overrides.get(&file.path).copied() {
                Some(resolution) => resolution,
                None if options.overrides.is_empty() && options.allow_restore_anyway => {
                    ConflictOption::RestoreAnyway
                }
                None => ConflictOption::KeepCurrent,
            };

            match (resolution, file.action) {
                (ConflictOption::RestoreAnyway, FileActionType::Restore) => {
                    file.restore_anyway = true;
                }
                (ConflictOption::RestoreAnyway, FileActionType::Delete) => {
                    // Deleting content that was edited outside AgentUndo is not
                    // a recoverable action: keep the file instead.
                    file.skip_reason = Some(format!(
                        "{}: content modified outside AgentUndo is not deleted; kept and skipped \
                         (resolve manually or restore from the safety snapshot)",
                        file.path
                    ));
                }
                (ConflictOption::KeepCurrent, _) => {
                    file.skip_reason =
                        Some(format!("{}: current content kept; file skipped", file.path));
                }
                (ConflictOption::Abort, _) => {
                    // Handled above: the plan never reaches the write phase.
                }
                (ConflictOption::RestoreAnyway, _) => {}
            }
        }

        // Files that already are in their target state or were resolved to
        // "keep current" need no journal row: report them and move on.
        let mut file_results = BTreeMap::new();
        for file in &files {
            if file.is_idempotent || file.skip_reason.is_some() {
                if let Some(reason) = &file.skip_reason {
                    notes.push(reason.clone());
                }
                file_results.insert(file.path.clone(), FileApplyResult::Skipped);
            }
        }

        let has_actionable = files
            .iter()
            .any(|file| !file.is_idempotent && file.skip_reason.is_none());

        if !has_actionable {
            let mut message = "nothing to apply".to_string();
            for note in &notes {
                message.push_str(&format!("; {note}"));
            }
            return Ok(ApplyOutcome {
                result: ApplyResult::Applied,
                operation_id: None,
                message,
                file_results,
                conflicts,
                safety_snapshots: BTreeMap::new(),
            });
        }

        // A restore-anyway overwrite must be able to recover the current content:
        // store it before the journal references its hash.
        let mut safety_snapshots = BTreeMap::new();
        for file in &mut files {
            if file.is_idempotent || file.skip_reason.is_some() || !file.restore_anyway {
                continue;
            }
            let Some(bytes) = file.current_bytes.as_deref() else {
                // An absent file loses nothing when it is recreated.
                continue;
            };
            let stored = self.snapshots.store_bytes(bytes)?;
            safety_snapshots.insert(file.path.clone(), stored.hash.to_string());
            file.journal_expected = Some(stored.hash);
        }

        // Every file of the plan gets a journal row, including the ones this
        // apply will not touch. A conflict that is kept out of the write phase
        // is part of the operation's outcome: the row records the intended
        // action and the conflict, so the history and the tree can tell a
        // complete undo from one that left files behind. Without the row a
        // partially applied undo would look exactly like a complete one.
        let journal_actions: Vec<NewFileAction> = files
            .iter()
            .filter(|file| !file.is_idempotent)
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

        let partial_selections = partial_hunk_selections(plan);
        if !partial_selections.is_empty() {
            self.journal
                .mark_partial(operation_id, &partial_selections)?;
        }

        // A file the plan will not write is journaled as a conflict with its
        // exact reason, in the same operation record, before any byte changes.
        for file in &files {
            if file.is_idempotent {
                continue;
            }
            let Some(reason) = &file.skip_reason else {
                continue;
            };
            self.journal.mark_file_action_status(
                operation_id,
                &file.path,
                RecoveryFileActionStatus::Conflict,
                Some(reason),
            )?;
        }

        self.journal
            .mark_status(operation_id, RecoveryOperationStatus::Applying, None)?;

        let mut applied: Vec<AppliedChange> = Vec::new();
        let mut failure: Option<String> = None;

        for file in &files {
            if file.is_idempotent || file.skip_reason.is_some() {
                continue;
            }
            if file.action == FileActionType::KeepCurrent {
                file_results.insert(file.path.clone(), FileApplyResult::Conflict);
                continue;
            }

            match self.apply_file(&anchor, file, &mut applied) {
                Ok(result) => {
                    let status = match result {
                        FileApplyResult::Applied => RecoveryFileActionStatus::Applied,
                        FileApplyResult::Skipped => RecoveryFileActionStatus::Skipped,
                        FileApplyResult::Conflict => RecoveryFileActionStatus::Conflict,
                        FileApplyResult::Failed => RecoveryFileActionStatus::Failed,
                    };
                    // The file is already changed at this point: a journal
                    // failure must never escape before the rollback runs.
                    if let Err(error) =
                        self.journal
                            .mark_file_action_status(operation_id, &file.path, status, None)
                    {
                        file_results.insert(file.path.clone(), result);
                        failure = Some(format!(
                            "journal update failed after applying {}: {error}",
                            file.path
                        ));
                        break;
                    }
                    file_results.insert(file.path.clone(), result);
                }
                Err(error) => {
                    let message = error.to_string();
                    // Best effort only: the rollback below is mandatory whether
                    // or not this journal write succeeds.
                    if let Err(journal_error) = self.journal.mark_file_action_status(
                        operation_id,
                        &file.path,
                        RecoveryFileActionStatus::Failed,
                        Some(&message),
                    ) {
                        failure =
                            Some(format!("{message}; journal update failed: {journal_error}"));
                        file_results.insert(file.path.clone(), FileApplyResult::Failed);
                        break;
                    }
                    file_results.insert(file.path.clone(), FileApplyResult::Failed);
                    failure = Some(message);
                    break;
                }
            }
        }

        if let Some(message) = failure {
            let report = rollback(&anchor, &applied, self.config.max_file_size);
            let rolled_back = report.is_clean();
            let mut outcome_message = if rolled_back {
                format!("apply failed and was rolled back: {message}")
            } else if report.errors.is_empty() {
                format!(
                    "apply failed and the rollback left files untouched: {message}; {}",
                    report.skipped.join("; ")
                )
            } else {
                format!(
                    "{message}; rollback also failed: {}",
                    report.errors.join("; ")
                )
            };

            let status = if rolled_back {
                RecoveryOperationStatus::RolledBack
            } else {
                RecoveryOperationStatus::Failed
            };
            let mut result = if rolled_back {
                ApplyResult::RolledBack
            } else {
                ApplyResult::Failed
            };

            if let Err(error) =
                self.journal
                    .mark_status(operation_id, status, Some(&outcome_message))
            {
                // Files are already back in their previous state when the
                // rollback was clean; the journal error must not mask that.
                result = ApplyResult::Failed;
                outcome_message = if rolled_back {
                    format!(
                        "files were rolled back, but the journal could not be updated: {error}; \
                         the operation stays in the applying state and crash recovery can \
                         reconcile it"
                    )
                } else {
                    format!("{outcome_message}; the journal could not be updated: {error}")
                };
            }

            return Ok(ApplyOutcome {
                result,
                operation_id: Some(operation_id),
                message: outcome_message,
                file_results,
                conflicts,
                safety_snapshots,
            });
        }

        let mut message = format!(
            "{} applied {} file action(s)",
            if plan.is_redo { "redo" } else { "undo" },
            file_results
                .values()
                .filter(|result| **result == FileApplyResult::Applied)
                .count()
        );
        let skipped = file_results
            .values()
            .filter(|result| **result == FileApplyResult::Skipped)
            .count();
        if skipped > 0 {
            message.push_str(&format!(", {skipped} skipped"));
        }
        let conflicted = file_results
            .values()
            .filter(|result| **result == FileApplyResult::Conflict)
            .count();
        if conflicted > 0 {
            message.push_str(&format!(", {conflicted} conflict(s)"));
        }
        for note in &notes {
            message.push_str(&format!("; {note}"));
        }

        if let Err(error) =
            self.journal
                .mark_status(operation_id, RecoveryOperationStatus::Applied, None)
        {
            message.push_str(&format!(
                "; warning: the journal could not be updated after the files were applied ({error}); \
                 crash recovery will reconcile the operation"
            ));
        }

        Ok(ApplyOutcome {
            result: ApplyResult::Applied,
            operation_id: Some(operation_id),
            message,
            file_results,
            conflicts,
            safety_snapshots,
        })
    }

    fn apply_file(
        &self,
        anchor: &AnchoredRoot,
        file: &PlannedFile,
        applied: &mut Vec<AppliedChange>,
    ) -> RecoveryResult<FileApplyResult> {
        let inspected = anchor
            .inspect(&file.relative, self.config.max_file_size)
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

        match file.action {
            FileActionType::Delete => {
                let Some(bytes) = inspected.bytes() else {
                    return Ok(FileApplyResult::Skipped);
                };
                let previous = bytes.to_vec();
                let mode = inspected.mode();
                let Some(current) = inspected.hash() else {
                    return Ok(FileApplyResult::Skipped);
                };
                // Only the file is removed: the parent directory keeps its bits.
                // The anchored delete re-validates the parent and the content
                // before it unlinks, so a swapped path is never deleted.
                let removed = anchor.remove(&file.relative, &current, self.config.max_file_size);
                let record = |applied: &mut Vec<AppliedChange>| {
                    applied.push(AppliedChange::Removed {
                        path: file.path.clone(),
                        relative: file.relative.clone(),
                        previous: previous.clone(),
                        mode,
                    });
                };
                match removed {
                    Ok(()) => {
                        record(applied);
                        Ok(FileApplyResult::Applied)
                    }
                    Err(RemoveError::NotRemoved(error)) => Err(RecoveryError::Io(error)),
                    Err(error @ RemoveError::RemovedButUnverified(_)) => {
                        // The file is gone: record it first so the batch
                        // rollback re-creates it, then report the failure.
                        record(applied);
                        Err(RecoveryError::Failed {
                            message: format!("{} could not be removed safely: {error}", file.path),
                        })
                    }
                }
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

                // `inspected` is the state right before the write, which is
                // exactly the `current` input of the legacy resolution rule.
                let previous = inspected
                    .bytes()
                    .map(|bytes| (bytes.to_vec(), inspected.mode()));

                let final_mode = if self.config.preserve_permissions {
                    Some(fs_ops::resolve_restore_mode(
                        file.target_mode,
                        inspected.mode(),
                        file.target_executable,
                    ))
                } else {
                    // Disabled: keep the `0o600` bits of the temporary file.
                    None
                };

                // The destination must still hold exactly the state this file
                // was inspected in: the anchored write re-checks it against the
                // compare-and-swap expectation immediately before publishing.
                let destination = match expected.as_ref() {
                    Some(hash) => DestinationState::Hash(hash),
                    None => DestinationState::Absent,
                };

                // The staged content is verified before the rename, so a
                // mismatch never touches the destination.
                match anchor.atomic_write(
                    &file.relative,
                    target_bytes,
                    Some(target_hash),
                    destination,
                    final_mode,
                    self.config.max_file_size,
                ) {
                    Ok(()) => {}
                    Err(error) if !error.is_published() => {
                        return Err(RecoveryError::Io(error.into_io()));
                    }
                    Err(error) => {
                        // The destination is already replaced (or its final
                        // state is unknown): record it first so the batch
                        // rollback restores the previous content and bits, then
                        // report the failure.
                        applied.push(AppliedChange::Wrote {
                            path: file.path.clone(),
                            relative: file.relative.clone(),
                            previous,
                            written: ContentHash::from_bytes(target_bytes),
                        });
                        return Err(post_publish_error(&file.path, error));
                    }
                }

                // Record the change before verification so a failed verification
                // still restores the previous content and bits during rollback.
                applied.push(AppliedChange::Wrote {
                    path: file.path.clone(),
                    relative: file.relative.clone(),
                    previous,
                    written: ContentHash::from_bytes(target_bytes),
                });

                // Redundant post-rename re-check. The staged bytes were already
                // verified against the target hash before the rename, so a
                // permission error here only means the destination is now
                // unreadable (a recorded `0o000`/`0o200` target mode is legal
                // and must stay a success). Every other error still fails the
                // operation.
                match anchor.verify_hash(&file.relative, target_hash, self.config.max_file_size) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Err(RecoveryError::Failed {
                            message: format!(
                                "{} was written but its content hash does not match the target",
                                file.path
                            ),
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {}
                    Err(error) => return Err(RecoveryError::Io(error)),
                }

                if let Some(expected_mode) = final_mode {
                    // A non-Unix host reports `None` and cannot be verified.
                    if let Some(actual_mode) = anchor.mode_of(&file.relative)? {
                        let actual = actual_mode & 0o777;
                        if actual != expected_mode {
                            return Err(RecoveryError::PermissionError {
                                message: format!(
                                    "{} was written but its permission bits are {actual:04o} \
                                     instead of the resolved {expected_mode:04o}",
                                    file.path
                                ),
                            });
                        }
                    }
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
        anchor: &AnchoredRoot,
        action: &agentundo_storage::RecoveryFileActionRecord,
    ) -> RecoveryFileActionStatus {
        let relative = match normalize_relative(Path::new(&action.path)) {
            Ok(relative) => relative,
            Err(_) => return RecoveryFileActionStatus::Conflict,
        };
        // The read is anchored: a symlink or parent swap yields a rejected walk
        // (and therefore `Conflict`), never a read of attacker-chosen content.
        let current = match anchor.inspect(&relative, self.config.max_file_size) {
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
        "{} {} plan: {} change set(s), {restore} restore, {delete} delete, {skipped} already at target, {} conflict(s), {keep} blocked",
        plan.selection.kind(),
        if plan.is_redo { "redo" } else { "undo" },
        plan.change_set_ids.len(),
        plan.conflicts.len()
    )
}

/// Renders a unified-style preview from the exact diff of two byte strings.
/// Collects the hunks a plan applies out of a larger recorded change.
///
/// An operation is partial when it applies only some of the recorded hunks for a
/// file. The returned rows are the exact selection, which is what a later redo
/// replays.
fn partial_hunk_selections(plan: &UndoPlan) -> Vec<(String, usize)> {
    let mut selections = Vec::new();
    for action in plan.file_actions.values() {
        let Some(merge) = &action.merge else {
            continue;
        };
        let total = merge.hunks.len();
        let selected: Vec<usize> = merge
            .hunks
            .iter()
            .filter(|hunk| hunk.selected)
            .map(|hunk| hunk.index as usize)
            .collect();
        if selected.is_empty() || selected.len() >= total {
            continue;
        }
        for index in selected {
            selections.push((action.path.clone(), index));
        }
    }
    selections
}

/// Returns whether content looks binary and must never be line-merged.
fn is_binary_bytes(content: &[u8]) -> bool {
    content.contains(&0)
}

/// Renders one hunk as a unified diff block.
fn render_hunk(hunk: &Hunk, context_lines: usize) -> String {
    let mut rendered = String::new();
    rendered.push_str(&format!(
        "@@ -{},{} +{},{} @@\n",
        hunk.change_range.start + 1,
        hunk.before_lines.len(),
        hunk.change_range.start + 1,
        hunk.after_lines.len()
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
    rendered
}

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

/// Returns the selection with a file scope in normalized portable form and a
/// task scope trimmed.
fn canonical_selection(selection: &Selection) -> RecoveryResult<Selection> {
    match selection {
        Selection::File { path } => {
            let normalized = selection
                .normalized_file_path()
                .ok_or_else(|| RecoveryError::PathEscape { path: path.clone() })?;
            Ok(Selection::File { path: normalized })
        }
        // Storage compares task references after trimming, so the plan carries
        // the same canonical form; the preview and fingerprint then agree with
        // the change sets that were actually resolved.
        Selection::Task { task_ref } => Ok(Selection::Task {
            task_ref: task_ref.trim().to_string(),
        }),
        _ => Ok(selection.clone()),
    }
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

/// Restores every already applied change of an interrupted batch.
///
/// This intentionally always restores the real pre-operation permission bits and
/// ignores [`EngineConfig::preserve_permissions`]: unlike
/// `RecoveryEngine::apply_file`, which may deliberately leave the private
/// `0o600` bits of the staged file in place, a rollback is not a forward
/// operation. Its only job is to put back the exact state that existed before
/// the batch started, bits included.
///
/// Every read, write and delete goes through the same [`AnchoredRoot`] as the
/// forward apply, with the same pre-publish validation. A path whose parent
/// moved out of the project, was replaced by a symlink, or whose content no
/// longer matches what this batch wrote is reported and left untouched: a
/// rollback never overwrites blindly and never writes outside the project root.
/// `max_file_size` bounds every verification read, so an oversized file written
/// by somebody else is refused instead of being read into memory.
fn rollback(
    anchor: &AnchoredRoot,
    applied: &[AppliedChange],
    max_file_size: u64,
) -> RollbackReport {
    let mut report = RollbackReport::default();

    for change in applied.iter().rev() {
        match change {
            AppliedChange::Wrote {
                path,
                relative,
                previous: Some((bytes, mode)),
                written,
            } => match anchor.content_hash(relative, max_file_size) {
                Ok(Some(current)) if current == *written => {
                    restore_file(
                        anchor,
                        path,
                        relative,
                        bytes,
                        rollback_mode(*mode),
                        max_file_size,
                        &mut report,
                    );
                }
                Ok(None) => report
                    .skipped
                    .push(format!("{path} is absent and was left untouched")),
                Ok(Some(_)) => report.skipped.push(format!(
                    "{path} changed again during the batch and was left untouched"
                )),
                Err(error) => report_unverifiable(path, &error, &mut report),
            },
            AppliedChange::Wrote {
                path,
                relative,
                previous: None,
                written,
            } => match anchor.content_hash(relative, max_file_size) {
                Ok(None) => {}
                Ok(Some(current)) if current == *written => {
                    if let Err(error) = anchor.remove(relative, written, max_file_size) {
                        let error = error.into_io();
                        if error.kind() != std::io::ErrorKind::NotFound {
                            report.errors.push(format!("cannot remove {path}: {error}"));
                        }
                    }
                }
                Ok(Some(_)) => report.skipped.push(format!(
                    "{path} changed again during the batch and was left untouched"
                )),
                Err(error) => report_unverifiable(path, &error, &mut report),
            },
            AppliedChange::Removed {
                path,
                relative,
                previous,
                mode,
            } => match anchor.entry_exists(relative) {
                Ok(false) => restore_file(
                    anchor,
                    path,
                    relative,
                    previous,
                    rollback_mode(*mode),
                    max_file_size,
                    &mut report,
                ),
                Ok(true) => report.skipped.push(format!(
                    "{path} was recreated during the batch and was left untouched"
                )),
                Err(error) => report
                    .errors
                    .push(format!("cannot inspect {path}: {error}")),
            },
        }
    }

    report
}

/// Rewrites `bytes` with `mode` and re-verifies the result.
///
/// The content is verified through the staged descriptor before the rename
/// inside the anchored write, and the destination state is re-validated against
/// the content this batch left there. The read-back afterwards is a redundant
/// confirmation that is skipped, with an explicit note, when the restored bits
/// deny reading (a previous `0o000` mode is legitimate) instead of turning a
/// correct rollback into a failure.
fn restore_file(
    anchor: &AnchoredRoot,
    path: &str,
    relative: &Path,
    bytes: &[u8],
    mode: Option<u32>,
    max_file_size: u64,
    report: &mut RollbackReport,
) {
    let expected = ContentHash::from_bytes(bytes);
    // The rollback replaces the state this batch wrote, so the destination must
    // still hold exactly that state when the write publishes.
    let current = anchor.content_hash(relative, max_file_size);
    let destination = match &current {
        Ok(Some(previous)) => DestinationState::Hash(previous),
        Ok(None) => DestinationState::Absent,
        Err(error) => {
            // The destination cannot be read back: refuse instead of guessing.
            report_unverifiable(path, error, report);
            return;
        }
    };
    if let Err(error) = anchor.atomic_write(
        relative,
        bytes,
        Some(&expected),
        destination,
        mode,
        max_file_size,
    ) {
        report
            .errors
            .push(format!("cannot restore {path}: {error}"));
        return;
    }

    match anchor.verify_hash(relative, &expected, max_file_size) {
        Ok(true) => {}
        Ok(false) => report
            .errors
            .push(format!("restored content of {path} failed verification")),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            report
                .skipped
                .push(format!("cannot verify {path}: permission denied"));
        }
        Err(error) => report.errors.push(format!(
            "cannot verify the restored content of {path}: {error}"
        )),
    }
}

/// Reports a file whose content cannot be hashed during the rollback.
///
/// Such a file is never overwritten: its content could not be proven to be what
/// this batch wrote, so a refusal is reported instead of a guessed write. This
/// covers a parent directory that left the project or was replaced by a symlink
/// as much as an unreadable file.
fn report_unverifiable(path: &str, error: &std::io::Error, report: &mut RollbackReport) {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        report.skipped.push(format!(
            "cannot verify {path}: permission denied; it was left untouched"
        ));
    } else {
        report
            .errors
            .push(format!("cannot inspect {path}: {error}"));
    }
}

/// Maps a post-rename write failure to a recovery error.
///
/// The caller has already journaled the applied change, so the batch rollback
/// restores the previous content and bits in every case.
fn post_publish_error(path: &str, error: fs_ops::AtomicWriteError) -> RecoveryError {
    match error {
        // Windows has no POSIX bits to apply after the rename, so this phase
        // does not exist there and the variant is not compiled.
        #[cfg(unix)]
        fs_ops::AtomicWriteError::ModeNotApplied(source) => RecoveryError::PermissionError {
            message: format!(
                "{path} was written but its permission bits could not be applied: {source}"
            ),
        },
        fs_ops::AtomicWriteError::NotStable(source) => RecoveryError::Failed {
            message: format!(
                "{path} was published but the destination is no longer the file that was \
                 written: {source}"
            ),
        },
        _ => RecoveryError::Failed {
            message: format!("{path} was written but could not be made durable: {error}"),
        },
    }
}

/// Returns the bits a rollback write must restore.
///
/// The real pre-operation bits are put back, except for setuid/setgid/sticky:
/// a re-created file never carries a privilege bit. A non-Unix inspection
/// reports no bits, which keeps the private default of the atomic write.
fn rollback_mode(mode: Option<u32>) -> Option<u32> {
    mode.map(|mode| mode & 0o777)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Upper bound used by the rollback tests for every verification read.
    const TEST_LIMIT: u64 = 10 * 1024 * 1024;

    /// Opens the temporary directory as an anchored root.
    fn anchored(root: &Path) -> AnchoredRoot {
        AnchoredRoot::open(root, true).expect("opens the anchored root")
    }

    #[cfg(unix)]
    #[test]
    fn rollback_reports_an_unreadable_file_instead_of_overwriting_it() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("secret.txt");
        std::fs::write(&path, b"after").expect("writes the batch result");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))
            .expect("removes every access bit");

        let applied = vec![AppliedChange::Wrote {
            path: "secret.txt".to_string(),
            relative: PathBuf::from("secret.txt"),
            previous: Some((b"before".to_vec(), Some(0o600))),
            written: ContentHash::from_bytes(b"after"),
        }];

        // The current content cannot be hashed, so it cannot be proven to be
        // what this batch wrote: the file is left untouched and reported.
        let report = rollback(&anchored(temp.path()), &applied, TEST_LIMIT);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
        assert!(report.skipped[0].contains("cannot verify"));
        assert!(report.skipped[0].contains("permission denied"));

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .expect("restores access");
        assert_eq!(std::fs::read(&path).expect("reads"), b"after".to_vec());
    }

    #[cfg(unix)]
    #[test]
    fn rollback_restores_bits_that_deny_reading_and_still_completes() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("secret.txt");
        std::fs::write(&path, b"after").expect("writes the batch result");

        let applied = vec![AppliedChange::Wrote {
            path: "secret.txt".to_string(),
            relative: PathBuf::from("secret.txt"),
            previous: Some((b"before".to_vec(), Some(0o000))),
            written: ContentHash::from_bytes(b"after"),
        }];

        // The real previous bits are put back even though they deny reading; the
        // redundant read-back is reported as unverifiable, never as corruption.
        let report = rollback(&anchored(temp.path()), &applied, TEST_LIMIT);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(
            report
                .skipped
                .iter()
                .any(|note| note.contains("cannot verify") && note.contains("permission denied")),
            "{:?}",
            report.skipped
        );

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .expect("restores access");
        assert_eq!(std::fs::read(&path).expect("reads"), b"before".to_vec());
    }

    /// The post-rename failures must be reported by phase: a chmod failure is a
    /// permission error, a failed durability fsync is a plain failure. The
    /// caller journals the applied change for both, so the batch rollback runs.
    #[cfg(unix)]
    #[test]
    fn a_post_rename_failure_is_reported_by_phase() {
        let mode_error = post_publish_error(
            "src/app.txt",
            fs_ops::AtomicWriteError::ModeNotApplied(std::io::Error::from(
                std::io::ErrorKind::PermissionDenied,
            )),
        );
        assert!(
            matches!(mode_error, RecoveryError::PermissionError { .. }),
            "{mode_error}"
        );

        let durability_error = post_publish_error(
            "src/app.txt",
            fs_ops::AtomicWriteError::NotDurable(std::io::Error::from(std::io::ErrorKind::Other)),
        );
        assert!(
            matches!(durability_error, RecoveryError::Failed { .. }),
            "{durability_error}"
        );
    }

    /// A published-but-unstable write is a failure on every platform, and only
    /// a failure before the rename is reported as an untouched destination.
    #[test]
    fn a_published_write_that_is_not_stable_is_a_failure() {
        let unstable_error = post_publish_error(
            "src/app.txt",
            fs_ops::AtomicWriteError::NotStable(std::io::Error::from(std::io::ErrorKind::Other)),
        );
        assert!(
            matches!(unstable_error, RecoveryError::Failed { .. }),
            "{unstable_error}"
        );
        assert!(fs_ops::AtomicWriteError::NotStable(std::io::Error::from(
            std::io::ErrorKind::Other
        ))
        .is_published());

        let not_published = fs_ops::AtomicWriteError::NotPublished(std::io::Error::from(
            std::io::ErrorKind::PermissionDenied,
        ));
        assert!(!not_published.is_published());
    }

    #[test]
    fn rollback_skips_a_file_changed_during_the_batch() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("changed.txt");
        std::fs::write(&path, b"after").expect("writes the batch result");

        let applied = vec![AppliedChange::Wrote {
            path: "changed.txt".to_string(),
            relative: PathBuf::from("changed.txt"),
            previous: Some((b"before".to_vec(), Some(0o644))),
            written: ContentHash::from_bytes(b"after"),
        }];

        // A third party edits the file after the batch wrote it: the rollback
        // must not overwrite that edit.
        std::fs::write(&path, b"third-party edit").expect("writes the manual edit");
        let report = rollback(&anchored(temp.path()), &applied, TEST_LIMIT);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.skipped.len(), 1);
        assert!(report.skipped[0].contains("changed again"));
        assert!(!report.is_clean());
        assert_eq!(
            std::fs::read(&path).expect("reads"),
            b"third-party edit".to_vec()
        );

        // When nothing else touched the file, the previous bytes are restored.
        std::fs::write(&path, b"after").expect("restores the batch result");
        let report = rollback(&anchored(temp.path()), &applied, TEST_LIMIT);
        assert!(report.is_clean(), "{:?}", report.errors);
        assert_eq!(std::fs::read(&path).expect("reads"), b"before".to_vec());
    }
}
