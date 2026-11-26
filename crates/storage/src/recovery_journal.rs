// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: recovery_journal.rs
// Author: Ahmet Kiremitci
// Description: SQLite-backed recovery journal for undo/redo operations and crash recovery

//! Persistence for the recovery journal.
//!
//! Every selective undo/redo the recovery engine performs is recorded in two
//! tables created by migration 002:
//!
//! - `recovery_operations` holds one row per planned operation and its
//!   lifecycle state (`planned` → `applying` → `applied` / `failed` /
//!   `rolled_back`), so a crash can be reconciled on the next start.
//! - `recovery_file_actions` holds one row per file action inside an operation
//!   and its per-file outcome (`pending`, `applied`, `skipped`, `conflict`,
//!   `failed`).
//!
//! [`SqliteRecoveryJournalStore`] is the only writer of these tables. Callers
//! never see SQL: they pass typed values in and get typed records back, and
//! constraint violations surface as [`StorageError`] instead of raw
//! `rusqlite` errors.

use std::path::Path;

use agentundo_core::path::{normalize_relative, to_portable_string};
use agentundo_core::{ChangeSetId, ContentHash, ProjectId, Timestamp};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

const OPERATION_COLUMNS: &str = "SELECT id, project_id, kind, scope_json, status, fingerprint, \
     target_change_set_id, redo_of, created_at, started_at, finished_at, error_message, partial \
     FROM recovery_operations";

const FILE_ACTION_COLUMNS: &str = "SELECT id, recovery_operation_id, path, action, \
     expected_current_hash, target_hash, status, conflict_reason, applied_at \
     FROM recovery_file_actions";

/// Direction of a journaled recovery operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryOperationKind {
    /// Reverts a previous change set.
    Undo,
    /// Re-applies a previously undone change set.
    Redo,
}

impl RecoveryOperationKind {
    /// Stable text stored in the `kind` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Undo => "undo",
            Self::Redo => "redo",
        }
    }

    /// Parses the text stored in the `kind` column.
    pub fn parse(value: &str) -> StorageResult<Self> {
        match value {
            "undo" => Ok(Self::Undo),
            "redo" => Ok(Self::Redo),
            other => Err(StorageError::InvalidInput {
                message: format!("unknown recovery operation kind: {other}"),
            }),
        }
    }
}

/// Lifecycle state of a recovery operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryOperationStatus {
    /// The plan is recorded but nothing has been written to disk yet.
    Planned,
    /// File actions are being applied.
    Applying,
    /// Every file action finished successfully.
    Applied,
    /// The operation stopped with an error.
    Failed,
    /// Already applied file actions were reverted.
    RolledBack,
}

impl RecoveryOperationStatus {
    /// Stable text stored in the `status` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Applying => "applying",
            Self::Applied => "applied",
            Self::Failed => "failed",
            Self::RolledBack => "rolled_back",
        }
    }

    /// Parses the text stored in the `status` column.
    pub fn parse(value: &str) -> StorageResult<Self> {
        match value {
            "planned" => Ok(Self::Planned),
            "applying" => Ok(Self::Applying),
            "applied" => Ok(Self::Applied),
            "failed" => Ok(Self::Failed),
            "rolled_back" => Ok(Self::RolledBack),
            other => Err(StorageError::InvalidInput {
                message: format!("unknown recovery operation status: {other}"),
            }),
        }
    }

    /// Returns whether the operation reached a final state.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Applied | Self::Failed | Self::RolledBack)
    }
}

/// Action applied to a single file by a recovery operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryFileActionKind {
    /// Write the target snapshot content to the path.
    Restore,
    /// Remove the path from the project.
    Delete,
    /// Move the path to a new location.
    Rename,
}

impl RecoveryFileActionKind {
    /// Stable text stored in the `action` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Restore => "restore",
            Self::Delete => "delete",
            Self::Rename => "rename",
        }
    }

    /// Parses the text stored in the `action` column.
    pub fn parse(value: &str) -> StorageResult<Self> {
        match value {
            "restore" => Ok(Self::Restore),
            "delete" => Ok(Self::Delete),
            "rename" => Ok(Self::Rename),
            other => Err(StorageError::InvalidInput {
                message: format!("unknown recovery file action: {other}"),
            }),
        }
    }
}

/// Outcome of a single file action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryFileActionStatus {
    /// Not attempted yet.
    Pending,
    /// Written successfully.
    Applied,
    /// Intentionally left untouched (for example the file was already at the
    /// target state).
    Skipped,
    /// The on-disk content did not match `expected_current_hash`.
    Conflict,
    /// The write failed.
    Failed,
}

impl RecoveryFileActionStatus {
    /// Stable text stored in the `status` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Applied => "applied",
            Self::Skipped => "skipped",
            Self::Conflict => "conflict",
            Self::Failed => "failed",
        }
    }

    /// Parses the text stored in the `status` column.
    pub fn parse(value: &str) -> StorageResult<Self> {
        match value {
            "pending" => Ok(Self::Pending),
            "applied" => Ok(Self::Applied),
            "skipped" => Ok(Self::Skipped),
            "conflict" => Ok(Self::Conflict),
            "failed" => Ok(Self::Failed),
            other => Err(StorageError::InvalidInput {
                message: format!("unknown recovery file action status: {other}"),
            }),
        }
    }
}

