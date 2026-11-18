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
    ActivityEntry, ActivityPage, ActivityQuery, ChangeKind, ChangeSet, ChangeSetId, ContentHash,
    FileChange, FileState, OperationId, ProjectId, SessionId, Timestamp,
};
use rusqlite::types::Value;
use rusqlite::{
    params, params_from_iter, Connection, OptionalExtension, Row, Transaction, TransactionBehavior,
};

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

const CHANGE_SET_COLUMNS: &str =
    "SELECT id, project_id, session_id, operation_id, created_at FROM change_sets";

const FILE_CHANGE_COLUMNS: &str = "SELECT path, change_kind, before_hash, after_hash, \
     before_size, after_size, before_executable, after_executable, \
     before_mode, after_mode FROM file_changes";

/// Tables one activity entry is built from.
///
/// `sessions` is joined with a left join on purpose: the foreign key guarantees
/// a session row, but a history listing must still show a change set whose
/// session row is missing from an older or damaged database instead of silently
/// hiding it. A missing session yields no agent name.
const ACTIVITY_FROM: &str = " FROM change_sets cs LEFT JOIN sessions s ON s.id = cs.session_id";

/// Selected columns of one activity entry.
///
/// File counts are correlated subqueries over `file_changes` instead of a
/// `GROUP BY` join: the outer query stays one row per change set, so filtering,
/// ordering, `LIMIT` and the total count can all reuse the same `WHERE` clause
/// without a `DISTINCT` over the joined rows.
///
/// The created/modified/deleted counts follow the stored
/// `file_changes.change_kind` column, the same authoritative value the detail
/// reader ([`FileChangeRow::read`] → [`file_change_from_row`]) parses. Counting
/// the column and rendering the detail therefore derive a file's kind from one
/// source, so a list can never disagree with the entry it opens. The literals
/// are the [`ChangeKind::as_str`] values the repository writes.
///
/// Historically the counts were derived from before/after hash nullability,
/// which the repository maintains as an invariant of the stored kind:
///
/// - `before_hash IS NULL AND after_hash IS NOT NULL` → created
/// - `before_hash IS NOT NULL AND after_hash IS NOT NULL` → modified
/// - `before_hash IS NOT NULL AND after_hash IS NULL` → deleted
///
/// That pattern describes rows this repository writes, but it is only
/// informational: a row that violates it (written outside the repository) is
/// still counted by its `change_kind`, matching what the detail view reads.
///
/// `COUNT(CASE ...)` rather than `SUM` keeps a change set without file rows at
/// `0` instead of `NULL`, and avoids the `FILTER` clause, which older SQLite
/// builds do not parse.
const ACTIVITY_COLUMNS: &str = "SELECT cs.id, cs.project_id, cs.session_id, cs.operation_id, \
     s.agent_name, cs.created_at, \
     (SELECT COUNT(*) FROM file_changes fc WHERE fc.change_set_id = cs.id), \
     (SELECT COUNT(CASE WHEN fc.change_kind = 'created' THEN 1 END) \
        FROM file_changes fc WHERE fc.change_set_id = cs.id), \
     (SELECT COUNT(CASE WHEN fc.change_kind = 'modified' THEN 1 END) \
        FROM file_changes fc WHERE fc.change_set_id = cs.id), \
     (SELECT COUNT(CASE WHEN fc.change_kind = 'deleted' THEN 1 END) \
        FROM file_changes fc WHERE fc.change_set_id = cs.id)";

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
    ///
    /// Names are stored verbatim: only a blank name is rejected, so a padded
    /// name keeps its padding. Readers that present or filter on the name trim
    /// it, which is why they never assume the stored value is normalized.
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

    /// Loads one page of the activity history, newest first.
    ///
    /// The query's filters are combined with `AND`; the entries are ordered by
    /// `created_at DESC, id DESC`, the same deterministic order every other
    /// listing uses, so paging can never repeat or skip a row. `offset` skips
    /// that many matches and an offset at or past the end returns an empty page.
    ///
    /// File counts are computed in SQL from the stored `change_kind` column, so
    /// the history screen gets created/modified/deleted totals without loading
    /// the file changes themselves, and those totals match the detail view. The
    /// page carries the total match count so "showing 21-40 of 312" never needs
    /// a second, possibly inconsistent query.
    ///
    /// Both statements read the same connection handle, so the page and its
    /// total always describe the same state of the database. Nothing is written.
    pub fn list_activity(&self, query: &ActivityQuery) -> StorageResult<ActivityPage> {
        let filter = ActivityFilter::compile(query)?;
        let limit = sql_limit(query.limit);
        let offset = sql_offset(query.offset);

        self.database.with_connection(|connection| {
            let total: i64 = connection.query_row(
                &format!("SELECT COUNT(*){ACTIVITY_FROM}{}", filter.where_clause),
                params_from_iter(filter.params.iter()),
                |row| row.get(0),
            )?;
            let total = u64::try_from(total).map_err(|_| StorageError::Corrupted {
                message: format!("activity total count is negative: {total}"),
            })?;

            // `limit == 0` mirrors the other bounded listings: a valid request
            // that returns no rows, while still reporting the real total.
            let mut entries = Vec::new();
            if limit > 0 {
                let mut page_params = filter.params.clone();
                page_params.push(Value::Integer(limit));
                page_params.push(Value::Integer(offset));

                let sql = format!(
                    "{ACTIVITY_COLUMNS}{ACTIVITY_FROM}{} \
                     ORDER BY cs.created_at DESC, cs.id DESC LIMIT ? OFFSET ?",
                    filter.where_clause
                );
                let mut statement = connection.prepare(&sql)?;
                let rows =
                    statement.query_map(params_from_iter(page_params.iter()), ActivityRow::read)?;
                for row in rows {
                    entries.push(activity_entry_from_row(row?)?);
                }
            }

            Ok(ActivityPage::new(entries, total)?)
        })
    }

    /// Lists the agent names recorded on sessions, for filter options.
    ///
    /// `project_id` scopes the list to one project; `None` covers every project.
    /// Names are trimmed, blank names (and sessions without an agent) are
    /// omitted, and the result is deduplicated and ordered case-insensitively,
    /// with the raw name as a deterministic tiebreak for names that differ only
    /// in case. The stored value may carry surrounding padding, so the listed
    /// form is the trimmed name; [`ActivityFilter::compile`] trims the stored
    /// column the same way, which keeps a listed option usable as a filter.
    pub fn distinct_agent_names(
        &self,
        project_id: Option<ProjectId>,
    ) -> StorageResult<Vec<String>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT DISTINCT TRIM(agent_name) AS agent FROM sessions
                 WHERE agent_name IS NOT NULL AND TRIM(agent_name) <> ''
                   AND (?1 IS NULL OR project_id = ?1)
                 ORDER BY agent COLLATE NOCASE ASC, agent ASC",
            )?;
            let rows = statement.query_map([project_id.map(ProjectId::get)], |row| {
                row.get::<_, String>(0)
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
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

/// Compiled `WHERE` clause and bound values of one activity query.
struct ActivityFilter {
    /// Empty, or `" WHERE ..."` ready to append to [`ACTIVITY_FROM`].
    where_clause: String,
    /// Values for the `?` placeholders of the clause, in order.
    params: Vec<Value>,
}

impl ActivityFilter {
    /// Validates the filter values and compiles them into one SQL fragment.
    ///
    /// Every condition is appended with `AND`, so an entry must match all of
    /// them. The same fragment serves the page query and the total count.
    fn compile(query: &ActivityQuery) -> StorageResult<Self> {
        let mut conditions = Vec::new();
        let mut params = Vec::new();

        if let Some(project_id) = query.project_id {
            conditions.push("cs.project_id = ?".to_string());
            params.push(Value::Integer(project_id.get()));
        }

        if let Some(agent) = &query.agent {
            validate_non_empty(agent, "agent filter")?;
            // [`SqliteChangeRepository::distinct_agent_names`] lists
            // `TRIM(agent_name)`, and the stored value may still carry
            // surrounding padding: `record_session` only rejects a blank name,
            // it does not trim before persisting. Comparing the trimmed input
            // against `TRIM(s.agent_name)` makes every listed option select the
            // sessions it came from. `TRIM(NULL)` stays NULL, so a session
            // without an agent never matches.
            conditions.push("TRIM(s.agent_name) = ?".to_string());
            params.push(Value::Text(agent.trim().to_string()));
        }

        if let Some(path) = &query.file_path {
            // `instr` is an exact, case-sensitive substring test. SQLite's
            // default `LIKE` is case-insensitive for ASCII, its case behaviour
            // depends on the connection's `case_sensitive_like` pragma, and a
            // `%` or `_` typed by the user would silently act as a wildcard.
            conditions.push(
                "EXISTS (SELECT 1 FROM file_changes fc WHERE fc.change_set_id = cs.id \
                 AND instr(fc.path, ?) > 0)"
                    .to_string(),
            );
            params.push(Value::Text(path_fragment(path)?));
        }

        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", conditions.join(" AND "))
        };

        Ok(Self {
            where_clause,
            params,
        })
    }
}

/// Raw column values of one activity row, before domain validation.
struct ActivityRow {
    id: i64,
    project_id: i64,
    session_id: i64,
    operation_id: i64,
    agent_name: Option<String>,
    created_at: i64,
    file_count: i64,
    created_count: i64,
    modified_count: i64,
    deleted_count: i64,
}

impl ActivityRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            project_id: row.get(1)?,
            session_id: row.get(2)?,
            operation_id: row.get(3)?,
            agent_name: row.get(4)?,
            created_at: row.get(5)?,
            file_count: row.get(6)?,
            created_count: row.get(7)?,
            modified_count: row.get(8)?,
            deleted_count: row.get(9)?,
        })
    }
}

