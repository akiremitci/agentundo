// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: change_repository.rs
// Author: Ahmet Kiremitci
// Description: SQLite persistence for sessions, operations and change sets

//! Persistence for recorded change sets.
//!
//! A change set is the durable record of one tracked operation: which files
//! were created, modified or deleted, and the content-addressed snapshot that
//! holds each side of the change. The recovery engine reads these records to
//! plan undo and redo, so the storage layer guarantees three properties:
//!
//! - A change set, its session and its operation are written atomically; a
//!   partially recorded operation can never be observed.
//! - Every `before_hash` / `after_hash` references an existing row in
//!   `snapshots`. A missing snapshot is reported as an actionable error instead
//!   of a raw foreign-key failure, because callers must store content before
//!   they describe how it changed.
//! - File changes are returned in insertion order, which keeps a plan stable
//!   across reads.
//!
//! [`SqliteChangeRepository`] is the only writer of `sessions`, `operations`,
//! `change_sets` and `file_changes`. Callers pass typed core values in and get
//! typed core values back; they never see SQL.

use std::collections::BTreeSet;
use std::path::Path;

use agentundo_core::path::{normalize_relative, to_portable_string};
use agentundo_core::{
    ChangeKind, ChangeSet, ChangeSetId, ContentHash, FileChange, FileState, OperationId, ProjectId,
    SessionId, Timestamp,
};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

const CHANGE_SET_COLUMNS: &str =
    "SELECT id, project_id, session_id, operation_id, created_at FROM change_sets";

const FILE_CHANGE_COLUMNS: &str = "SELECT path, change_kind, before_hash, after_hash, \
     before_size, after_size, before_executable, after_executable, \
     before_mode, after_mode FROM file_changes";

/// Highest permission bit combination a file state may record (`0o7777`).
///
/// The stored value is `st_mode & 0o7777`: setuid, setgid, sticky and the nine
/// permission bits. File-type bits are never persisted.
const MAX_FILE_MODE: u32 = 0o7777;

/// Documented operation vocabulary shared by `operations.kind` and
/// `operations.source`.
///
/// The Phase 1 schema stores both columns as free text, so the repository
/// enforces this vocabulary here. Recovery scopes and history views rely on
/// these values being stable, and the two columns are intentionally identical:
/// an operation's kind and its source both describe who acted (an agent, the
/// user or the CLI).
const OPERATION_VOCABULARY: &[&str] = &["agent", "user", "cli"];

/// SQLite-backed repository for sessions, operations and change sets.
///
/// The handle clones the shared [`Database`], so it is cheap to create and safe
/// to call from multiple threads. Every method serializes through the database
/// connection mutex; multi-row writes use an immediate transaction.
#[derive(Clone)]
pub struct SqliteChangeRepository {
    database: Database,
}

impl SqliteChangeRepository {
    /// Creates a repository that uses the given database handle.
    pub fn new(database: &Database) -> Self {
        Self {
            database: database.clone(),
        }
    }