/// A recovery operation that has not been persisted yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewRecoveryOperation {
    /// Project the operation belongs to; must be registered.
    pub project_id: ProjectId,
    /// Whether this operation undoes or redoes a change set.
    pub kind: RecoveryOperationKind,
    /// JSON description of the selected scope (agent, session, operation, file).
    pub scope_json: String,
    /// Digest of the plan summary used to detect stale plans.
    pub fingerprint: String,
    /// Change set this operation targets, when it targets exactly one.
    pub target_change_set_id: Option<ChangeSetId>,
    /// Journaled operation this redo reverts, when this is a redo.
    pub redo_of: Option<u64>,
}

/// A file action that has not been persisted yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFileAction {
    /// Project-relative path; validated and normalized before storage.
    pub path: String,
    /// Action to perform on the path.
    pub action: RecoveryFileActionKind,
    /// Hash the file must have before the action runs; `None` means absent.
    pub expected_current_hash: Option<ContentHash>,
    /// Hash to restore to; `None` means the action removes the file.
    pub target_hash: Option<ContentHash>,
}

/// A persisted file action, mirroring `recovery_file_actions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryFileActionRecord {
    /// Row identifier.
    pub id: u64,
    /// Owning recovery operation.
    pub operation_id: u64,
    /// Project-relative path, stored in portable form.
    pub path: String,
    /// Action to perform on the path.
    pub action: RecoveryFileActionKind,
    /// Hash expected before the action runs.
    pub expected_current_hash: Option<ContentHash>,
    /// Hash to restore to.
    pub target_hash: Option<ContentHash>,
    /// Current per-file outcome.
    pub status: RecoveryFileActionStatus,
    /// Explanation recorded when the status is `conflict`.
    pub conflict_reason: Option<String>,
    /// When the action was applied.
    pub applied_at: Option<Timestamp>,
}

/// A persisted recovery operation together with its file actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryOperationRecord {
    /// Row identifier, also the identifier callers use in the API.
    pub id: u64,
    /// Project the operation belongs to.
    pub project_id: ProjectId,
    /// Undo or redo.
    pub kind: RecoveryOperationKind,
    /// JSON description of the selected scope.
    pub scope_json: String,
    /// Current lifecycle state.
    pub status: RecoveryOperationStatus,
    /// Digest of the plan summary.
    pub fingerprint: String,
    /// Change set this operation targets, when any.
    pub target_change_set_id: Option<ChangeSetId>,
    /// Journaled operation this redo reverts, when any.
    pub redo_of: Option<u64>,
    /// When the operation was planned.
    pub created_at: Timestamp,
    /// When the operation started writing to disk.
    pub started_at: Option<Timestamp>,
    /// When the operation reached a terminal state.
    pub finished_at: Option<Timestamp>,
    /// Failure or rollback explanation.
    pub error_message: Option<String>,
    /// Whether only a subset of hunks was applied.
    ///
    /// A partial undo does not move a change set to "fully undone": the
    /// remaining hunks are still undoable, and a redo targets exactly the
    /// recorded hunk selection.
    pub partial: bool,
    /// File actions of this operation, ordered by insertion.
    pub file_actions: Vec<RecoveryFileActionRecord>,
}

/// SQLite-backed recovery journal store.
///
/// The handle clones the shared [`Database`], so it is cheap to create and safe
/// to call from multiple threads. All methods serialize through the database
/// connection mutex; multi-statement writes use an immediate transaction so a
/// partially written operation can never be observed.
#[derive(Clone)]
pub struct SqliteRecoveryJournalStore {
    database: Database,
}

impl SqliteRecoveryJournalStore {
    /// Creates a journal store that uses the given database handle.
    pub fn new(database: &Database) -> Self {
        Self {
            database: database.clone(),
        }
    }

    /// Records a planned operation and returns its identifier.
    ///
    /// The operation is inserted in the `planned` state; no file action has
    /// been attempted yet.
    pub fn create_operation(&self, operation: NewRecoveryOperation) -> StorageResult<u64> {
        self.database
            .with_connection(|connection| insert_operation(connection, &operation))
    }