/// Rebuilds one activity entry from a stored row.
fn activity_entry_from_row(row: ActivityRow) -> StorageResult<ActivityEntry> {
    let change_set_id = ChangeSetId::new(row.id).map_err(|error| StorageError::Corrupted {
        message: format!("stored activity change set id is invalid: {error}"),
    })?;
    let project_id = ProjectId::new(row.project_id).map_err(|error| StorageError::Corrupted {
        message: format!("stored activity project id is invalid: {error}"),
    })?;
    let session_id = SessionId::new(row.session_id).map_err(|error| StorageError::Corrupted {
        message: format!("stored activity session id is invalid: {error}"),
    })?;
    let operation_id =
        OperationId::new(row.operation_id).map_err(|error| StorageError::Corrupted {
            message: format!("stored activity operation id is invalid: {error}"),
        })?;
    let created_at =
        Timestamp::from_millis(row.created_at).map_err(|error| StorageError::Corrupted {
            message: format!("stored activity created_at is invalid: {error}"),
        })?;

    Ok(ActivityEntry::new(
        change_set_id,
        project_id,
        session_id,
        operation_id,
        row.agent_name,
        created_at,
        row_count(row.file_count, "file")?,
        row_count(row.created_count, "created")?,
        row_count(row.modified_count, "modified")?,
        row_count(row.deleted_count, "deleted")?,
    )?)
}