    /// Records the start of a session and returns its identifier.
    ///
    /// `agent_name` scopes agent-level undo, `external_ref` links the session to
    /// the agent tool's own run identifier. The project must already be
    /// registered; otherwise the foreign key is reported as a conflict.
    pub fn record_session(
        &self,
        project_id: ProjectId,
        agent_name: Option<&str>,
        external_ref: Option<&str>,
        started_at: Timestamp,
    ) -> StorageResult<SessionId> {
        if let Some(agent_name) = agent_name {
            validate_non_empty(agent_name, "agent name")?;
        }
        if let Some(external_ref) = external_ref {
            validate_non_empty(external_ref, "external reference")?;
        }

        self.database.with_connection(|connection| {
            connection
                .execute(
                    "INSERT INTO sessions (project_id, started_at, agent_name, external_ref)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        project_id.get(),
                        started_at.as_millis(),
                        agent_name,
                        external_ref
                    ],
                )
                .map_err(|error| {
                    map_constraint(error, "cannot record session; register the project first")
                })?;

            SessionId::new(connection.last_insert_rowid()).map_err(|error| {
                StorageError::Corrupted {
                    message: format!("inserted session id is invalid: {error}"),
                }
            })
        })
    }

    /// Records a single operation inside a session and returns its identifier.
    ///
    /// `kind` and `source` must be one of `agent`, `user` or `cli`. `instruction`
    /// holds the user instruction that triggered the operation, when known.
    pub fn record_operation(
        &self,
        session_id: SessionId,
        kind: &str,
        source: &str,
        instruction: Option<&str>,
        created_at: Timestamp,
    ) -> StorageResult<OperationId> {
        validate_choice(kind, OPERATION_VOCABULARY, "operation kind")?;
        validate_choice(source, OPERATION_VOCABULARY, "operation source")?;
        if let Some(instruction) = instruction {
            validate_non_empty(instruction, "operation instruction")?;
        }

        self.database.with_connection(|connection| {
            connection
                .execute(
                    "INSERT INTO operations (session_id, kind, source, instruction, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        session_id.get(),
                        kind,
                        source,
                        instruction,
                        created_at.as_millis()
                    ],
                )
                .map_err(|error| {
                    map_constraint(error, "cannot record operation; record the session first")
                })?;

            OperationId::new(connection.last_insert_rowid()).map_err(|error| {
                StorageError::Corrupted {
                    message: format!("inserted operation id is invalid: {error}"),
                }
            })
        })
    }

    /// Records a finalized change set and returns its identifier.
    ///
    /// The change set, every file change, and the consistency checks run inside
    /// one immediate transaction, so a crash leaves either the complete record
    /// or none of it. Each referenced snapshot hash must already be stored in
    /// `snapshots`; a missing hash returns a [`StorageError::Conflict`] that
    /// tells the caller to store the snapshot first.
    ///
    /// A change set that already carries an identifier is rejected: recording is
    /// the step that assigns the identifier, so an existing one indicates the
    /// caller is trying to write an already persisted record. Empty change sets
    /// carry no information and are rejected as well.
    pub fn record_change_set(&self, change_set: &ChangeSet) -> StorageResult<ChangeSetId> {
        if let Some(existing) = change_set.id() {
            return Err(StorageError::InvalidInput {
                message: format!("change set {existing} has already been recorded"),
            });
        }
        if change_set.is_empty() {
            return Err(StorageError::InvalidInput {
                message: "change set contains no file changes".to_string(),
            });
        }

        // Convert and validate everything that does not need the database before
        // taking the write lock.
        let values = change_set
            .changes()
            .iter()
            .map(file_change_values)
            .collect::<StorageResult<Vec<_>>>()?;

        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;

            ensure_owner_consistency(
                &transaction,
                change_set.project(),
                change_set.session(),
                change_set.operation(),
            )?;
            ensure_snapshots_stored(&transaction, &values)?;

            transaction
                .execute(
                    "INSERT INTO change_sets (project_id, session_id, operation_id, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        change_set.project().get(),
                        change_set.session().get(),
                        change_set.operation().get(),
                        change_set.created_at().as_millis()
                    ],
                )
                .map_err(|error| map_constraint(error, "cannot record change set"))?;

            let change_set_row_id = transaction.last_insert_rowid();
            for values in &values {
                insert_file_change(&transaction, change_set_row_id, values)?;
            }

            let id =
                ChangeSetId::new(change_set_row_id).map_err(|error| StorageError::Corrupted {
                    message: format!("inserted change set id is invalid: {error}"),
                })?;
            transaction.commit()?;
            Ok(id)
        })
    }

    /// Loads a recorded change set with its file changes in insertion order.
    pub fn change_set(&self, id: ChangeSetId) -> StorageResult<Option<ChangeSet>> {
        self.database.with_connection(|connection| {
            let row = connection
                .query_row(
                    &format!("{CHANGE_SET_COLUMNS} WHERE id = ?1"),
                    [id.get()],
                    ChangeSetRow::read,
                )
                .optional()?;

            row.map(|row| change_set_from_row(connection, row))
                .transpose()
        })
    }

    /// Loads the newest change sets of a project, newest first.
    ///
    /// `limit` bounds the result for history views; `0` returns nothing.
    pub fn change_sets_for_project(
        &self,
        project_id: ProjectId,
        limit: usize,
    ) -> StorageResult<Vec<ChangeSet>> {
        self.query_change_sets(
            " WHERE project_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
            &[&project_id.get(), &sql_limit(limit)],
        )
    }

    /// Loads the newest change sets of a session, newest first.
    pub fn change_sets_for_session(
        &self,
        session_id: SessionId,
        limit: usize,
    ) -> StorageResult<Vec<ChangeSet>> {
        self.query_change_sets(
            " WHERE session_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
            &[&session_id.get(), &sql_limit(limit)],
        )
    }

    /// Loads the newest change sets that touched `path`, newest first.
    ///
    /// The path is validated and normalized before lookup, so `./src/lib.rs`
    /// and `src/lib.rs` select the same records regardless of the caller.
    pub fn change_sets_for_file(
        &self,
        project_id: ProjectId,
        path: &Path,
        limit: usize,
    ) -> StorageResult<Vec<ChangeSet>> {
        let portable = portable_path(path)?;
        self.query_change_sets_with(
            "SELECT cs.id, cs.project_id, cs.session_id, cs.operation_id, cs.created_at
             FROM change_sets cs
             JOIN file_changes fc ON fc.change_set_id = cs.id
             WHERE cs.project_id = ?1 AND fc.path = ?2
             ORDER BY cs.created_at DESC, cs.id DESC LIMIT ?3",
            &[&project_id.get(), &portable, &sql_limit(limit)],
        )
    }

    /// Loads the newest change sets produced by `agent_name`, newest first.
    ///
    /// Agent scoping joins `sessions.agent_name`, so it covers every session the
    /// agent ran inside the project.
    pub fn change_sets_for_agent(
        &self,
        project_id: ProjectId,
        agent_name: &str,
        limit: usize,
    ) -> StorageResult<Vec<ChangeSet>> {
        validate_non_empty(agent_name, "agent name")?;
        self.query_change_sets_with(
            "SELECT cs.id, cs.project_id, cs.session_id, cs.operation_id, cs.created_at
             FROM change_sets cs
             JOIN sessions s ON s.id = cs.session_id
             WHERE cs.project_id = ?1 AND s.agent_name = ?2
             ORDER BY cs.created_at DESC, cs.id DESC LIMIT ?3",
            &[&project_id.get(), &agent_name, &sql_limit(limit)],
        )
    }

    /// Returns the newest recorded change set of a project, when any.
    pub fn latest_change_set_id(
        &self,
        project_id: ProjectId,
    ) -> StorageResult<Option<ChangeSetId>> {
        self.database.with_connection(|connection| {
            let id = connection
                .query_row(
                    "SELECT id FROM change_sets WHERE project_id = ?1
                     ORDER BY created_at DESC, id DESC LIMIT 1",
                    [project_id.get()],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?;

            id.map(|id| {
                ChangeSetId::new(id).map_err(|error| StorageError::Corrupted {
                    message: format!("stored change set id is invalid: {error}"),
                })
            })
            .transpose()
        })
    }

    /// Returns the agent that owns a session, when the session is known.
    ///
    /// A session recorded without an agent, and an unknown session, both return
    /// `None`; callers that must distinguish them load the change sets instead.
    pub fn session_agent_name(&self, session_id: SessionId) -> StorageResult<Option<String>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT agent_name FROM sessions WHERE id = ?1",
                    [session_id.get()],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()
                .map(Option::flatten)
                .map_err(StorageError::from)
        })
    }

    /// Loads change sets matching the filters appended to [`CHANGE_SET_COLUMNS`].
    fn query_change_sets(
        &self,
        filter: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> StorageResult<Vec<ChangeSet>> {
        self.query_change_sets_with(&format!("{CHANGE_SET_COLUMNS}{filter}"), params)
    }

    /// Runs `sql` and hydrates every returned row into a core change set.
    fn query_change_sets_with(
        &self,
        sql: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> StorageResult<Vec<ChangeSet>> {
        self.database.with_connection(|connection| {
            let rows = {
                let mut statement = connection.prepare(sql)?;
                let rows = statement
                    .query_map(params, ChangeSetRow::read)?
                    .collect::<Result<Vec<_>, _>>()?;
                rows
            };

            rows.into_iter()
                .map(|row| change_set_from_row(connection, row))
                .collect()
        })
    }
}

/// Raw column values of `change_sets`, before domain validation.
struct ChangeSetRow {
    id: i64,
    project_id: i64,
    session_id: i64,
    operation_id: i64,
    created_at: i64,
}

impl ChangeSetRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            project_id: row.get(1)?,
            session_id: row.get(2)?,
            operation_id: row.get(3)?,
            created_at: row.get(4)?,
        })
    }
}