    /// Records a planned operation together with all of its file actions.
    ///
    /// The insert is atomic: either the operation and every action exist, or
    /// nothing is written. The recovery engine uses this to journal a plan in
    /// a single durable step before touching the filesystem.
    pub fn create_operation_with_actions(
        &self,
        operation: NewRecoveryOperation,
        actions: &[NewFileAction],
    ) -> StorageResult<u64> {
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let operation_id = insert_operation(&transaction, &operation)?;
            let operation_id_sql = sql_id(operation_id, "recovery operation")?;
            for action in actions {
                insert_file_action(&transaction, operation_id_sql, action)?;
            }
            transaction.commit()?;
            Ok(operation_id)
        })
    }

    /// Records the hunk subset of a partial operation.
    ///
    /// The flag and the hunk rows are written in one transaction, so a redo can
    /// never observe a partial operation without knowing which hunks it moved.
    /// An empty selection is rejected: an operation that applied nothing must
    /// stay a full (or unset) operation.
    pub fn mark_partial(
        &self,
        operation_id: u64,
        selections: &[(String, usize)],
    ) -> StorageResult<()> {
        if selections.is_empty() {
            return Err(StorageError::InvalidInput {
                message: "a partial recovery operation requires at least one hunk".to_string(),
            });
        }
        let operation_id_sql = sql_id(operation_id, "recovery operation")?;
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let updated = transaction.execute(
                "UPDATE recovery_operations SET partial = 1 WHERE id = ?1",
                [operation_id_sql],
            )?;
            if updated == 0 {
                return Err(StorageError::NotFound {
                    entity: "recovery operation",
                    id: operation_id.to_string(),
                });
            }
            for (path, index) in selections {
                let stored_path = normalize_action_path(path)?;
                let index = i64::try_from(*index).map_err(|_| StorageError::InvalidInput {
                    message: format!("hunk index {index} does not fit in storage"),
                })?;
                transaction.execute(
                    "INSERT OR IGNORE INTO recovery_hunk_selections
                        (recovery_operation_id, path, hunk_index)
                     VALUES (?1, ?2, ?3)",
                    params![operation_id_sql, stored_path, index],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
    }

    /// Returns the recorded hunk selection of an operation, ordered by path and
    /// index.
    pub fn hunk_selections(&self, operation_id: u64) -> StorageResult<Vec<(String, usize)>> {
        let operation_id_sql = sql_id(operation_id, "recovery operation")?;
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT path, hunk_index FROM recovery_hunk_selections
                 WHERE recovery_operation_id = ?1
                 ORDER BY path, hunk_index",
            )?;
            let rows = statement.query_map([operation_id_sql], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            let mut selections = Vec::new();
            for row in rows {
                let (path, index) = row?;
                let index = usize::try_from(index).map_err(|_| StorageError::Corrupted {
                    message: format!("stored hunk index is negative: {index}"),
                })?;
                selections.push((path, index));
            }
            Ok(selections)
        })
    }

    /// Adds a pending file action to an existing operation.
    pub fn add_file_action(&self, operation_id: u64, action: NewFileAction) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            let operation_id = sql_id(operation_id, "recovery operation")?;
            ensure_operation_exists(connection, operation_id)?;
            insert_file_action(connection, operation_id, &action)?;
            Ok(())
        })
    }

    /// Moves an operation to `status` and maintains its lifecycle timestamps.
    ///
    /// `started_at` is set the first time the operation enters `applying`, and
    /// `finished_at` is set when it reaches a terminal state. Passing `None`
    /// for `error_message` keeps any previously recorded message.
    pub fn mark_status(
        &self,
        operation_id: u64,
        status: RecoveryOperationStatus,
        error_message: Option<&str>,
    ) -> StorageResult<()> {
        let operation_id = sql_id(operation_id, "recovery operation")?;
        let now = Timestamp::now().as_millis();
        let started_at = (status == RecoveryOperationStatus::Applying).then_some(now);
        let finished_at = status.is_terminal().then_some(now);

        self.database.with_connection(|connection| {
            let updated = connection.execute(
                "UPDATE recovery_operations
                 SET status = ?2,
                     started_at = CASE WHEN ?3 IS NULL THEN started_at ELSE COALESCE(started_at, ?3) END,
                     finished_at = CASE WHEN ?4 IS NULL THEN finished_at ELSE ?4 END,
                     error_message = CASE WHEN ?5 IS NULL THEN error_message ELSE ?5 END
                 WHERE id = ?1",
                params![operation_id, status.as_str(), started_at, finished_at, error_message],
            )?;

            if updated == 0 {
                return Err(StorageError::NotFound {
                    entity: "recovery operation",
                    id: operation_id.to_string(),
                });
            }
            Ok(())
        })
    }

    /// Updates the outcome of a single file action.
    ///
    /// `applied_at` is recorded the first time the action reaches `applied`.
    /// Passing `None` for `conflict_reason` keeps any previously recorded
    /// reason.
    pub fn mark_file_action_status(
        &self,
        operation_id: u64,
        path: &str,
        status: RecoveryFileActionStatus,
        conflict_reason: Option<&str>,
    ) -> StorageResult<()> {
        let operation_id = sql_id(operation_id, "recovery operation")?;
        let stored_path = normalize_action_path(path)?;
        let now = Timestamp::now().as_millis();
        let applied_at = (status == RecoveryFileActionStatus::Applied).then_some(now);

        self.database.with_connection(|connection| {
            let updated = connection.execute(
                "UPDATE recovery_file_actions
                 SET status = ?3,
                     conflict_reason = CASE WHEN ?4 IS NULL THEN conflict_reason ELSE ?4 END,
                     applied_at = CASE WHEN ?5 IS NULL THEN applied_at ELSE COALESCE(applied_at, ?5) END
                 WHERE recovery_operation_id = ?1 AND path = ?2",
                params![operation_id, stored_path, status.as_str(), conflict_reason, applied_at],
            )?;

            if updated == 0 {
                return Err(StorageError::NotFound {
                    entity: "recovery file action",
                    id: format!("{operation_id}:{stored_path}"),
                });
            }
            Ok(())
        })
    }

    /// Loads an operation and its file actions.
    ///
    /// Returns `None` when the identifier is unknown.
    pub fn get_operation(
        &self,
        operation_id: u64,
    ) -> StorageResult<Option<RecoveryOperationRecord>> {
        let operation_id = sql_id(operation_id, "recovery operation")?;
        self.database.with_connection(|connection| {
            let row = connection
                .query_row(
                    &format!("{OPERATION_COLUMNS} WHERE id = ?1"),
                    [operation_id],
                    OperationRow::read,
                )
                .optional()?;

            let Some(row) = row else {
                return Ok(None);
            };
            Ok(Some(with_file_actions(connection, row)?))
        })
    }

    /// Loads every operation currently in `status`, oldest first.
    ///
    /// Crash recovery calls this with `applying` to find operations that were
    /// interrupted by a process exit.
    pub fn operations_by_status(
        &self,
        status: RecoveryOperationStatus,
    ) -> StorageResult<Vec<RecoveryOperationRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(&format!(
                "{OPERATION_COLUMNS} WHERE status = ?1 ORDER BY created_at ASC, id ASC"
            ))?;
            let rows = statement.query_map([status.as_str()], OperationRow::read)?;
            let mut operations = Vec::new();
            for row in rows {
                operations.push(with_file_actions(connection, row?)?);
            }
            Ok(operations)
        })
    }

    /// Loads the newest operations of a project, newest first.
    ///
    /// `limit` bounds the result for history views; `0` returns nothing.
    pub fn list_recent_operations(
        &self,
        project_id: ProjectId,
        limit: usize,
    ) -> StorageResult<Vec<RecoveryOperationRecord>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        if limit == 0 {
            return Ok(Vec::new());
        }

        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(&format!(
                "{OPERATION_COLUMNS} WHERE project_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2"
            ))?;
            let rows = statement.query_map(params![project_id.get(), limit], OperationRow::read)?;
            let mut operations = Vec::new();
            for row in rows {
                operations.push(with_file_actions(connection, row?)?);
            }
            Ok(operations)
        })
    }
}