/// Converts a `COUNT(*)` value into a usable row count.
fn row_count(value: i64, field: &str) -> StorageResult<usize> {
    usize::try_from(value).map_err(|_| StorageError::Corrupted {
        message: format!("stored activity {field} count is negative: {value}"),
    })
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

/// Converts a `u64` offset into its SQLite representation.
///
/// An offset that does not fit is clamped to the largest representable value,
/// which selects no rows: pagination past the end is an empty page, not an
/// error.
fn sql_offset(offset: u64) -> i64 {
    i64::try_from(offset).unwrap_or(i64::MAX)
}

/// Normalizes a user-typed file filter into the portable stored form.
///
/// The value is a fragment, not a full path, so it is only made comparable with
/// the stored paths: `\` separators are accepted on every platform (the UI may
/// run on Windows while the project was recorded elsewhere) and redundant `.`
/// components are dropped. An empty or component-less filter is rejected rather
/// than treated as "no filter", because silently listing everything after the
/// user asked to narrow the list would be misleading.
fn path_fragment(path: &Path) -> StorageResult<String> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return Err(StorageError::InvalidInput {
            message: "file filter must not be empty".to_string(),
        });
    }

    portable_path(Path::new(&raw.replace('\\', "/")))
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
    use std::path::PathBuf;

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

    /// Registers a second project, so cross-project listings can be tested.
    fn add_project(database: &Database, id: i64, root: &str) {
        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 0, 0)",
                    params![id, format!("project {id}"), root],
                )?;
                Ok(())
            })
            .expect("project");
    }

    /// Records a session and one operation inside `project`.
    fn session_in(
        repository: &SqliteChangeRepository,
        project: ProjectId,
        agent: Option<&str>,
    ) -> (SessionId, OperationId) {
        let session = repository
            .record_session(project, agent, Some("run-1"), timestamp(10))
            .expect("records session");
        let operation = repository
            .record_operation(session, "agent", "agent", None, timestamp(11))
            .expect("records operation");
        (session, operation)
    }

    /// Records a change set that creates every path with content derived from it.
    fn record_creates(
        database: &Database,
        repository: &SqliteChangeRepository,
        project: ProjectId,
        session: SessionId,
        operation: OperationId,
        created_at: i64,
        paths: &[&str],
    ) -> ChangeSetId {
        let changes = paths
            .iter()
            .map(|path| {
                let content = path.as_bytes();
                store_snapshot(database, content);
                FileChange::created(*path, state(content, false)).expect("valid change")
            })
            .collect();
        let change_set =
            ChangeSet::new(project, session, operation, timestamp(created_at), changes)
                .expect("valid change set");
        repository
            .record_change_set(&change_set)
            .expect("records change set")
    }

    /// Reads the ordered change set ids of one activity page.
    fn activity_ids(page: &ActivityPage) -> Vec<ChangeSetId> {
        page.entries()
            .iter()
            .map(ActivityEntry::change_set_id)
            .collect()
    }

    fn activity_query(limit: usize) -> ActivityQuery {
        ActivityQuery {
            limit,
            ..ActivityQuery::default()
        }
    }

    #[test]
    fn activity_is_newest_first_with_stable_id_tiebreak_and_file_counts() {
        let (database, repository) = repository();
        let (session, operation) = session_in(&repository, project_id(), Some("codex"));

        // One change set holding one file of each kind.
        store_snapshot(&database, b"new");
        store_snapshot(&database, b"old");
        store_snapshot(&database, b"gone");
        let mixed = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(100),
            vec![
                FileChange::created("src/new.rs", state(b"new", false)).expect("created"),
                FileChange::modified("src/old.rs", state(b"old", false), state(b"new", false))
                    .expect("modified"),
                FileChange::deleted("src/gone.rs", state(b"gone", false)).expect("deleted"),
            ],
        )
        .expect("valid change set");
        let mixed = repository.record_change_set(&mixed).expect("records");

        let newer = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            operation,
            200,
            &["src/only.rs"],
        );
        // Two change sets recorded at the same millisecond must stay ordered by
        // their descending identifier, otherwise paging could repeat a row.
        let tie_first = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            operation,
            300,
            &["src/tie_first.rs"],
        );
        let tie_second = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            operation,
            300,
            &["src/tie_second.rs"],
        );
        assert!(tie_second.get() > tie_first.get());

        let page = repository
            .list_activity(&activity_query(10))
            .expect("lists activity");
        assert_eq!(page.total(), 4);
        assert_eq!(
            activity_ids(&page),
            vec![tie_second, tie_first, newer, mixed]
        );

        let newest = &page.entries()[0];
        assert_eq!(newest.project_id(), project_id());
        assert_eq!(newest.session_id(), session);
        assert_eq!(newest.operation_id(), operation);
        assert_eq!(newest.agent_name(), Some("codex"));
        assert_eq!(newest.created_at(), timestamp(300));
        assert_eq!(newest.file_count(), 1);
        assert_eq!(newest.created_count(), 1);
        assert_eq!(newest.modified_count(), 0);
        assert_eq!(newest.deleted_count(), 0);

        let mixed_entry = page
            .entries()
            .iter()
            .find(|entry| entry.change_set_id() == mixed)
            .expect("mixed entry");
        assert_eq!(mixed_entry.created_at(), timestamp(100));
        assert_eq!(mixed_entry.file_count(), 3);
        assert_eq!(mixed_entry.created_count(), 1);
        assert_eq!(mixed_entry.modified_count(), 1);
        assert_eq!(mixed_entry.deleted_count(), 1);
    }

    #[test]
    fn activity_filters_combine_project_agent_and_file() {
        let (database, repository) = repository();
        add_project(&database, 2, "/work/other");
        let project_two = ProjectId::new(2).expect("valid project id");

        let (codex_one, codex_one_op) = session_in(&repository, project_id(), Some("codex"));
        let (codex_two, codex_two_op) = session_in(&repository, project_id(), Some("codex"));
        let (claude, claude_op) = session_in(&repository, project_id(), Some("claude"));
        let (anonymous, anonymous_op) = session_in(&repository, project_id(), None);
        let (other_codex, other_codex_op) = session_in(&repository, project_two, Some("codex"));

        let handler = record_creates(
            &database,
            &repository,
            project_id(),
            codex_one,
            codex_one_op,
            100,
            &["src/api/handler.rs"],
        );
        let ui = record_creates(
            &database,
            &repository,
            project_id(),
            codex_two,
            codex_two_op,
            200,
            &["src/ui.rs"],
        );
        let client = record_creates(
            &database,
            &repository,
            project_id(),
            claude,
            claude_op,
            300,
            &["src/api/client.rs"],
        );
        let server = record_creates(
            &database,
            &repository,
            project_two,
            other_codex,
            other_codex_op,
            400,
            &["src/api/server.rs"],
        );
        let anonymous_api = record_creates(
            &database,
            &repository,
            project_id(),
            anonymous,
            anonymous_op,
            500,
            &["src/api/anon.rs"],
        );

        // Project filter alone.
        let page = repository
            .list_activity(&ActivityQuery {
                project_id: Some(project_id()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists project history");
        assert_eq!(
            activity_ids(&page),
            vec![anonymous_api, client, ui, handler]
        );
        assert_eq!(page.total(), 4);

        // Agent filter alone spans every project.
        let page = repository
            .list_activity(&ActivityQuery {
                agent: Some("codex".to_string()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists agent history");
        assert_eq!(activity_ids(&page), vec![server, ui, handler]);
        assert_eq!(page.total(), 3);

        // File filter alone matches the fragment in any project.
        let page = repository
            .list_activity(&ActivityQuery {
                file_path: Some(PathBuf::from("api")),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists file history");
        assert_eq!(
            activity_ids(&page),
            vec![anonymous_api, server, client, handler]
        );
        assert_eq!(page.total(), 4);

        // Project + agent.
        let page = repository
            .list_activity(&ActivityQuery {
                project_id: Some(project_id()),
                agent: Some("codex".to_string()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists project agent history");
        assert_eq!(activity_ids(&page), vec![ui, handler]);
        assert_eq!(page.total(), 2);

        // Agent + file.
        let page = repository
            .list_activity(&ActivityQuery {
                agent: Some("codex".to_string()),
                file_path: Some(PathBuf::from("api/handl")),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists agent file history");
        assert_eq!(activity_ids(&page), vec![handler]);
        assert_eq!(page.total(), 1);

        // All three filters.
        let page = repository
            .list_activity(&ActivityQuery {
                project_id: Some(project_id()),
                agent: Some("codex".to_string()),
                file_path: Some(PathBuf::from("api")),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists fully filtered history");
        assert_eq!(activity_ids(&page), vec![handler]);
        assert_eq!(page.total(), 1);

        // A filter combination that no entry satisfies is an empty page.
        let page = repository
            .list_activity(&ActivityQuery {
                project_id: Some(project_two),
                agent: Some("claude".to_string()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists nothing");
        assert!(page.is_empty());
        assert_eq!(page.total(), 0);

        // A session without an agent never matches an agent filter.
        let page = repository
            .list_activity(&ActivityQuery {
                agent: Some("claude".to_string()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists claude history");
        assert_eq!(activity_ids(&page), vec![client]);
    }

    #[test]
    fn activity_file_filter_is_a_case_sensitive_literal_substring() {
        let (database, repository) = repository();
        let (session, operation) = session_in(&repository, project_id(), Some("codex"));

        let nested = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            operation,
            100,
            &["ui/components/button.tsx"],
        );
        let top = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            operation,
            200,
            &["src/api/client.rs"],
        );
        let percent = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            operation,
            300,
            &["src/100%.rs"],
        );

        let filter = |path: &str| {
            repository
                .list_activity(&ActivityQuery {
                    file_path: Some(PathBuf::from(path)),
                    limit: 10,
                    ..ActivityQuery::default()
                })
                .expect("lists file history")
        };

        // A nested fragment and a directory fragment both match.
        assert_eq!(activity_ids(&filter("components/button")), vec![nested]);
        assert_eq!(activity_ids(&filter("components")), vec![nested]);

        // Calls carry `./` or Windows separators; both normalize to the stored
        // portable form.
        assert_eq!(activity_ids(&filter("./src/api")), vec![top]);
        assert_eq!(activity_ids(&filter("src\\api")), vec![top]);
        assert_eq!(activity_ids(&filter("./src\\api")), vec![top]);

        // Matching is exact-case: only the stored spelling matches.
        assert!(filter("SRC/API").is_empty());
        assert!(filter("src/never").is_empty());

        // A `%` typed by the user is literal text, not a wildcard.
        assert_eq!(activity_ids(&filter("%")), vec![percent]);

        // An explicit empty filter is invalid input, never "no filter".
        let error = repository
            .list_activity(&ActivityQuery {
                file_path: Some(PathBuf::from("")),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect_err("empty file filter must be rejected");
        assert!(
            matches!(error, StorageError::InvalidInput { .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("file filter"));

        let error = repository
            .list_activity(&ActivityQuery {
                file_path: Some(PathBuf::from("   ")),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect_err("blank file filter must be rejected");
        assert!(
            matches!(error, StorageError::InvalidInput { .. }),
            "{error:?}"
        );

        let error = repository
            .list_activity(&ActivityQuery {
                agent: Some("  ".to_string()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect_err("blank agent filter must be rejected");
        assert!(
            matches!(error, StorageError::InvalidInput { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn activity_pages_are_disjoint_complete_and_bounded() {
        let (database, repository) = repository();
        let (session, operation) = session_in(&repository, project_id(), Some("codex"));

        let mut newest_first = Vec::new();
        for index in 0..5 {
            let path = format!("src/file{index}.rs");
            newest_first.push(record_creates(
                &database,
                &repository,
                project_id(),
                session,
                operation,
                100 + i64::from(index),
                &[path.as_str()],
            ));
        }
        newest_first.reverse();

        let page = |offset: u64, limit: usize| {
            repository
                .list_activity(&ActivityQuery {
                    offset,
                    limit,
                    ..ActivityQuery::default()
                })
                .expect("lists activity page")
        };

        let first = page(0, 2);
        let second = page(2, 2);
        let third = page(4, 2);
        assert_eq!(activity_ids(&first), newest_first[0..2].to_vec());
        assert_eq!(activity_ids(&second), newest_first[2..4].to_vec());
        assert_eq!(activity_ids(&third), vec![newest_first[4]]);

        // Pages are disjoint and together reproduce the full order.
        let mut collected = activity_ids(&first);
        collected.extend(activity_ids(&second));
        collected.extend(activity_ids(&third));
        assert_eq!(collected, newest_first);

        // The total describes the filters, not the window.
        for page in [&first, &second, &third] {
            assert_eq!(page.total(), 5);
        }

        // Past the end, and an offset too large for SQLite: empty, not an error.
        let past_end = page(5, 2);
        assert!(past_end.is_empty());
        assert_eq!(past_end.total(), 5);
        let huge = page(u64::MAX, 2);
        assert!(huge.is_empty());
        assert_eq!(huge.total(), 5);

        // `limit == 0` returns nothing but still reports the total.
        let none = page(0, 0);
        assert!(none.is_empty());
        assert_eq!(none.total(), 5);

        // A page smaller than the remaining rows keeps the offset semantics.
        let tail = page(3, 10);
        assert_eq!(activity_ids(&tail), newest_first[3..].to_vec());
    }

    #[test]
    fn distinct_agent_names_are_trimmed_unique_and_ordered() {
        let (database, repository) = repository();
        add_project(&database, 2, "/work/other");
        let project_two = ProjectId::new(2).expect("valid project id");

        assert!(repository
            .distinct_agent_names(None)
            .expect("lists names")
            .is_empty());

        let _ = session_in(&repository, project_id(), Some("codex"));
        let _ = session_in(&repository, project_id(), Some("codex"));
        let _ = session_in(&repository, project_id(), Some("Beta"));
        let _ = session_in(&repository, project_id(), Some("  spaced  "));
        let _ = session_in(&repository, project_id(), None);
        let _ = session_in(&repository, project_two, Some("zeta"));

        assert_eq!(
            repository.distinct_agent_names(None).expect("lists names"),
            vec![
                "Beta".to_string(),
                "codex".to_string(),
                "spaced".to_string(),
                "zeta".to_string()
            ]
        );
        assert_eq!(
            repository
                .distinct_agent_names(Some(project_id()))
                .expect("lists project names"),
            vec![
                "Beta".to_string(),
                "codex".to_string(),
                "spaced".to_string()
            ]
        );
        assert!(repository
            .distinct_agent_names(Some(ProjectId::new(99).expect("valid id")))
            .expect("lists nothing")
            .is_empty());
    }

    #[test]
    fn a_listed_agent_name_selects_its_activity_despite_stored_padding() {
        let (database, repository) = repository();

        // `record_session` only rejects a blank name; it stores the value
        // verbatim, so the padding really lands in the database.
        let (spaced, spaced_operation) = session_in(&repository, project_id(), Some("  spaced  "));
        assert_eq!(
            repository
                .session_agent_name(spaced)
                .expect("reads the stored name"),
            Some("  spaced  ".to_string())
        );

        let (plain, plain_operation) = session_in(&repository, project_id(), Some("plain"));
        let spaced_set = record_creates(
            &database,
            &repository,
            project_id(),
            spaced,
            spaced_operation,
            100,
            &["src/spaced.rs"],
        );
        let plain_set = record_creates(
            &database,
            &repository,
            project_id(),
            plain,
            plain_operation,
            200,
            &["src/plain.rs"],
        );

        // The dropdown offers the trimmed form of the stored name ...
        assert_eq!(
            repository.distinct_agent_names(None).expect("lists names"),
            vec!["plain".to_string(), "spaced".to_string()]
        );

        // ... and that exact option selects the change set it was derived from.
        // Comparing the raw column would return zero rows here.
        let page = repository
            .list_activity(&ActivityQuery {
                agent: Some("spaced".to_string()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists padded agent history");
        assert_eq!(activity_ids(&page), vec![spaced_set]);
        assert_eq!(page.total(), 1);
        assert_eq!(page.entries()[0].agent_name(), Some("  spaced  "));

        // A caller that re-sends the padded spelling is trimmed the same way and
        // still lands on the same rows.
        let page = repository
            .list_activity(&ActivityQuery {
                agent: Some("  spaced  ".to_string()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists padded agent history");
        assert_eq!(activity_ids(&page), vec![spaced_set]);

        // Trimming does not merge distinct names: the other agent stays separate.
        let page = repository
            .list_activity(&ActivityQuery {
                agent: Some("plain".to_string()),
                limit: 10,
                ..ActivityQuery::default()
            })
            .expect("lists plain agent history");
        assert_eq!(activity_ids(&page), vec![plain_set]);
    }

    #[test]
    fn activity_counts_follow_change_kind_not_hash_nullability() {
        let (database, repository) = repository();
        let (session, operation) = session_in(&repository, project_id(), Some("codex"));

        // A consistent change set: one created file, counted and rendered alike.
        let set = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            operation,
            100,
            &["src/real.rs"],
        );

        // Two fixture rows written outside the repository whose stored kind and
        // hash nullability disagree: the hashes describe a creation and a
        // deletion, the `change_kind` column says the opposite pair.
        let divergent_created_hash = store_snapshot(&database, b"divergent created");
        let divergent_deleted_hash = store_snapshot(&database, b"divergent deleted");
        let divergent_created_size = i64::try_from(b"divergent created".len()).expect("fits");
        let divergent_deleted_size = i64::try_from(b"divergent deleted".len()).expect("fits");
        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO file_changes
                        (change_set_id, path, change_kind, before_hash, after_hash,
                         before_size, after_size, before_executable, after_executable)
                     VALUES (?1, 'src/kind_says_deleted.rs', 'deleted', NULL, ?2, NULL, ?3, 0, 0)",
                    params![
                        set.get(),
                        divergent_created_hash.as_str(),
                        divergent_created_size
                    ],
                )?;
                connection.execute(
                    "INSERT INTO file_changes
                        (change_set_id, path, change_kind, before_hash, after_hash,
                         before_size, after_size, before_executable, after_executable)
                     VALUES (?1, 'src/kind_says_modified.rs', 'modified', ?2, ?3, ?4, NULL, 0, 0)",
                    params![
                        set.get(),
                        divergent_deleted_hash.as_str(),
                        divergent_created_hash.as_str(),
                        divergent_deleted_size
                    ],
                )?;
                Ok(())
            })
            .expect("divergent fixture rows");

        // The counts follow `change_kind`, like the detail reader does. Deriving
        // them from the hashes would report created = 2, modified = 0.
        let page = repository
            .list_activity(&activity_query(10))
            .expect("lists activity");
        assert_eq!(page.total(), 1);
        let entry = &page.entries()[0];
        assert_eq!(entry.change_set_id(), set);
        assert_eq!(entry.file_count(), 3);
        assert_eq!(entry.created_count(), 1);
        assert_eq!(entry.modified_count(), 1);
        assert_eq!(entry.deleted_count(), 1);

        // Such a row is corrupt, and the detail read says so instead of picking
        // one of the two contradictory sources. That is why the list and the
        // detail can only disagree for data this repository never writes.
        let error = repository
            .change_set(set)
            .expect_err("a stored/detail kind mismatch must be reported");
        assert!(matches!(error, StorageError::Corrupted { .. }), "{error:?}");
        assert!(error.to_string().contains("stored change kind"), "{error}");
    }
}