/// Raw column values of `file_changes`, before domain validation.
struct FileChangeRow {
    path: String,
    change_kind: String,
    before_hash: Option<String>,
    after_hash: Option<String>,
    before_size: Option<i64>,
    after_size: Option<i64>,
    before_executable: i64,
    after_executable: i64,
    before_mode: Option<i64>,
    after_mode: Option<i64>,
}

impl FileChangeRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            path: row.get(0)?,
            change_kind: row.get(1)?,
            before_hash: row.get(2)?,
            after_hash: row.get(3)?,
            before_size: row.get(4)?,
            after_size: row.get(5)?,
            before_executable: row.get(6)?,
            after_executable: row.get(7)?,
            before_mode: row.get(8)?,
            after_mode: row.get(9)?,
        })
    }
}

/// Values ready to be inserted into `file_changes`.
struct NewFileChange {
    path: String,
    change_kind: &'static str,
    before_hash: Option<String>,
    after_hash: Option<String>,
    before_size: Option<i64>,
    after_size: Option<i64>,
    before_executable: i64,
    after_executable: i64,
    before_mode: Option<i64>,
    after_mode: Option<i64>,
}

/// Converts one core file change into its row representation.
///
/// The change kind is derived from the before/after states rather than passed
/// in, so the stored classification can never contradict the stored states.
fn file_change_values(change: &FileChange) -> StorageResult<NewFileChange> {
    let before = change.before().map(state_values).transpose()?;
    let after = change.after().map(state_values).transpose()?;

    Ok(NewFileChange {
        path: to_portable_string(change.path()),
        change_kind: change.kind().as_str(),
        before_hash: before.as_ref().map(|state| state.hash.clone()),
        after_hash: after.as_ref().map(|state| state.hash.clone()),
        before_size: before.as_ref().map(|state| state.size),
        after_size: after.as_ref().map(|state| state.size),
        before_executable: before.as_ref().map_or(0, |state| state.executable),
        after_executable: after.as_ref().map_or(0, |state| state.executable),
        before_mode: before.as_ref().and_then(|state| state.mode),
        after_mode: after.as_ref().and_then(|state| state.mode),
    })
}

/// Row representation of one side of a change.
struct StateValues {
    hash: String,
    size: i64,
    executable: i64,
    /// Permission bits already masked to `0..=0o7777`, or `None` when legacy.
    mode: Option<i64>,
}

fn state_values(state: &FileState) -> StorageResult<StateValues> {
    Ok(StateValues {
        hash: state.hash.as_str().to_string(),
        size: i64::try_from(state.size).map_err(|_| StorageError::Unsupported {
            message: format!("file size is too large to record: {} bytes", state.size),
        })?,
        executable: i64::from(state.executable),
        // `FileState::with_mode` masks the value, but the core type's field is
        // public, so validate instead of trusting it here.
        mode: state
            .mode
            .map(|mode| {
                if mode > MAX_FILE_MODE {
                    return Err(StorageError::InvalidInput {
                        message: format!(
                            "file permission mode {mode:#o} is out of range; \
                             only the bits 0..=0o7777 may be recorded"
                        ),
                    });
                }
                Ok(i64::from(mode))
            })
            .transpose()?,
    })
}

fn insert_file_change(
    transaction: &Transaction<'_>,
    change_set_row_id: i64,
    values: &NewFileChange,
) -> StorageResult<()> {
    transaction
        .execute(
            "INSERT INTO file_changes
                (change_set_id, path, change_kind, before_hash, after_hash,
                 before_size, after_size, before_executable, after_executable,
                 before_mode, after_mode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                change_set_row_id,
                values.path,
                values.change_kind,
                values.before_hash,
                values.after_hash,
                values.before_size,
                values.after_size,
                values.before_executable,
                values.after_executable,
                values.before_mode,
                values.after_mode,
            ],
        )
        .map_err(|error| {
            map_constraint(
                error,
                "cannot record file change; store its snapshots before recording the change set",
            )
        })?;
    Ok(())
}