/// Raw column values of `recovery_operations`, before domain validation.
struct OperationRow {
    id: i64,
    project_id: i64,
    kind: String,
    scope_json: String,
    status: String,
    fingerprint: String,
    target_change_set_id: Option<i64>,
    redo_of: Option<i64>,
    created_at: i64,
    started_at: Option<i64>,
    finished_at: Option<i64>,
    error_message: Option<String>,
    partial: i64,
}

impl OperationRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            project_id: row.get(1)?,
            kind: row.get(2)?,
            scope_json: row.get(3)?,
            status: row.get(4)?,
            fingerprint: row.get(5)?,
            target_change_set_id: row.get(6)?,
            redo_of: row.get(7)?,
            created_at: row.get(8)?,
            started_at: row.get(9)?,
            finished_at: row.get(10)?,
            error_message: row.get(11)?,
            partial: row.get(12)?,
        })
    }
}

/// Raw column values of `recovery_file_actions`, before domain validation.
struct FileActionRow {
    id: i64,
    operation_id: i64,
    path: String,
    action: String,
    expected_current_hash: Option<String>,
    target_hash: Option<String>,
    status: String,
    conflict_reason: Option<String>,
    applied_at: Option<i64>,
}

impl FileActionRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            operation_id: row.get(1)?,
            path: row.get(2)?,
            action: row.get(3)?,
            expected_current_hash: row.get(4)?,
            target_hash: row.get(5)?,
            status: row.get(6)?,
            conflict_reason: row.get(7)?,
            applied_at: row.get(8)?,
        })
    }
}

fn insert_operation(
    connection: &Connection,
    operation: &NewRecoveryOperation,
) -> StorageResult<u64> {
    if operation.scope_json.trim().is_empty() {
        return Err(StorageError::InvalidInput {
            message: "recovery operation scope must not be empty".to_string(),
        });
    }
    if operation.fingerprint.trim().is_empty() {
        return Err(StorageError::InvalidInput {
            message: "recovery operation fingerprint must not be empty".to_string(),
        });
    }

    let redo_of = match operation.redo_of {
        Some(redo_of) => Some(sql_id(redo_of, "recovery operation")?),
        None => None,
    };

    connection
        .execute(
            "INSERT INTO recovery_operations
                (project_id, kind, scope_json, status, fingerprint, target_change_set_id, redo_of, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                operation.project_id.get(),
                operation.kind.as_str(),
                operation.scope_json,
                RecoveryOperationStatus::Planned.as_str(),
                operation.fingerprint,
                operation.target_change_set_id.map(ChangeSetId::get),
                redo_of,
                Timestamp::now().as_millis(),
            ],
        )
        .map_err(|error| map_constraint(error, "cannot record recovery operation"))?;

    u64::try_from(connection.last_insert_rowid()).map_err(|_| StorageError::Corrupted {
        message: "inserted recovery operation id is out of range".to_string(),
    })
}

fn insert_file_action(
    connection: &Connection,
    operation_id: i64,
    action: &NewFileAction,
) -> StorageResult<()> {
    let path = normalize_action_path(&action.path)?;
    let expected_current_hash = action
        .expected_current_hash
        .as_ref()
        .map(ContentHash::as_str);
    let target_hash = action.target_hash.as_ref().map(ContentHash::as_str);

    connection
        .execute(
            "INSERT INTO recovery_file_actions
                (recovery_operation_id, path, action, expected_current_hash, target_hash, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                operation_id,
                path,
                action.action.as_str(),
                expected_current_hash,
                target_hash,
                RecoveryFileActionStatus::Pending.as_str(),
            ],
        )
        .map_err(|error| map_constraint(error, "cannot record recovery file action"))?;

    Ok(())
}

fn with_file_actions(
    connection: &Connection,
    row: OperationRow,
) -> StorageResult<RecoveryOperationRecord> {
    let mut record = operation_from_row(row)?;
    record.file_actions = load_file_actions(connection, record.id)?;
    Ok(record)
}

fn load_file_actions(
    connection: &Connection,
    operation_id: u64,
) -> StorageResult<Vec<RecoveryFileActionRecord>> {
    let operation_id = i64::try_from(operation_id).map_err(|_| StorageError::Corrupted {
        message: "stored recovery operation id is out of range".to_string(),
    })?;

    let mut statement = connection.prepare(&format!(
        "{FILE_ACTION_COLUMNS} WHERE recovery_operation_id = ?1 ORDER BY id ASC"
    ))?;
    let rows = statement.query_map([operation_id], FileActionRow::read)?;

    let mut actions = Vec::new();
    for row in rows {
        actions.push(file_action_from_row(row?)?);
    }
    Ok(actions)
}

fn operation_from_row(row: OperationRow) -> StorageResult<RecoveryOperationRecord> {
    Ok(RecoveryOperationRecord {
        id: stored_id(row.id, "recovery operation")?,
        project_id: ProjectId::new(row.project_id).map_err(|error| StorageError::Corrupted {
            message: format!("stored recovery operation project id is invalid: {error}"),
        })?,
        kind: parse_stored(
            RecoveryOperationKind::parse(&row.kind),
            "recovery operation kind",
            &row.kind,
        )?,
        scope_json: row.scope_json,
        status: parse_stored(
            RecoveryOperationStatus::parse(&row.status),
            "recovery operation status",
            &row.status,
        )?,
        fingerprint: row.fingerprint,
        target_change_set_id: row
            .target_change_set_id
            .map(|id| {
                ChangeSetId::new(id).map_err(|error| StorageError::Corrupted {
                    message: format!("stored target change set id is invalid: {error}"),
                })
            })
            .transpose()?,
        redo_of: row
            .redo_of
            .map(|id| stored_id(id, "redo_of recovery operation"))
            .transpose()?,
        created_at: stored_timestamp(Some(row.created_at), "recovery operation created_at")?
            .ok_or_else(|| StorageError::Corrupted {
                message: "stored recovery operation is missing created_at".to_string(),
            })?,
        started_at: stored_timestamp(row.started_at, "recovery operation started_at")?,
        finished_at: stored_timestamp(row.finished_at, "recovery operation finished_at")?,
        error_message: row.error_message,
        partial: row.partial != 0,
        file_actions: Vec::new(),
    })
}

fn file_action_from_row(row: FileActionRow) -> StorageResult<RecoveryFileActionRecord> {
    Ok(RecoveryFileActionRecord {
        id: stored_id(row.id, "recovery file action")?,
        operation_id: stored_id(row.operation_id, "recovery operation")?,
        path: row.path,
        action: parse_stored(
            RecoveryFileActionKind::parse(&row.action),
            "recovery file action",
            &row.action,
        )?,
        expected_current_hash: parse_stored_hash(
            row.expected_current_hash,
            "recovery file action expected_current_hash",
        )?,
        target_hash: parse_stored_hash(row.target_hash, "recovery file action target_hash")?,
        status: parse_stored(
            RecoveryFileActionStatus::parse(&row.status),
            "recovery file action status",
            &row.status,
        )?,
        conflict_reason: row.conflict_reason,
        applied_at: stored_timestamp(row.applied_at, "recovery file action applied_at")?,
    })
}

fn ensure_operation_exists(connection: &Connection, operation_id: i64) -> StorageResult<()> {
    let found: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM recovery_operations WHERE id = ?1)",
        [operation_id],
        |row| row.get(0),
    )?;

    if found {
        Ok(())
    } else {
        Err(StorageError::NotFound {
            entity: "recovery operation",
            id: operation_id.to_string(),
        })
    }
}

/// Normalizes a project-relative path into the portable form stored in SQL.
fn normalize_action_path(path: &str) -> StorageResult<String> {
    let normalized =
        normalize_relative(Path::new(path)).map_err(|error| StorageError::InvalidInput {
            message: error.to_string(),
        })?;
    Ok(to_portable_string(&normalized))
}

/// Converts an identifier provided by a caller into its SQLite representation.
fn sql_id(value: u64, entity: &str) -> StorageResult<i64> {
    i64::try_from(value).map_err(|_| StorageError::InvalidInput {
        message: format!("{entity} id is out of range: {value}"),
    })
}

/// Converts a stored identifier, rejecting values SQLite accepted but the
/// domain does not.
fn stored_id(value: i64, entity: &str) -> StorageResult<u64> {
    if value <= 0 {
        return Err(StorageError::Corrupted {
            message: format!("stored {entity} id is not positive: {value}"),
        });
    }
    u64::try_from(value).map_err(|_| StorageError::Corrupted {
        message: format!("stored {entity} id is out of range: {value}"),
    })
}

fn stored_timestamp(value: Option<i64>, field: &str) -> StorageResult<Option<Timestamp>> {
    value
        .map(|millis| {
            Timestamp::from_millis(millis).map_err(|error| StorageError::Corrupted {
                message: format!("stored {field} is invalid: {error}"),
            })
        })
        .transpose()
}

fn parse_stored<T>(parsed: StorageResult<T>, field: &str, raw: &str) -> StorageResult<T> {
    parsed.map_err(|_| StorageError::Corrupted {
        message: format!("stored {field} is invalid: {raw}"),
    })
}