/// Verifies that the session belongs to the project and the operation to the
/// session before a change set links them.
///
/// The schema only has foreign keys to each row separately, so a cross-project
/// pairing would otherwise be accepted. The recovery engine scopes undo by
/// project, so an inconsistent link would leak changes into the wrong project.
fn ensure_owner_consistency(
    transaction: &Transaction<'_>,
    project_id: ProjectId,
    session_id: SessionId,
    operation_id: OperationId,
) -> StorageResult<()> {
    let session_project: Option<i64> = transaction
        .query_row(
            "SELECT project_id FROM sessions WHERE id = ?1",
            [session_id.get()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(session_project) = session_project else {
        return Err(StorageError::NotFound {
            entity: "session",
            id: session_id.to_string(),
        });
    };
    if session_project != project_id.get() {
        return Err(StorageError::Conflict {
            message: format!("session {session_id} does not belong to project {project_id}"),
        });
    }

    let operation_session: Option<i64> = transaction
        .query_row(
            "SELECT session_id FROM operations WHERE id = ?1",
            [operation_id.get()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(operation_session) = operation_session else {
        return Err(StorageError::NotFound {
            entity: "operation",
            id: operation_id.to_string(),
        });
    };
    if operation_session != session_id.get() {
        return Err(StorageError::Conflict {
            message: format!("operation {operation_id} does not belong to session {session_id}"),
        });
    }

    Ok(())
}

/// Verifies that every referenced snapshot hash is recorded.
///
/// A change set may only reference content this installation can still read.
/// Checking inside the immediate transaction makes the check race-free; the
/// caller gets a message that names the missing snapshot and the next step.
fn ensure_snapshots_stored(
    transaction: &Transaction<'_>,
    values: &[NewFileChange],
) -> StorageResult<()> {
    let mut checked = BTreeSet::new();

    for values in values {
        for hash in [&values.before_hash, &values.after_hash]
            .into_iter()
            .flatten()
        {
            if !checked.insert(hash.as_str()) {
                continue;
            }

            let stored: bool = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM snapshots WHERE hash = ?1)",
                [hash.as_str()],
                |row| row.get(0),
            )?;

            if !stored {
                return Err(StorageError::Conflict {
                    message: format!(
                        "cannot record change for {}: snapshot {hash} is not stored; \
                         store the snapshot before recording the change set",
                        values.path
                    ),
                });
            }
        }
    }

    Ok(())
}

fn change_set_from_row(connection: &Connection, row: ChangeSetRow) -> StorageResult<ChangeSet> {
    let id = ChangeSetId::new(row.id).map_err(|error| StorageError::Corrupted {
        message: format!("stored change set id is invalid: {error}"),
    })?;
    let project = ProjectId::new(row.project_id).map_err(|error| StorageError::Corrupted {
        message: format!("stored change set project id is invalid: {error}"),
    })?;
    let session = SessionId::new(row.session_id).map_err(|error| StorageError::Corrupted {
        message: format!("stored change set session id is invalid: {error}"),
    })?;
    let operation =
        OperationId::new(row.operation_id).map_err(|error| StorageError::Corrupted {
            message: format!("stored change set operation id is invalid: {error}"),
        })?;
    let created_at =
        Timestamp::from_millis(row.created_at).map_err(|error| StorageError::Corrupted {
            message: format!("stored change set created_at is invalid: {error}"),
        })?;

    let changes = load_file_changes(connection, row.id)?;
    let change_set =
        ChangeSet::new(project, session, operation, created_at, changes).map_err(|error| {
            StorageError::Corrupted {
                message: format!("stored change set {id} is invalid: {error}"),
            }
        })?;

    Ok(change_set.with_id(id))
}

fn load_file_changes(
    connection: &Connection,
    change_set_row_id: i64,
) -> StorageResult<Vec<FileChange>> {
    let mut statement = connection.prepare(&format!(
        "{FILE_CHANGE_COLUMNS} WHERE change_set_id = ?1 ORDER BY id ASC"
    ))?;
    let rows = statement.query_map([change_set_row_id], FileChangeRow::read)?;

    let mut changes = Vec::new();
    for row in rows {
        changes.push(file_change_from_row(row?)?);
    }
    Ok(changes)
}

fn file_change_from_row(row: FileChangeRow) -> StorageResult<FileChange> {
    let before = file_state_from_row(
        row.before_hash,
        row.before_size,
        row.before_executable,
        row.before_mode,
        "before",
        &row.path,
    )?;
    let after = file_state_from_row(
        row.after_hash,
        row.after_size,
        row.after_executable,
        row.after_mode,
        "after",
        &row.path,
    )?;

    let change = FileChange::from_states(Path::new(&row.path), before, after)
        .map_err(|error| StorageError::Corrupted {
            message: format!("stored file change {} is invalid: {error}", row.path),
        })?
        .ok_or_else(|| StorageError::Corrupted {
            message: format!(
                "stored file change {} has identical before and after states",
                row.path
            ),
        })?;

    let stored_kind =
        row.change_kind
            .parse::<ChangeKind>()
            .map_err(|_| StorageError::Corrupted {
                message: format!(
                    "stored change kind of {} is invalid: {}",
                    row.path, row.change_kind
                ),
            })?;
    if stored_kind != change.kind() {
        return Err(StorageError::Corrupted {
            message: format!(
                "stored change kind of {} is {} but its states describe {}",
                row.path,
                stored_kind,
                change.kind()
            ),
        });
    }

    Ok(change)
}

/// Rebuilds one side of a file change from its stored columns.
fn file_state_from_row(
    hash: Option<String>,
    size: Option<i64>,
    executable: i64,
    mode: Option<i64>,
    side: &str,
    path: &str,
) -> StorageResult<Option<FileState>> {
    let Some(hash) = hash else {
        // An absent side has no size; a stored size without a hash means the row
        // was written by something other than this repository.
        if size.is_some() {
            return Err(StorageError::Corrupted {
                message: format!("stored {side} size of {path} has no hash"),
            });
        }
        if mode.is_some() {
            return Err(StorageError::Corrupted {
                message: format!("stored {side} mode of {path} has no hash"),
            });
        }
        return Ok(None);
    };

    let hash = ContentHash::parse(&hash).map_err(|error| StorageError::Corrupted {
        message: format!("stored {side} hash of {path} is invalid: {error}"),
    })?;
    let size = size.ok_or_else(|| StorageError::Corrupted {
        message: format!("stored {side} size of {path} is missing"),
    })?;
    let size = u64::try_from(size).map_err(|_| StorageError::Corrupted {
        message: format!("stored {side} size of {path} is negative: {size}"),
    })?;
    let executable = match executable {
        0 => false,
        1 => true,
        other => {
            return Err(StorageError::Corrupted {
                message: format!(
                    "stored {side} executable flag of {path} is not a boolean: {other}"
                ),
            })
        }
    };

    // `NULL` keeps its meaning: the permission bits were never recorded (legacy
    // data). A value outside the permission mask is reported instead of masked,
    // because silently reading `0o644` for a corrupt `0o100644` would restore
    // permissions the user never set.
    let state = FileState::new(hash, size, executable);
    match mode {
        None => Ok(Some(state)),
        Some(mode) => {
            let mode = u32::try_from(mode)
                .ok()
                .filter(|mode| *mode <= MAX_FILE_MODE)
                .ok_or_else(|| StorageError::Corrupted {
                    message: format!(
                        "stored {side} mode of {path} is out of range: {mode}; \
                         expected 0..=0o7777"
                    ),
                })?;
            Ok(Some(state.with_mode(mode)))
        }
    }
}

/// Normalizes a caller-supplied path into the portable stored form.
fn portable_path(path: &Path) -> StorageResult<String> {
    let normalized = normalize_relative(path).map_err(|error| StorageError::InvalidInput {
        message: error.to_string(),
    })?;
    Ok(to_portable_string(&normalized))
}

/// Converts a `usize` limit into its SQLite representation.
fn sql_limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

fn validate_non_empty(value: &str, field: &str) -> StorageResult<()> {
    if value.trim().is_empty() {
        return Err(StorageError::InvalidInput {
            message: format!("{field} must not be empty"),
        });
    }
    Ok(())
}

fn validate_choice(value: &str, allowed: &[&str], field: &str) -> StorageResult<()> {
    if allowed.contains(&value) {
        return Ok(());
    }
    Err(StorageError::InvalidInput {
        message: format!(
            "unknown {field}: {value}; expected one of {}",
            allowed.join(", ")
        ),
    })
}

/// Maps SQLite constraint violations onto a domain error.
///
/// A violated `CHECK`, `UNIQUE` or `FOREIGN KEY` constraint means the caller's
/// request conflicts with an invariant (or with an unregistered project,
/// session or snapshot), never that the sender produced malformed SQL.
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

    const PROJECT_ROW: i64 = 1;

    fn repository() -> (Database, SqliteChangeRepository) {
        let database = Database::open_in_memory().expect("in-memory database");
        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (1, 'demo', '/work/demo', 0, 0)",
                    [],
                )?;
                Ok(())
            })
            .expect("project");
        let repository = SqliteChangeRepository::new(&database);
        (database, repository)
    }

    fn project_id() -> ProjectId {
        ProjectId::new(PROJECT_ROW).expect("valid project id")
    }

    fn timestamp(millis: i64) -> Timestamp {
        Timestamp::from_millis(millis).expect("valid timestamp")
    }

    /// Registers a snapshot row so a change may reference its hash.
    fn store_snapshot(database: &Database, content: &[u8]) -> ContentHash {
        let hash = ContentHash::from_bytes(content);
        let size = i64::try_from(content.len()).expect("fits");
        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO snapshots (hash, size, created_at) VALUES (?1, ?2, 0)",
                    params![hash.as_str(), size],
                )?;
                Ok(())
            })
            .expect("snapshot");
        hash
    }

    fn state(content: &[u8], executable: bool) -> FileState {
        FileState::new(
            ContentHash::from_bytes(content),
            u64::try_from(content.len()).expect("fits"),
            executable,
        )
    }

    fn state_with_mode(content: &[u8], executable: bool, mode: u32) -> FileState {
        state(content, executable).with_mode(mode)
    }

    fn record_session(
        repository: &SqliteChangeRepository,
        agent: Option<&str>,
    ) -> (SessionId, OperationId) {
        let session = repository
            .record_session(project_id(), agent, Some("run-1"), timestamp(10))
            .expect("records session");
        let operation = repository
            .record_operation(session, "agent", "agent", Some("refactor"), timestamp(11))
            .expect("records operation");
        (session, operation)
    }

    /// Records a one-file change set that creates `path` with `content`.
    fn record_created_file(
        database: &Database,
        repository: &SqliteChangeRepository,
        session: SessionId,
        operation: OperationId,
        path: &str,
        content: &[u8],
        created_at: i64,
    ) -> ChangeSetId {
        store_snapshot(database, content);
        let change = FileChange::created(path, state(content, false)).expect("valid change");
        let change_set = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(created_at),
            vec![change],
        )
        .expect("valid change set");
        repository
            .record_change_set(&change_set)
            .expect("records change set")
    }

    #[test]
    fn permission_modes_round_trip_and_legacy_rows_read_as_none() {
        let (database, repository) = repository();
        store_snapshot(&database, b"secret");
        store_snapshot(&database, b"tool");
        let (session, operation) = record_session(&repository, Some("codex"));

        // A recorded mode survives the write/read round trip, and the implicit
        // executable flag is still derived from the recorded bits by the caller.
        let change_set = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(20),
            vec![
                FileChange::modified(
                    "src/secret.rs",
                    state_with_mode(b"secret", false, 0o644),
                    state_with_mode(b"secret", false, 0o600),
                )
                .expect("modified"),
                FileChange::created("bin/tool", state_with_mode(b"tool", true, 0o750))
                    .expect("created"),
            ],
        )
        .expect("valid change set");
        let id = repository.record_change_set(&change_set).expect("records");

        let loaded = repository.change_set(id).expect("reads").expect("present");
        let secret = &loaded.changes()[0];
        assert_eq!(
            secret.before().expect("before").recorded_mode(),
            Some(0o644)
        );
        assert_eq!(secret.after().expect("after").recorded_mode(), Some(0o600));
        let tool = &loaded.changes()[1];
        assert_eq!(tool.before(), None, "an absent side records no mode");
        assert_eq!(tool.after().expect("after").recorded_mode(), Some(0o750));
        assert!(tool.after().expect("after").executable);

        // A legacy row (written before migration 003) keeps NULL modes and is
        // still readable; `mode == None` marks "permissions never recorded".
        let legacy_before = store_snapshot(&database, b"legacy before");
        let legacy_after = store_snapshot(&database, b"legacy after");
        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO file_changes
                        (change_set_id, path, change_kind, before_hash, after_hash,
                         before_size, after_size, before_executable, after_executable)
                     VALUES (?1, 'src/legacy.rs', 'modified', ?2, ?3, 13, 12, 0, 0)",
                    params![id.get(), legacy_before.as_str(), legacy_after.as_str()],
                )?;
                Ok(())
            })
            .expect("legacy row");

        let loaded = repository.change_set(id).expect("reads").expect("present");
        let legacy = loaded
            .changes()
            .iter()
            .find(|change| change.path() == Path::new("src/legacy.rs"))
            .expect("legacy change");
        assert_eq!(legacy.before().expect("before").recorded_mode(), None);
        assert_eq!(legacy.after().expect("after").recorded_mode(), None);
    }

    #[test]
    fn out_of_range_modes_are_reported_instead_of_masked() {
        let (database, repository) = repository();
        store_snapshot(&database, b"content");
        let (session, operation) = record_session(&repository, Some("codex"));
        let change_set = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(20),
            vec![FileChange::created("src/lib.rs", state(b"content", false)).expect("created")],
        )
        .expect("valid change set");
        let id = repository.record_change_set(&change_set).expect("records");

        // File-type bits are not permission bits: `0o100644` is a raw `st_mode`
        // that the repository never writes, so reading it must fail loudly
        // rather than silently truncating to `0o644`.
        database
            .with_connection(|connection| {
                connection.execute(
                    "UPDATE file_changes SET after_mode = ?1 WHERE change_set_id = ?2",
                    params![0o100_644, id.get()],
                )?;
                Ok(())
            })
            .expect("corrupts the row");

        let error = repository
            .change_set(id)
            .expect_err("an out-of-range mode must be reported");
        assert!(matches!(error, StorageError::Corrupted { .. }), "{error:?}");
        let message = error.to_string();
        assert!(message.contains("out of range"), "{message}");
        assert!(message.contains("0o7777"), "{message}");
    }

    #[test]
    fn out_of_range_modes_are_rejected_before_writing() {
        let (database, repository) = repository();
        store_snapshot(&database, b"content");
        let (session, operation) = record_session(&repository, Some("codex"));

        // `FileState::mode` is public, so a caller can bypass `with_mode`.
        let mut state = state(b"content", false);
        state.mode = Some(0o100_644);
        let change_set = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(20),
            vec![FileChange::created("src/lib.rs", state).expect("created")],
        )
        .expect("valid change set");

        let error = repository
            .record_change_set(&change_set)
            .expect_err("an out-of-range mode must be rejected");
        assert!(
            matches!(error, StorageError::InvalidInput { .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("out of range"), "{error}");

        // Nothing was written: the transaction rolled back as a whole.
        assert!(repository
            .change_sets_for_project(project_id(), 10)
            .expect("lists")
            .is_empty());
    }

    #[test]
    fn session_operation_and_change_set_round_trip() {
        let (database, repository) = repository();
        let old = store_snapshot(&database, b"old content");
        let new = store_snapshot(&database, b"new content");
        let created = store_snapshot(&database, b"created content");
        let deleted = store_snapshot(&database, b"deleted content");

        let session = repository
            .record_session(
                project_id(),
                Some("codex"),
                Some("run-42"),
                timestamp(1_000),
            )
            .expect("records session");
        let operation = repository
            .record_operation(
                session,
                "agent",
                "agent",
                Some("rename files"),
                timestamp(1_001),
            )
            .expect("records operation");
        assert!(session.get() > 0 && operation.get() > 0);

        let changes = vec![
            FileChange::created("src/created.rs", state(b"created content", true))
                .expect("created"),
            FileChange::modified(
                "src/lib.rs",
                state(b"old content", false),
                state(b"new content", true),
            )
            .expect("modified"),
            FileChange::deleted("src/old.rs", state(b"deleted content", false)).expect("deleted"),
        ];
        let change_set =
            ChangeSet::new(project_id(), session, operation, timestamp(1_002), changes)
                .expect("valid change set");

        let id = repository
            .record_change_set(&change_set)
            .expect("records change set");

        let loaded = repository
            .change_set(id)
            .expect("reads change set")
            .expect("present");

        assert_eq!(loaded, change_set.with_id(id));
        assert_eq!(loaded.project(), project_id());
        assert_eq!(loaded.session(), session);
        assert_eq!(loaded.operation(), operation);
        assert_eq!(loaded.created_at(), timestamp(1_002));
        assert_eq!(loaded.created_count(), 1);
        assert_eq!(loaded.modified_count(), 1);
        assert_eq!(loaded.deleted_count(), 1);

        let modified = &loaded.changes()[1];
        assert_eq!(modified.path(), Path::new("src/lib.rs"));
        assert_eq!(modified.before().expect("before").hash, old);
        assert!(!modified.before().expect("before").executable);
        assert_eq!(modified.after().expect("after").hash, new);
        assert!(modified.after().expect("after").executable);

        let created_change = &loaded.changes()[0];
        assert_eq!(created_change.before(), None);
        assert_eq!(created_change.after().expect("after").hash, created);
        assert!(created_change.after().expect("after").executable);

        let deleted_change = &loaded.changes()[2];
        assert_eq!(deleted_change.before().expect("before").hash, deleted);
        assert_eq!(deleted_change.after(), None);

        assert!(repository
            .change_set(ChangeSetId::new(999).expect("valid id"))
            .expect("reads")
            .is_none());
    }

    #[test]
    fn change_kinds_are_stored_with_their_states() {
        let (database, repository) = repository();
        store_snapshot(&database, b"before");
        store_snapshot(&database, b"after");

        let (session, operation) = record_session(&repository, Some("codex"));
        let change_set = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(20),
            vec![
                FileChange::created("a.rs", state(b"after", false)).expect("created"),
                FileChange::modified("b.rs", state(b"before", false), state(b"after", false))
                    .expect("modified"),
                FileChange::deleted("c.rs", state(b"before", false)).expect("deleted"),
            ],
        )
        .expect("valid change set");
        repository.record_change_set(&change_set).expect("records");

        let kinds: Vec<String> = database
            .with_connection(|connection| {
                let mut statement =
                    connection.prepare("SELECT change_kind FROM file_changes ORDER BY path ASC")?;
                let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .expect("kinds");
        assert_eq!(kinds, vec!["created", "modified", "deleted"]);
    }

    #[test]
    fn change_sets_are_returned_newest_first() {
        let (database, repository) = repository();
        let (session, operation) = record_session(&repository, Some("codex"));

        let first = record_created_file(
            &database,
            &repository,
            session,
            operation,
            "src/first.rs",
            b"first",
            100,
        );
        let second = record_created_file(
            &database,
            &repository,
            session,
            operation,
            "src/second.rs",
            b"second",
            200,
        );
        let third = record_created_file(
            &database,
            &repository,
            session,
            operation,
            "src/third.rs",
            b"third",
            300,
        );

        let ids: Vec<ChangeSetId> = repository
            .change_sets_for_project(project_id(), 10)
            .expect("lists")
            .iter()
            .filter_map(ChangeSet::id)
            .collect();
        assert_eq!(ids, vec![third, second, first]);

        let session_ids: Vec<ChangeSetId> = repository
            .change_sets_for_session(session, 10)
            .expect("lists")
            .iter()
            .filter_map(ChangeSet::id)
            .collect();
        assert_eq!(session_ids, vec![third, second, first]);
    }

    #[test]
    fn file_filter_matches_the_normalized_path() {
        let (database, repository) = repository();
        let (session, operation) = record_session(&repository, Some("codex"));

        // The newest two sets both reference src/lib.rs; the oldest does not.
        let touched = record_created_file(
            &database,
            &repository,
            session,
            operation,
            "src/lib.rs",
            b"lib",
            100,
        );
        store_snapshot(&database, b"other");
        let mixed = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(200),
            vec![
                FileChange::created("src/other.rs", state(b"other", false)).expect("created"),
                FileChange::modified("src/lib.rs", state(b"lib", false), state(b"other", false))
                    .expect("modified"),
            ],
        )
        .expect("valid change set");
        let mixed = repository.record_change_set(&mixed).expect("records");

        store_snapshot(&database, b"unrelated");
        let unrelated = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(300),
            vec![
                FileChange::created("src/unrelated.rs", state(b"unrelated", false))
                    .expect("created"),
            ],
        )
        .expect("valid change set");
        let unrelated = repository.record_change_set(&unrelated).expect("records");

        let ids: Vec<ChangeSetId> = repository
            .change_sets_for_file(project_id(), Path::new("./src/lib.rs"), 10)
            .expect("filters by file")
            .iter()
            .filter_map(ChangeSet::id)
            .collect();
        assert_eq!(ids, vec![mixed, touched]);

        // A path that no change touched selects nothing.
        assert!(repository
            .change_sets_for_file(project_id(), Path::new("src/never.rs"), 10)
            .expect("filters")
            .is_empty());
        assert_ne!(unrelated, touched);
    }

    #[test]
    fn agent_filter_joins_sessions() {
        let (database, repository) = repository();

        let (codex_session, codex_operation) = record_session(&repository, Some("codex"));
        let codex_set = record_created_file(
            &database,
            &repository,
            codex_session,
            codex_operation,
            "src/codex.rs",
            b"codex",
            100,
        );

        let claude_session = repository
            .record_session(project_id(), Some("claude"), None, timestamp(110))
            .expect("records session");
        let claude_operation = repository
            .record_operation(claude_session, "agent", "agent", None, timestamp(111))
            .expect("records operation");
        let claude_set = record_created_file(
            &database,
            &repository,
            claude_session,
            claude_operation,
            "src/claude.rs",
            b"claude",
            120,
        );

        let ids: Vec<ChangeSetId> = repository
            .change_sets_for_agent(project_id(), "codex", 10)
            .expect("filters by agent")
            .iter()
            .filter_map(ChangeSet::id)
            .collect();
        assert_eq!(ids, vec![codex_set]);
        assert_ne!(codex_set, claude_set);

        assert!(repository
            .change_sets_for_agent(project_id(), "unknown", 10)
            .expect("filters")
            .is_empty());

        assert!(repository
            .change_sets_for_agent(project_id(), "  ", 10)
            .is_err());
    }

    #[test]
    fn limit_bounds_every_selection() {
        let (database, repository) = repository();
        let (session, operation) = record_session(&repository, Some("codex"));

        for index in 0..3 {
            record_created_file(
                &database,
                &repository,
                session,
                operation,
                &format!("src/file{index}.rs"),
                format!("content {index}").as_bytes(),
                100 + i64::from(index),
            );
        }

        assert_eq!(
            repository
                .change_sets_for_project(project_id(), 2)
                .expect("lists")
                .len(),
            2
        );
        assert_eq!(
            repository
                .change_sets_for_session(session, 1)
                .expect("lists")
                .len(),
            1
        );
        assert!(repository
            .change_sets_for_project(project_id(), 0)
            .expect("lists")
            .is_empty());
        assert_eq!(
            repository
                .change_sets_for_agent(project_id(), "codex", 10)
                .expect("lists")
                .len(),
            3
        );
    }

    #[test]
    fn missing_snapshot_is_rejected_with_actionable_error() {
        let (_database, repository) = repository();
        let (session, operation) = record_session(&repository, Some("codex"));

        // The hash is never stored in `snapshots`.
        let change = FileChange::created("src/missing.rs", state(b"never stored", false))
            .expect("valid change");
        let change_set = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(100),
            vec![change],
        )
        .expect("valid change set");

        let error = repository
            .record_change_set(&change_set)
            .expect_err("missing snapshot must be rejected");
        assert!(matches!(error, StorageError::Conflict { .. }));
        let message = error.to_string();
        assert!(message.contains("snapshot"), "{message}");
        assert!(message.contains("store the snapshot"), "{message}");
        assert!(message.contains("src/missing.rs"), "{message}");

        // Nothing was written: the transaction rolled back as a whole.
        assert!(repository
            .change_sets_for_project(project_id(), 10)
            .expect("lists")
            .is_empty());
    }

    #[test]
    fn empty_change_sets_are_rejected() {
        let (_database, repository) = repository();
        let (session, operation) = record_session(&repository, Some("codex"));

        // Core permits an empty set; storage refuses to persist a record that
        // describes no change because it would pollute history and undo scopes.
        let change_set = ChangeSet::new(project_id(), session, operation, timestamp(100), vec![])
            .expect("core allows empty sets");
        let error = repository
            .record_change_set(&change_set)
            .expect_err("empty set must be rejected");
        assert!(matches!(error, StorageError::InvalidInput { .. }));
        assert!(error.to_string().contains("no file changes"));
    }

    #[test]
    fn already_recorded_change_sets_are_rejected() {
        let (database, repository) = repository();
        let (session, operation) = record_session(&repository, Some("codex"));
        let id = record_created_file(
            &database,
            &repository,
            session,
            operation,
            "src/lib.rs",
            b"lib",
            100,
        );

        let loaded = repository.change_set(id).expect("reads").expect("present");
        let error = repository
            .record_change_set(&loaded)
            .expect_err("a persisted set must not be recorded twice");
        assert!(matches!(error, StorageError::InvalidInput { .. }));
    }

    #[test]
    fn latest_change_set_id_tracks_the_newest_record() {
        let (database, repository) = repository();
        assert_eq!(
            repository
                .latest_change_set_id(project_id())
                .expect("reads"),
            None
        );

        let (session, operation) = record_session(&repository, Some("codex"));
        record_created_file(
            &database,
            &repository,
            session,
            operation,
            "src/first.rs",
            b"first",
            100,
        );
        let newest = record_created_file(
            &database,
            &repository,
            session,
            operation,
            "src/second.rs",
            b"second",
            200,
        );

        assert_eq!(
            repository
                .latest_change_set_id(project_id())
                .expect("reads"),
            Some(newest)
        );
    }

    #[test]
    fn operations_validate_kind_and_source() {
        let (_database, repository) = repository();
        let session = repository
            .record_session(project_id(), None, None, timestamp(10))
            .expect("records session");

        let error = repository
            .record_operation(session, "robot", "agent", None, timestamp(11))
            .expect_err("unknown kind");
        assert!(matches!(error, StorageError::InvalidInput { .. }));
        assert!(error.to_string().contains("operation kind"));

        let error = repository
            .record_operation(session, "agent", "telepathy", None, timestamp(11))
            .expect_err("unknown source");
        assert!(matches!(error, StorageError::InvalidInput { .. }));
        assert!(error.to_string().contains("operation source"));

        assert!(repository
            .record_operation(session, "cli", "cli", None, timestamp(12))
            .is_ok());
    }

    #[test]
    fn session_agent_name_reads_back() {
        let (_database, repository) = repository();
        let session = repository
            .record_session(project_id(), Some("codex"), None, timestamp(10))
            .expect("records session");
        let anonymous = repository
            .record_session(project_id(), None, None, timestamp(11))
            .expect("records session");

        assert_eq!(
            repository.session_agent_name(session).expect("reads agent"),
            Some("codex".to_string())
        );
        assert_eq!(
            repository
                .session_agent_name(anonymous)
                .expect("reads agent"),
            None
        );
        assert_eq!(
            repository
                .session_agent_name(SessionId::new(999).expect("valid id"))
                .expect("unknown session"),
            None
        );
    }

    #[test]
    fn unknown_owners_are_reported_before_writing() {
        let (database, repository) = repository();

        let error = repository
            .record_session(
                ProjectId::new(999).expect("valid id"),
                None,
                None,
                timestamp(10),
            )
            .expect_err("unregistered project");
        assert!(matches!(error, StorageError::Conflict { .. }));
        assert!(error.to_string().contains("project"));

        let error = repository
            .record_operation(
                SessionId::new(999).expect("valid id"),
                "cli",
                "cli",
                None,
                timestamp(11),
            )
            .expect_err("unknown session");
        assert!(matches!(error, StorageError::Conflict { .. }));
        assert!(error.to_string().contains("session"));

        // A change set may not pair a session with an operation from elsewhere.
        let other_session = repository
            .record_session(project_id(), Some("claude"), None, timestamp(12))
            .expect("records session");
        let other_operation = repository
            .record_operation(other_session, "agent", "agent", None, timestamp(13))
            .expect("records operation");

        store_snapshot(&database, b"content");
        let change = FileChange::created("src/lib.rs", state(b"content", false)).expect("change");
        let change_set = ChangeSet::new(
            project_id(),
            other_session,
            other_operation,
            timestamp(14),
            vec![change],
        )
        .expect("valid change set");
        repository
            .record_change_set(&change_set)
            .expect("consistent owners record");

        let session = repository
            .record_session(project_id(), Some("codex"), None, timestamp(15))
            .expect("records session");
        let mismatch = ChangeSet::new(
            project_id(),
            session,
            other_operation,
            timestamp(16),
            vec![FileChange::created("src/other.rs", state(b"content", false)).expect("change")],
        )
        .expect("valid change set");
        let error = repository
            .record_change_set(&mismatch)
            .expect_err("operation belongs to another session");
        assert!(matches!(error, StorageError::Conflict { .. }));
        assert!(error.to_string().contains("does not belong"));
    }
}