fn parse_stored_hash(value: Option<String>, field: &str) -> StorageResult<Option<ContentHash>> {
    value
        .map(|hash| {
            ContentHash::parse(&hash).map_err(|error| StorageError::Corrupted {
                message: format!("stored {field} is invalid: {error}"),
            })
        })
        .transpose()
}

/// Maps SQLite constraint violations onto a domain error.
///
/// A violated `CHECK`, `UNIQUE` or `FOREIGN KEY` constraint means the caller's
/// request conflicts with the journal's invariants (or with an unregistered
/// project / snapshot), never that the sender sent malformed SQL.
fn map_constraint(error: rusqlite::Error, context: &str) -> StorageError {
    if let rusqlite::Error::SqliteFailure(failure, message) = &error {
        if failure.code == rusqlite::ErrorCode::ConstraintViolation {
            let detail = message
                .clone()
                .unwrap_or_else(|| format!("sqlite constraint code {}", failure.extended_code));
            return StorageError::Conflict {
                message: format!("{context}: {detail}"),
            };
        }
    }
    StorageError::from(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT_ID: i64 = 1;

    fn journal() -> SqliteRecoveryJournalStore {
        let database = Database::open_in_memory().expect("in-memory database");
        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO projects (id, name, root_path, created_at, updated_at) VALUES (1, 'demo', '/work/demo', 0, 0)",
                    [],
                )?;
                Ok(())
            })
            .expect("project");
        SqliteRecoveryJournalStore::new(&database)
    }

    fn project_id() -> ProjectId {
        ProjectId::new(PROJECT_ID).expect("valid project id")
    }

    fn new_operation(kind: RecoveryOperationKind) -> NewRecoveryOperation {
        NewRecoveryOperation {
            project_id: project_id(),
            kind,
            scope_json: "{\"agent\":\"codex\"}".to_string(),
            fingerprint: "fingerprint-1".to_string(),
            target_change_set_id: None,
            redo_of: None,
        }
    }

    fn new_action(path: &str, action: RecoveryFileActionKind) -> NewFileAction {
        NewFileAction {
            path: path.to_string(),
            action,
            expected_current_hash: None,
            target_hash: None,
        }
    }

    #[test]
    fn create_and_read_round_trip() {
        let store = journal();
        let operation_id = store
            .create_operation(new_operation(RecoveryOperationKind::Undo))
            .expect("creates operation");
        assert!(operation_id > 0);

        store
            .add_file_action(
                operation_id,
                new_action("src/lib.rs", RecoveryFileActionKind::Restore),
            )
            .expect("adds restore action");
        store
            .add_file_action(
                operation_id,
                new_action("src/old.rs", RecoveryFileActionKind::Delete),
            )
            .expect("adds delete action");

        let record = store
            .get_operation(operation_id)
            .expect("reads")
            .expect("present");

        assert_eq!(record.id, operation_id);
        assert_eq!(record.project_id, project_id());
        assert_eq!(record.kind, RecoveryOperationKind::Undo);
        assert_eq!(record.status, RecoveryOperationStatus::Planned);
        assert_eq!(record.scope_json, "{\"agent\":\"codex\"}");
        assert_eq!(record.fingerprint, "fingerprint-1");
        assert_eq!(record.target_change_set_id, None);
        assert_eq!(record.redo_of, None);
        assert!(record.created_at.as_millis() > 0);
        assert_eq!(record.started_at, None);
        assert_eq!(record.finished_at, None);
        assert_eq!(record.error_message, None);

        assert_eq!(record.file_actions.len(), 2);
        let restore = &record.file_actions[0];
        assert_eq!(restore.operation_id, operation_id);
        assert_eq!(restore.path, "src/lib.rs");
        assert_eq!(restore.action, RecoveryFileActionKind::Restore);
        assert_eq!(restore.status, RecoveryFileActionStatus::Pending);
        assert_eq!(restore.applied_at, None);
        assert_eq!(restore.conflict_reason, None);

        let delete = &record.file_actions[1];
        assert_eq!(delete.path, "src/old.rs");
        assert_eq!(delete.action, RecoveryFileActionKind::Delete);
    }

    #[test]
    fn hashes_are_stored_and_returned() {
        let store = journal();
        let operation_id = store
            .create_operation(new_operation(RecoveryOperationKind::Redo))
            .expect("creates operation");

        let before = ContentHash::from_bytes(b"before");
        let after = ContentHash::from_bytes(b"after");
        store
            .database
            .with_connection(|connection| {
                for hash in [&before, &after] {
                    connection.execute(
                        "INSERT OR IGNORE INTO snapshots (hash, size, created_at) VALUES (?1, 0, 0)",
                        [hash.as_str()],
                    )?;
                }
                Ok(())
            })
            .expect("snapshots");

        store
            .add_file_action(
                operation_id,
                NewFileAction {
                    path: "./src/./lib.rs".to_string(),
                    action: RecoveryFileActionKind::Restore,
                    expected_current_hash: Some(before.clone()),
                    target_hash: Some(after.clone()),
                },
            )
            .expect("adds action");

        let record = store
            .get_operation(operation_id)
            .expect("reads")
            .expect("present");
        let action = &record.file_actions[0];
        // `..`-free relative paths are normalized and stored portably.
        assert_eq!(action.path, "src/lib.rs");
        assert_eq!(action.expected_current_hash, Some(before));
        assert_eq!(action.target_hash, Some(after));
    }

    #[test]
    fn status_transitions_maintain_lifecycle_timestamps() {
        let store = journal();
        let operation_id = store
            .create_operation(new_operation(RecoveryOperationKind::Undo))
            .expect("creates operation");

        store
            .mark_status(operation_id, RecoveryOperationStatus::Applying, None)
            .expect("starts");
        let applying = store
            .get_operation(operation_id)
            .expect("reads")
            .expect("present");
        assert_eq!(applying.status, RecoveryOperationStatus::Applying);
        let started_at = applying.started_at.expect("started_at is recorded");
        assert_eq!(applying.finished_at, None);

        // Re-entering `applying` keeps the first start timestamp.
        store
            .mark_status(operation_id, RecoveryOperationStatus::Applying, None)
            .expect("starts again");
        let again = store
            .get_operation(operation_id)
            .expect("reads")
            .expect("present");
        assert_eq!(again.started_at, Some(started_at));

        store
            .mark_status(operation_id, RecoveryOperationStatus::Applied, None)
            .expect("finishes");
        let applied = store
            .get_operation(operation_id)
            .expect("reads")
            .expect("present");
        assert_eq!(applied.status, RecoveryOperationStatus::Applied);
        assert_eq!(applied.started_at, Some(started_at));
        let finished_at = applied.finished_at.expect("finished_at is recorded");
        assert!(finished_at >= started_at);

        // A failure records its reason and is terminal too.
        store
            .create_operation(new_operation(RecoveryOperationKind::Redo))
            .expect("second operation");
        store
            .mark_status(2, RecoveryOperationStatus::Failed, Some("disk full"))
            .expect("fails");
        let failed = store.get_operation(2).expect("reads").expect("present");
        assert_eq!(failed.status, RecoveryOperationStatus::Failed);
        assert_eq!(failed.error_message.as_deref(), Some("disk full"));
        assert!(failed.finished_at.is_some());
    }

    #[test]
    fn per_file_status_updates_record_timestamps_and_conflicts() {
        let store = journal();
        let operation_id = store
            .create_operation(new_operation(RecoveryOperationKind::Undo))
            .expect("creates operation");
        store
            .add_file_action(
                operation_id,
                new_action("src/lib.rs", RecoveryFileActionKind::Restore),
            )
            .expect("adds action");
        store
            .add_file_action(
                operation_id,
                new_action("src/other.rs", RecoveryFileActionKind::Restore),
            )
            .expect("adds action");

        store
            .mark_file_action_status(
                operation_id,
                "src/lib.rs",
                RecoveryFileActionStatus::Applied,
                None,
            )
            .expect("applies");
        store
            .mark_file_action_status(
                operation_id,
                "./src/./other.rs",
                RecoveryFileActionStatus::Conflict,
                Some("expected hash does not match the file on disk"),
            )
            .expect("conflicts");

        let record = store
            .get_operation(operation_id)
            .expect("reads")
            .expect("present");
        let applied = &record.file_actions[0];
        assert_eq!(applied.status, RecoveryFileActionStatus::Applied);
        assert!(applied.applied_at.is_some());
        assert_eq!(applied.conflict_reason, None);

        let conflicted = &record.file_actions[1];
        assert_eq!(conflicted.status, RecoveryFileActionStatus::Conflict);
        assert_eq!(
            conflicted.conflict_reason.as_deref(),
            Some("expected hash does not match the file on disk")
        );
        assert_eq!(conflicted.applied_at, None);
    }

    #[test]
    fn operations_by_status_filters_and_orders() {
        let store = journal();
        for kind in [RecoveryOperationKind::Undo, RecoveryOperationKind::Undo] {
            store
                .create_operation(new_operation(kind))
                .expect("creates");
        }
        store
            .create_operation(new_operation(RecoveryOperationKind::Redo))
            .expect("creates");
        store
            .mark_status(3, RecoveryOperationStatus::Applying, None)
            .expect("starts");

        let applying = store
            .operations_by_status(RecoveryOperationStatus::Applying)
            .expect("filters");
        assert_eq!(applying.len(), 1);
        assert_eq!(applying[0].id, 3);

        let planned = store
            .operations_by_status(RecoveryOperationStatus::Planned)
            .expect("filters");
        assert_eq!(
            planned.iter().map(|record| record.id).collect::<Vec<_>>(),
            vec![1, 2]
        );

        assert!(store
            .operations_by_status(RecoveryOperationStatus::RolledBack)
            .expect("filters")
            .is_empty());
    }

    #[test]
    fn list_recent_operations_is_newest_first_and_limited() {
        let store = journal();
        for _ in 0..3 {
            store
                .create_operation(new_operation(RecoveryOperationKind::Undo))
                .expect("creates");
        }

        let recent = store
            .list_recent_operations(project_id(), 2)
            .expect("lists");
        assert_eq!(
            recent.iter().map(|record| record.id).collect::<Vec<_>>(),
            vec![3, 2]
        );
        assert_eq!(
            store
                .list_recent_operations(project_id(), 0)
                .expect("empty limit"),
            Vec::new()
        );
        assert_eq!(
            store
                .list_recent_operations(project_id(), 10)
                .expect("lists all")
                .len(),
            3
        );
        assert!(store
            .list_recent_operations(ProjectId::new(99).expect("id"), 10)
            .expect("unknown project")
            .is_empty());
    }

    #[test]
    fn invalid_kinds_and_statuses_are_rejected() {
        assert!(matches!(
            RecoveryOperationKind::parse("frobnicate"),
            Err(StorageError::InvalidInput { .. })
        ));
        assert!(matches!(
            RecoveryOperationStatus::parse("done"),
            Err(StorageError::InvalidInput { .. })
        ));
        assert!(matches!(
            RecoveryFileActionKind::parse("copy"),
            Err(StorageError::InvalidInput { .. })
        ));
        assert!(matches!(
            RecoveryFileActionStatus::parse("half-done"),
            Err(StorageError::InvalidInput { .. })
        ));

        // The schema CHECK constraint is the last line of defense and surfaces
        // as a domain conflict, not a raw database error.
        let store = journal();
        let error = store
            .database
            .with_connection(|connection| {
                connection
                    .execute(
                        "INSERT INTO recovery_operations (project_id, kind, scope_json, fingerprint, created_at) VALUES (1, 'frobnicate', '{}', 'fp', 1)",
                        [],
                    )
                    .map_err(|error| map_constraint(error, "cannot record recovery operation"))?;
                Ok(())
            })
            .expect_err("invalid kind must be rejected");
        assert!(matches!(error, StorageError::Conflict { .. }));

        let error = store
            .create_operation(NewRecoveryOperation {
                scope_json: "  ".to_string(),
                ..new_operation(RecoveryOperationKind::Undo)
            })
            .expect_err("empty scope must be rejected");
        assert!(matches!(error, StorageError::InvalidInput { .. }));

        let error = store
            .create_operation(NewRecoveryOperation {
                project_id: ProjectId::new(404).expect("id"),
                ..new_operation(RecoveryOperationKind::Undo)
            })
            .expect_err("unregistered project must be rejected");
        assert!(matches!(error, StorageError::Conflict { .. }));
    }

    #[test]
    fn unknown_operations_and_actions_report_not_found() {
        let store = journal();
        assert!(store.get_operation(404).expect("reads").is_none());
        assert!(matches!(
            store.add_file_action(
                404,
                new_action("src/lib.rs", RecoveryFileActionKind::Restore)
            ),
            Err(StorageError::NotFound { .. })
        ));
        assert!(matches!(
            store.mark_status(404, RecoveryOperationStatus::Applying, None),
            Err(StorageError::NotFound { .. })
        ));
        assert!(matches!(
            store.mark_file_action_status(
                404,
                "src/lib.rs",
                RecoveryFileActionStatus::Applied,
                None
            ),
            Err(StorageError::NotFound { .. })
        ));

        let operation_id = store
            .create_operation(new_operation(RecoveryOperationKind::Undo))
            .expect("creates");
        assert!(matches!(
            store.mark_file_action_status(
                operation_id,
                "missing.rs",
                RecoveryFileActionStatus::Applied,
                None
            ),
            Err(StorageError::NotFound { .. })
        ));
    }

    #[test]
    fn file_action_paths_are_validated() {
        let store = journal();
        let operation_id = store
            .create_operation(new_operation(RecoveryOperationKind::Undo))
            .expect("creates");

        for invalid in ["", "/etc/passwd", "../outside.rs"] {
            let error = store
                .add_file_action(
                    operation_id,
                    new_action(invalid, RecoveryFileActionKind::Restore),
                )
                .expect_err("invalid path must be rejected");
            assert!(
                matches!(error, StorageError::InvalidInput { .. }),
                "unexpected error for {invalid:?}: {error}"
            );
        }
    }

    #[test]
    fn create_operation_with_actions_is_atomic() {
        let store = journal();
        let actions = [
            new_action("src/lib.rs", RecoveryFileActionKind::Restore),
            // The same path twice violates the per-operation unique constraint.
            new_action("src/lib.rs", RecoveryFileActionKind::Delete),
        ];

        let error = store
            .create_operation_with_actions(new_operation(RecoveryOperationKind::Undo), &actions)
            .expect_err("duplicate path must abort the transaction");
        assert!(matches!(error, StorageError::Conflict { .. }));

        // The failed transaction left no operation behind.
        assert!(store
            .operations_by_status(RecoveryOperationStatus::Planned)
            .expect("reads")
            .is_empty());

        let operation_id = store
            .create_operation_with_actions(
                new_operation(RecoveryOperationKind::Undo),
                &[new_action("src/lib.rs", RecoveryFileActionKind::Restore)],
            )
            .expect("creates atomically");
        let record = store
            .get_operation(operation_id)
            .expect("reads")
            .expect("present");
        assert_eq!(record.file_actions.len(), 1);
    }

    #[test]
    fn redo_operations_reference_their_predecessor() {
        let store = journal();
        let undo_id = store
            .create_operation(new_operation(RecoveryOperationKind::Undo))
            .expect("creates undo");

        let redo_id = store
            .create_operation(NewRecoveryOperation {
                redo_of: Some(undo_id),
                ..new_operation(RecoveryOperationKind::Redo)
            })
            .expect("creates redo");

        let redo = store
            .get_operation(redo_id)
            .expect("reads")
            .expect("present");
        assert_eq!(redo.redo_of, Some(undo_id));
        assert_eq!(redo.kind, RecoveryOperationKind::Redo);
    }
}
