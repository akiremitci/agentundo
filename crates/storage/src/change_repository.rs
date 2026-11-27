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
    ActivityDimension, ActivityEntry, ActivityPage, ActivityQuery, ActivityStatBucket,
    ActivityStats, AgentId, ChangeKind, ChangeSet, ChangeSetId, ContentHash, ExecutionSegmentId,
    FileChange, FileState, OperationId, ProjectId, SessionId, Timestamp, ToolId, ToolInstanceId,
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
     before_mode, after_mode, insertions, deletions FROM file_changes";

/// Tables one activity entry is built from.
///
/// `sessions` and `operations` are joined with left joins on purpose: the
/// foreign keys guarantee both rows, but a history listing must still show a
/// change set whose owner row is missing from an older or damaged database
/// instead of silently hiding it. A missing session yields no agent name, and a
/// missing operation yields no provider or model, which keeps the provider and
/// model filters from matching such an entry. Both joins are on primary keys, so
/// they never duplicate an outer row.
const ACTIVITY_FROM: &str = " FROM change_sets cs \
     LEFT JOIN sessions s ON s.id = cs.session_id \
     LEFT JOIN operations o ON o.id = cs.operation_id";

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

/// Base of every activity statistics query.
///
/// One row per (operation, change set) pair, with the four grouping labels
/// resolved once and the file count of that change set materialized. Aggregating
/// this common base keeps the totals and the four dimensions consistent: they
/// all describe the same matched operations, and only the `GROUP BY` differs.
///
/// Labels are `NULLIF(TRIM(...), '')`, so a stored value that is absent or only
/// padding becomes `NULL`. The caller reports that as the unknown bucket instead
/// of inventing a label.
///
/// The `LEFT JOIN` is required: an operation may exist without a change set, and
/// statistics count it as an operation with zero change sets.
const STATS_MATCHED: &str = "WITH matched AS (
        SELECT o.id AS operation_id,
               NULLIF(TRIM(s.agent_name), '') AS agent_label,
               NULLIF(TRIM(o.provider), '') AS provider_label,
               NULLIF(TRIM(o.model), '') AS model_label,
               NULLIF(TRIM(s.task_ref), '') AS task_label,
               cs.id AS change_set_id,
               (SELECT COUNT(*) FROM file_changes fc WHERE fc.change_set_id = cs.id)
                   AS file_count
        FROM operations o
        JOIN sessions s ON s.id = o.session_id
        LEFT JOIN change_sets cs ON cs.operation_id = o.id";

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
const OPERATION_VOCABULARY: &[&str] = &["agent", "user", "cli", "watcher", "code_improvement"];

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
    ///
    /// This is the untracked form: the session records no parent session and no
    /// task reference. Use [`Self::record_session_with_tracking`] when the caller
    /// knows them.
    pub fn record_session(
        &self,
        project_id: ProjectId,
        agent_name: Option<&str>,
        external_ref: Option<&str>,
        started_at: Timestamp,
    ) -> StorageResult<SessionId> {
        self.record_session_with_tracking(
            project_id,
            agent_name,
            external_ref,
            None,
            None,
            started_at,
        )
    }

    /// Records the start of a session together with its tracking context.
    ///
    /// `parent_session_id` links a sub-agent run to the session that spawned it.
    /// The parent must already exist and belong to `project_id`: a cross-project
    /// link would make a session tree leak another project's history, so it is
    /// rejected instead of stored. `task_ref` is the free-form task the session
    /// works on.
    ///
    /// Both values are optional and are stored exactly as given. An absent value
    /// stays `NULL`: the repository never derives a parent from timing or a task
    /// from the agent name, because a guessed link would later scope undo and
    /// preview to the wrong history.
    pub fn record_session_with_tracking(
        &self,
        project_id: ProjectId,
        agent_name: Option<&str>,
        external_ref: Option<&str>,
        parent_session_id: Option<SessionId>,
        task_ref: Option<&str>,
        started_at: Timestamp,
    ) -> StorageResult<SessionId> {
        if let Some(agent_name) = agent_name {
            validate_non_empty(agent_name, "agent name")?;
        }
        if let Some(external_ref) = external_ref {
            validate_non_empty(external_ref, "external reference")?;
        }
        if let Some(task_ref) = task_ref {
            validate_non_empty(task_ref, "task reference")?;
        }

        self.database.with_connection(|connection| {
            if let Some(parent) = parent_session_id {
                ensure_parent_session(connection, project_id, parent)?;
            }

            connection
                .execute(
                    "INSERT INTO sessions
                        (project_id, started_at, agent_name, external_ref,
                         parent_session_id, task_ref)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        project_id.get(),
                        started_at.as_millis(),
                        agent_name,
                        external_ref,
                        parent_session_id.map(SessionId::get),
                        task_ref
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
    ///
    /// This is the untracked form: the operation records neither a provider nor a
    /// model. Use [`Self::record_operation_with_model`] when the caller knows
    /// them.
    pub fn record_operation(
        &self,
        session_id: SessionId,
        kind: &str,
        source: &str,
        instruction: Option<&str>,
        created_at: Timestamp,
    ) -> StorageResult<OperationId> {
        self.record_operation_with_model(
            session_id,
            kind,
            source,
            instruction,
            None,
            None,
            created_at,
        )
    }

    /// Records a single operation together with the provider and model in use.
    ///
    /// Both live on the operation rather than the session because an agent may
    /// switch model mid-session: the recorded value must describe the moment the
    /// operation happened. A `None` value stays `NULL`, meaning "not recorded";
    /// it is never defaulted from the provider, the agent or the previous
    /// operation.
    #[allow(clippy::too_many_arguments)]
    pub fn record_operation_with_model(
        &self,
        session_id: SessionId,
        kind: &str,
        source: &str,
        instruction: Option<&str>,
        provider: Option<&str>,
        model: Option<&str>,
        created_at: Timestamp,
    ) -> StorageResult<OperationId> {
        validate_choice(kind, OPERATION_VOCABULARY, "operation kind")?;
        validate_choice(source, OPERATION_VOCABULARY, "operation source")?;
        if let Some(instruction) = instruction {
            validate_non_empty(instruction, "operation instruction")?;
        }
        if let Some(provider) = provider {
            validate_non_empty(provider, "provider")?;
        }
        if let Some(model) = model {
            validate_non_empty(model, "model")?;
        }

        self.database.with_connection(|connection| {
            connection
                .execute(
                    "INSERT INTO operations
                        (session_id, kind, source, instruction, provider, model, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        session_id.get(),
                        kind,
                        source,
                        instruction,
                        provider,
                        model,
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

    /// Records an operation with its full integration attribution.
    ///
    /// This is the superset of [`Self::record_operation_with_model`]: it also
    /// stores the tool, tool instance, agent, execution segment, router and the
    /// attribution's source and confidence. Every value is optional and is
    /// stored exactly as given; an absent value stays `NULL`, so an integration
    /// that cannot observe a fact never invents one.
    pub fn record_operation_with_attribution(
        &self,
        session_id: SessionId,
        attribution: &OperationAttribution<'_>,
        created_at: Timestamp,
    ) -> StorageResult<OperationId> {
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let operation = insert_operation(&transaction, session_id, attribution, created_at)?;
            transaction.commit()?;
            Ok(operation)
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
    ///
    /// An operation records at most one change set. Recording a second one is
    /// rejected with a [`StorageError::Conflict`] naming the operation and the
    /// change set that already exists. The schema enforces the same rule with a
    /// unique index, so a duplicate written by another process is still refused
    /// instead of silently splitting one operation into two histories.
    pub fn record_change_set(&self, change_set: &ChangeSet) -> StorageResult<ChangeSetId> {
        validate_change_set_for_insert(change_set)?;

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
            let id = insert_change_set_with_values(&transaction, change_set, &values)?;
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

    /// Loads the change sets recorded for one operation inside a project.
    pub fn change_sets_for_operation(
        &self,
        project_id: ProjectId,
        operation_id: OperationId,
        limit: usize,
    ) -> StorageResult<Vec<ChangeSet>> {
        self.query_change_sets_with(
            "SELECT cs.id, cs.project_id, cs.session_id, cs.operation_id, cs.created_at
             FROM change_sets cs
             WHERE cs.project_id = ?1 AND cs.operation_id = ?2
             ORDER BY cs.created_at DESC, cs.id DESC LIMIT ?3",
            &[&project_id.get(), &operation_id.get(), &sql_limit(limit)],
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

    /// Loads the newest change sets matching a hierarchical scope.
    ///
    /// The scope is resolved against the *effective* attribution: an
    /// annotation links a watcher-recorded revision to a tool run without
    /// creating a second change set, so the revision is selected once. Every
    /// identifier is a stored id or an exact stored key, never a display name
    /// matched by similarity. All conditions apply inside `project_id`, so a
    /// selection can never cross a project boundary.
    pub fn change_sets_for_scope(
        &self,
        project_id: ProjectId,
        scope: &crate::hierarchy::ScopeQuery,
        limit: usize,
    ) -> StorageResult<Vec<ChangeSet>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        scope.validate()?;
        if scope.agent_subtree && scope.agent.is_none() {
            return Err(StorageError::InvalidInput {
                message: "an agent subtree scope requires an agent id".to_string(),
            });
        }

        let mut sql = format!(
            "WITH RECURSIVE {}",
            crate::hierarchy::attributed_cte().trim_start_matches("WITH ")
        );
        let mut values: Vec<Value> = vec![Value::Integer(project_id.get())];
        if scope.agent_subtree {
            // The recursive walk stays inside the agents table; the final
            // `attributed.agent_id IN (...)` limits it to the project's change
            // sets, so an agent id from another project selects nothing.
            sql.push_str(
                ", agent_scope(id) AS (
                     SELECT ?
                     UNION
                     SELECT child.id FROM agents child
                     JOIN agent_scope parent ON child.parent_agent_id = parent.id
                 )",
            );
            values.push(Value::Integer(scope.agent.unwrap_or_default()));
        }
        sql.push_str(
            " SELECT attributed.change_set_id, attributed.project_id,
                     attributed.session_id, attributed.operation_id,
                     attributed.created_at
              FROM attributed",
        );

        let mut clauses: Vec<String> = Vec::new();
        let mut push_text = |clauses: &mut Vec<String>, column: &str, value: &Option<String>| {
            if let Some(value) = value {
                clauses.push(format!("attributed.{column} = ?"));
                values.push(Value::Text(value.clone()));
            }
        };
        if scope.router_unset {
            // An unreported router is its own scope: filtering it as "any"
            // would silently widen a recovery plan to unrelated change sets.
            clauses.push("attributed.router IS NULL".to_string());
        } else {
            push_text(&mut clauses, "router", &scope.router);
        }
        push_text(&mut clauses, "tool_key", &scope.tool);
        push_text(&mut clauses, "provider", &scope.provider);
        push_text(&mut clauses, "model", &scope.model);
        push_text(&mut clauses, "task_ref", &scope.task_ref);
        for (column, value) in [
            ("tool_instance_id", scope.instance),
            ("segment_id", scope.segment),
            ("session_id", scope.session),
            ("change_set_id", scope.change_set),
        ] {
            if let Some(value) = value {
                clauses.push(format!("attributed.{column} = ?"));
                values.push(Value::Integer(value));
            }
        }
        if let Some(agent) = scope.agent {
            if scope.agent_subtree {
                clauses.push("attributed.agent_id IN (SELECT id FROM agent_scope)".to_string());
            } else {
                clauses.push("attributed.agent_id = ?".to_string());
                values.push(Value::Integer(agent));
            }
        }
        if let Some(path) = &scope.path {
            clauses.push(
                "EXISTS (SELECT 1 FROM file_changes fx
                          WHERE fx.change_set_id = attributed.change_set_id AND fx.path = ?)"
                    .to_string(),
            );
            values.push(Value::Text(path.clone()));
        }
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(" ORDER BY attributed.created_at DESC, attributed.change_set_id DESC LIMIT ?");
        values.push(Value::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));

        self.database.with_connection(|connection| {
            let rows = {
                let mut statement = connection.prepare(&sql)?;
                let rows = statement
                    .query_map(params_from_iter(values.iter()), ChangeSetRow::read)?
                    .collect::<Result<Vec<_>, _>>()?;
                rows
            };
            rows.into_iter()
                .map(|row| change_set_from_row(connection, row))
                .collect()
        })
    }

    /// Loads the newest change sets of a session and every session below it,
    /// newest first.
    ///
    /// The tree is walked through `sessions.parent_session_id`: the root session
    /// plus every descendant, which is what an orchestrator run and all of its
    /// sub-agents produced. Two properties matter for safety:
    ///
    /// - The walk is scoped to `project_id` at every step and every returned
    ///   change set must belong to that project, so a session that points at a
    ///   parent in another project can never leak that project's history.
    /// - `UNION` (not `UNION ALL`) deduplicates the visited ids, so a corrupt
    ///   parent chain that forms a cycle terminates instead of recursing until
    ///   SQLite's limit.
    ///
    /// A root session that does not belong to `project_id` yields an empty list
    /// rather than another project's tree.
    pub fn change_sets_for_session_tree(
        &self,
        project_id: ProjectId,
        root_session_id: SessionId,
        limit: usize,
    ) -> StorageResult<Vec<ChangeSet>> {
        self.query_change_sets_with(
            "WITH RECURSIVE session_tree(id) AS (
                 SELECT id FROM sessions WHERE id = ?2 AND project_id = ?1
                 UNION
                 SELECT child.id FROM sessions child
                 JOIN session_tree parent ON child.parent_session_id = parent.id
                 WHERE child.project_id = ?1
             )
             SELECT cs.id, cs.project_id, cs.session_id, cs.operation_id, cs.created_at
             FROM change_sets cs
             JOIN session_tree tree ON tree.id = cs.session_id
             WHERE cs.project_id = ?1
             ORDER BY cs.created_at DESC, cs.id DESC
             LIMIT ?3",
            &[&project_id.get(), &root_session_id.get(), &sql_limit(limit)],
        )
    }

    /// Loads the newest change sets recorded under a task reference, newest
    /// first.
    ///
    /// Only sessions of `project_id` are considered and both the session and the
    /// change set must belong to it, so two projects that happen to use the same
    /// task reference never mix their histories. Every returned change set still
    /// carries its own `session_id`, so the caller can tell which sub-session of
    /// the task produced it.
    ///
    /// Matching is exact after trimming surrounding whitespace, the same rule the
    /// activity agent filter uses, which keeps a task reference read back from a
    /// listing usable as a filter.
    pub fn change_sets_for_task(
        &self,
        project_id: ProjectId,
        task_ref: &str,
        limit: usize,
    ) -> StorageResult<Vec<ChangeSet>> {
        validate_non_empty(task_ref, "task reference")?;
        self.query_change_sets_with(
            "SELECT cs.id, cs.project_id, cs.session_id, cs.operation_id, cs.created_at
             FROM change_sets cs
             JOIN sessions s ON s.id = cs.session_id
             WHERE cs.project_id = ?1 AND s.project_id = ?1 AND TRIM(s.task_ref) = ?2
             ORDER BY cs.created_at DESC, cs.id DESC LIMIT ?3",
            &[&project_id.get(), &task_ref.trim(), &sql_limit(limit)],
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

    /// Aggregates the activity history by agent, provider, model and task.
    ///
    /// The scope is exactly the [`ActivityQuery`] of the history view, so a
    /// screen that narrows the list narrows the statistics the same way. The
    /// query's `offset` and `limit` describe a page and do not apply here;
    /// `label_limit` bounds each dimension independently (`0` returns the totals
    /// only), which keeps the grouping bounded without inventing a second paging
    /// model.
    ///
    /// Each dimension is grouped separately: an operation contributes to one
    /// bucket per dimension, so provider and model are counted per operation while
    /// agent and task are counted through the operation's session. Records
    /// without a value are collected in an explicit unknown bucket
    /// ([`ActivityStatBucket::label`] is `None`); nothing is ever bucketed under a
    /// guessed label. Buckets are ordered largest first, with the unknown bucket
    /// last, and ties are broken by label for a stable report.
    ///
    /// The totals are computed over the same matched operations, so they agree
    /// with the buckets without being their sum when a dimension is bounded.
    pub fn activity_stats(
        &self,
        query: &ActivityQuery,
        label_limit: usize,
    ) -> StorageResult<ActivityStats> {
        let filter = StatsFilter::compile(query)?;
        let limit = sql_limit(label_limit);

        self.database.with_connection(|connection| {
            let (operation_count, change_set_count, file_count) = connection.query_row(
                &format!(
                    "{STATS_MATCHED}{}) \
                     SELECT COUNT(DISTINCT operation_id), COUNT(DISTINCT change_set_id), \
                            COALESCE(SUM(file_count), 0) \
                     FROM matched",
                    filter.where_clause
                ),
                params_from_iter(filter.params.iter()),
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )?;

            let mut dimensions: [Vec<ActivityStatBucket>; 4] =
                [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
            for dimension in ActivityDimension::ALL {
                dimensions[dimension_index(dimension)] =
                    stats_buckets(connection, &filter, dimension, limit)?;
            }

            Ok(ActivityStats::new(
                row_count(operation_count, "operation")?,
                row_count(change_set_count, "change set")?,
                row_count(file_count, "file")?,
                dimensions,
            ))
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

    /// Returns the project that owns a session, when the session is known.
    ///
    /// Used to validate a parent session before it is linked: a parent from
    /// another project would make a session tree span two histories. `None`
    /// means the session does not exist.
    pub fn session_project(&self, session_id: SessionId) -> StorageResult<Option<ProjectId>> {
        self.database.with_connection(|connection| {
            let project: Option<i64> = connection
                .query_row(
                    "SELECT project_id FROM sessions WHERE id = ?1",
                    [session_id.get()],
                    |row| row.get(0),
                )
                .optional()?;

            project
                .map(|project| {
                    ProjectId::new(project).map_err(|error| StorageError::Corrupted {
                        message: format!("stored session project id is invalid: {error}"),
                    })
                })
                .transpose()
        })
    }

    /// Reads the tracking context of a session, when the session is known.
    ///
    /// Absent values are reported as `None`, never as an empty string, so a
    /// caller cannot mistake "not recorded" for "recorded as empty".
    pub fn session_tracking(
        &self,
        session_id: SessionId,
    ) -> StorageResult<Option<SessionTrackingRecord>> {
        self.database.with_connection(|connection| {
            let row: Option<(Option<i64>, Option<String>)> = connection
                .query_row(
                    "SELECT parent_session_id, task_ref FROM sessions WHERE id = ?1",
                    [session_id.get()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;

            row.map(|(parent, task_ref)| {
                let parent_session_id = parent
                    .map(|parent| {
                        SessionId::new(parent).map_err(|error| StorageError::Corrupted {
                            message: format!("stored parent session id is invalid: {error}"),
                        })
                    })
                    .transpose()?;
                Ok(SessionTrackingRecord {
                    parent_session_id,
                    task_ref,
                })
            })
            .transpose()
        })
    }

    /// Reads the provider and model recorded on an operation, when it is known.
    pub fn operation_model(
        &self,
        operation_id: OperationId,
    ) -> StorageResult<Option<OperationModelRecord>> {
        self.database.with_connection(|connection| {
            let row: Option<(Option<String>, Option<String>)> = connection
                .query_row(
                    "SELECT provider, model FROM operations WHERE id = ?1",
                    [operation_id.get()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;

            Ok(row.map(|(provider, model)| OperationModelRecord { provider, model }))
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

/// Tracking context recorded on one session.
///
/// Both fields are `None` when the value was never recorded. They are reported
/// exactly as stored, without trimming, so a caller that compares them decides
/// the normalization instead of receiving a silently rewritten value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionTrackingRecord {
    /// Session that spawned this one, if the caller stated it.
    pub parent_session_id: Option<SessionId>,
    /// Free-form task reference this session works on, if the caller stated it.
    pub task_ref: Option<String>,
}

/// Provider and model recorded on one operation.
///
/// Both are `None` when the caller did not state them. Because they live on the
/// operation, every operation reports the model that was in use when it was
/// recorded, even when the session switched models afterwards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationModelRecord {
    /// Provider in use when the operation was recorded.
    pub provider: Option<String>,
    /// Model in use when the operation was recorded.
    pub model: Option<String>,
}

/// Full attribution stored on one operation.
///
/// Every field except `kind` and `source` is optional. The router, provider and
/// model are independent: a request that goes through an API router keeps that
/// router in `router` and its real provider in `provider`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperationAttribution<'a> {
    /// How the operation came to be (`agent`, `user`, `cli` or `watcher`).
    pub kind: &'a str,
    /// Who reported it; shares the operation vocabulary.
    pub source: &'a str,
    /// User instruction that triggered the operation.
    pub instruction: Option<&'a str>,
    /// Real provider behind the model.
    pub provider: Option<&'a str>,
    /// Model identifier.
    pub model: Option<&'a str>,
    /// API router the request passed through, when any.
    pub router: Option<&'a str>,
    /// Tool that produced the operation.
    pub tool_id: Option<ToolId>,
    /// Concrete tool instance, when reported.
    pub tool_instance_id: Option<ToolInstanceId>,
    /// Agent that performed the operation.
    pub agent_id: Option<AgentId>,
    /// Execution segment the operation belongs to.
    pub execution_segment_id: Option<ExecutionSegmentId>,
    /// The adapter's own operation identifier.
    pub external_ref: Option<&'a str>,
    /// Identifier of the reporting path, for example `opencode.plugin`.
    pub attribution_source: Option<&'a str>,
    /// Reliability of the attribution.
    pub attribution_confidence: Option<&'a str>,
}

/// Inserts one operation inside an existing transaction.
///
/// The caller validates the attribution and owns the transaction. Keeping the
/// insert separate lets the integration ingest path record the operation, its
/// change set and its deduplication claim atomically.
pub(crate) fn insert_operation(
    transaction: &Transaction<'_>,
    session_id: SessionId,
    attribution: &OperationAttribution<'_>,
    created_at: Timestamp,
) -> StorageResult<OperationId> {
    validate_operation_attribution(attribution)?;
    transaction
        .execute(
            "INSERT INTO operations
                (session_id, kind, source, instruction, provider, model, router,
                 tool_id, tool_instance_id, agent_id, execution_segment_id,
                 external_ref, attribution_source, attribution_confidence, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                session_id.get(),
                attribution.kind,
                attribution.source,
                attribution.instruction,
                attribution.provider,
                attribution.model,
                attribution.router,
                attribution.tool_id.map(ToolId::get),
                attribution.tool_instance_id.map(ToolInstanceId::get),
                attribution.agent_id.map(AgentId::get),
                attribution
                    .execution_segment_id
                    .map(ExecutionSegmentId::get),
                attribution.external_ref,
                attribution.attribution_source,
                attribution.attribution_confidence,
                created_at.as_millis()
            ],
        )
        .map_err(|error| {
            map_constraint(error, "cannot record operation; record the session first")
        })?;

    OperationId::new(transaction.last_insert_rowid()).map_err(|error| StorageError::Corrupted {
        message: format!("inserted operation id is invalid: {error}"),
    })
}

/// Validates an operation attribution before it reaches SQL.
///
/// Validation lives here, next to the insert that consumes the values, so every
/// caller - including the atomic ingest transaction - applies the same rules.
pub(crate) fn validate_operation_attribution(
    attribution: &OperationAttribution<'_>,
) -> StorageResult<()> {
    validate_choice(attribution.kind, OPERATION_VOCABULARY, "operation kind")?;
    validate_choice(attribution.source, OPERATION_VOCABULARY, "operation source")?;
    if let Some(instruction) = attribution.instruction {
        validate_non_empty(instruction, "operation instruction")?;
    }
    for (value, what) in [
        (attribution.provider, "provider"),
        (attribution.model, "model"),
        (attribution.router, "router"),
        (attribution.external_ref, "external reference"),
        (attribution.attribution_source, "attribution source"),
    ] {
        if let Some(value) = value {
            validate_non_empty(value, what)?;
        }
    }
    if let Some(confidence) = attribution.attribution_confidence {
        validate_choice(
            confidence,
            &["reported", "declared", "observed", "unknown"],
            "attribution confidence",
        )?;
    }
    Ok(())
}

/// Inserts one change set, its consistency checks and its file changes inside an
/// existing transaction.
pub(crate) fn insert_change_set_in_tx(
    transaction: &Transaction<'_>,
    change_set: &ChangeSet,
) -> StorageResult<ChangeSetId> {
    validate_change_set_for_insert(change_set)?;
    let values = change_set
        .changes()
        .iter()
        .map(file_change_values)
        .collect::<StorageResult<Vec<_>>>()?;
    insert_change_set_with_values(transaction, change_set, &values)
}

fn validate_change_set_for_insert(change_set: &ChangeSet) -> StorageResult<()> {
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
    Ok(())
}

fn insert_change_set_with_values(
    transaction: &Transaction<'_>,
    change_set: &ChangeSet,
    values: &[NewFileChange],
) -> StorageResult<ChangeSetId> {
    ensure_owner_consistency(
        transaction,
        change_set.project(),
        change_set.session(),
        change_set.operation(),
    )?;
    ensure_change_set_not_recorded(transaction, change_set.operation())?;
    ensure_snapshots_stored(transaction, values)?;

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
    for values in values {
        insert_file_change(transaction, change_set_row_id, values)?;
    }

    ChangeSetId::new(change_set_row_id).map_err(|error| StorageError::Corrupted {
        message: format!("inserted change set id is invalid: {error}"),
    })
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
    insertions: Option<i64>,
    deletions: Option<i64>,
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
            insertions: row.get(10)?,
            deletions: row.get(11)?,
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

        // Provider, model and task follow the same trimmed, exact comparison as
        // the agent name; `TRIM(NULL)` stays NULL, so a record without a value is
        // never selected by a filter and never lumped into a label.
        if let Some(provider) = &query.provider {
            validate_non_empty(provider, "provider filter")?;
            conditions.push("TRIM(o.provider) = ?".to_string());
            params.push(Value::Text(provider.trim().to_string()));
        }

        if let Some(model) = &query.model {
            validate_non_empty(model, "model filter")?;
            conditions.push("TRIM(o.model) = ?".to_string());
            params.push(Value::Text(model.trim().to_string()));
        }

        if let Some(task_ref) = &query.task_ref {
            validate_non_empty(task_ref, "task filter")?;
            conditions.push("TRIM(s.task_ref) = ?".to_string());
            params.push(Value::Text(task_ref.trim().to_string()));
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

/// Compiled `WHERE` clause and bound values of one statistics query.
///
/// The statistics base is `operations` joined to their session, so the
/// conditions reference `o` and `s` instead of the change set. The same clause
/// serves the totals and every dimension, which is what keeps the report
/// internally consistent.
struct StatsFilter {
    /// Empty, or `" WHERE ..."` ready to append to [`STATS_MATCHED`].
    where_clause: String,
    /// Values for the `?` placeholders of the clause, in order.
    params: Vec<Value>,
}

impl StatsFilter {
    fn compile(query: &ActivityQuery) -> StorageResult<Self> {
        let mut conditions = Vec::new();
        let mut params = Vec::new();

        if let Some(project_id) = query.project_id {
            // The session's project scopes the report: operations have no project
            // of their own, and the record flow keeps the change set of an
            // operation in the same project as its session.
            conditions.push("s.project_id = ?".to_string());
            params.push(Value::Integer(project_id.get()));
        }

        if let Some(agent) = &query.agent {
            validate_non_empty(agent, "agent filter")?;
            conditions.push("TRIM(s.agent_name) = ?".to_string());
            params.push(Value::Text(agent.trim().to_string()));
        }

        if let Some(provider) = &query.provider {
            validate_non_empty(provider, "provider filter")?;
            conditions.push("TRIM(o.provider) = ?".to_string());
            params.push(Value::Text(provider.trim().to_string()));
        }

        if let Some(model) = &query.model {
            validate_non_empty(model, "model filter")?;
            conditions.push("TRIM(o.model) = ?".to_string());
            params.push(Value::Text(model.trim().to_string()));
        }

        if let Some(task_ref) = &query.task_ref {
            validate_non_empty(task_ref, "task filter")?;
            conditions.push("TRIM(s.task_ref) = ?".to_string());
            params.push(Value::Text(task_ref.trim().to_string()));
        }

        if let Some(path) = &query.file_path {
            // A file filter restricts the report to operations that recorded a
            // change set touching the path, which mirrors the history view.
            conditions.push(
                "EXISTS (SELECT 1 FROM file_changes fc \
                  JOIN change_sets fcs ON fcs.id = fc.change_set_id \
                  WHERE fcs.operation_id = o.id AND instr(fc.path, ?) > 0)"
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

/// Stable storage index of one statistics dimension.
fn dimension_index(dimension: ActivityDimension) -> usize {
    match dimension {
        ActivityDimension::Agent => 0,
        ActivityDimension::Provider => 1,
        ActivityDimension::Model => 2,
        ActivityDimension::Task => 3,
    }
}

/// SQL label expression of one statistics dimension.
fn dimension_label(dimension: ActivityDimension) -> &'static str {
    match dimension {
        ActivityDimension::Agent => "agent_label",
        ActivityDimension::Provider => "provider_label",
        ActivityDimension::Model => "model_label",
        ActivityDimension::Task => "task_label",
    }
}

/// Runs the grouping query of one dimension over the matched operations.
///
/// `COUNT(DISTINCT ...)` is deliberate: an operation without a change set
/// contributes one row with a `NULL` change set, and a database that still holds
/// duplicate change sets (the migration guard's fallback) must not count the same
/// operation twice. `COALESCE(SUM(file_count), 0)` keeps a dimension without
/// files at `0` instead of `NULL`.
fn stats_buckets(
    connection: &Connection,
    filter: &StatsFilter,
    dimension: ActivityDimension,
    limit: i64,
) -> StorageResult<Vec<ActivityStatBucket>> {
    let label = dimension_label(dimension);
    let sql = format!(
        "{STATS_MATCHED}{}) \
         SELECT {label} AS label, \
                COUNT(DISTINCT operation_id) AS operation_count, \
                COUNT(DISTINCT change_set_id) AS change_set_count, \
                COALESCE(SUM(file_count), 0) AS file_count \
         FROM matched \
         GROUP BY label \
         ORDER BY operation_count DESC, label IS NULL, \
                  label COLLATE NOCASE ASC, label ASC \
         LIMIT ?",
        filter.where_clause
    );

    let mut params = filter.params.clone();
    params.push(Value::Integer(limit));

    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.iter()), |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;

    let mut buckets = Vec::new();
    for row in rows {
        let (label, operation_count, change_set_count, file_count) = row?;
        buckets.push(ActivityStatBucket::new(
            label,
            row_count(operation_count, "operation")?,
            row_count(change_set_count, "change set")?,
            row_count(file_count, "file")?,
        )?);
    }
    Ok(buckets)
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
    insertions: Option<i64>,
    deletions: Option<i64>,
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
        insertions: change.line_stats().map(|stats| i64::from(stats.insertions)),
        deletions: change.line_stats().map(|stats| i64::from(stats.deletions)),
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
                 before_mode, after_mode, insertions, deletions)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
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
                values.insertions,
                values.deletions,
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

/// Verifies that a parent session exists and belongs to the same project.
///
/// The schema stores `sessions.parent_session_id` as a plain integer, so a wrong
/// link would be accepted by SQLite. A parent from another project would make the
/// session tree of one project include another project's history, which the
/// preview and undo scopes later rely on, so the link is validated on write.
fn ensure_parent_session(
    connection: &Connection,
    project_id: ProjectId,
    parent_session_id: SessionId,
) -> StorageResult<()> {
    let parent_project: Option<i64> = connection
        .query_row(
            "SELECT project_id FROM sessions WHERE id = ?1",
            [parent_session_id.get()],
            |row| row.get(0),
        )
        .optional()?;

    match parent_project {
        None => Err(StorageError::NotFound {
            entity: "parent session",
            id: parent_session_id.to_string(),
        }),
        Some(parent_project) if parent_project != project_id.get() => Err(StorageError::Conflict {
            message: format!(
                "parent session {parent_session_id} belongs to project {parent_project}, \
                 not to project {project_id}"
            ),
        }),
        Some(_) => Ok(()),
    }
}

/// Verifies that the operation does not already have a change set.
///
/// The check runs inside the write transaction, so it cannot race with another
/// writer of this connection. The unique index from migration 007 enforces the
/// same rule for any other writer; this check exists to report the conflict with
/// the operation and the existing change set named, instead of a raw constraint
/// message.
fn ensure_change_set_not_recorded(
    transaction: &Transaction<'_>,
    operation_id: OperationId,
) -> StorageResult<()> {
    let existing: Option<i64> = transaction
        .query_row(
            "SELECT id FROM change_sets WHERE operation_id = ?1 ORDER BY id ASC LIMIT 1",
            [operation_id.get()],
            |row| row.get(0),
        )
        .optional()?;

    if let Some(existing) = existing {
        return Err(StorageError::Conflict {
            message: format!(
                "operation {operation_id} already has a change set (recorded as change set \
                 {existing}); an operation is recorded once"
            ),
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

    let line_stats = match (row.insertions, row.deletions) {
        (Some(insertions), Some(deletions)) => {
            let insertions = u32::try_from(insertions).map_err(|_| StorageError::Corrupted {
                message: format!("stored insertions of {} are out of range", row.path),
            })?;
            let deletions = u32::try_from(deletions).map_err(|_| StorageError::Corrupted {
                message: format!("stored deletions of {} are out of range", row.path),
            })?;
            Some(agentundo_core::LineStats::new(insertions, deletions))
        }
        // A record written without content analysis has no counts. A half
        // written pair is a damaged row and is reported instead of guessed.
        (None, None) => None,
        _ => {
            return Err(StorageError::Corrupted {
                message: format!("stored line statistics of {} are incomplete", row.path),
            });
        }
    };

    Ok(match line_stats {
        Some(stats) => change.with_line_stats(stats),
        None => change,
    })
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

    /// Records a fresh operation in `session`.
    ///
    /// An operation records at most one change set, so a test that records
    /// several change sets inside one session needs a new operation for each of
    /// them; passing the same operation twice would (correctly) be rejected.
    fn new_operation(repository: &SqliteChangeRepository, session: SessionId) -> OperationId {
        repository
            .record_operation(session, "agent", "agent", None, timestamp(11))
            .expect("records operation")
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
        // An operation records at most one change set, so every additional set
        // gets an operation of its own.
        let second = record_created_file(
            &database,
            &repository,
            session,
            new_operation(&repository, session),
            "src/second.rs",
            b"second",
            200,
        );
        let third = record_created_file(
            &database,
            &repository,
            session,
            new_operation(&repository, session),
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
            new_operation(&repository, session),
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
            new_operation(&repository, session),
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
        let (session, _) = record_session(&repository, Some("codex"));

        // Every change set needs its own operation: an operation records at most
        // one change set.
        for index in 0..3 {
            record_created_file(
                &database,
                &repository,
                session,
                new_operation(&repository, session),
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
            new_operation(&repository, session),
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

    /// A statistics query scoped to one project with the usual page window.
    fn stats_query(project: ProjectId) -> ActivityQuery {
        ActivityQuery {
            project_id: Some(project),
            limit: 10,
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
            new_operation(&repository, session),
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
            new_operation(&repository, session),
            300,
            &["src/tie_first.rs"],
        );
        let tie_second = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            new_operation(&repository, session),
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
        // The entry reports the operation that recorded that change set, which
        // is now its own operation rather than the session's first one.
        let tie_second_operation = repository
            .change_set(tie_second)
            .expect("reads")
            .expect("present")
            .operation();
        assert_eq!(newest.operation_id(), tie_second_operation);
        assert_ne!(newest.operation_id(), operation);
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
            new_operation(&repository, session),
            200,
            &["src/api/client.rs"],
        );
        let percent = record_creates(
            &database,
            &repository,
            project_id(),
            session,
            new_operation(&repository, session),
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
        let (session, _) = session_in(&repository, project_id(), Some("codex"));

        let mut newest_first = Vec::new();
        for index in 0..5 {
            let path = format!("src/file{index}.rs");
            newest_first.push(record_creates(
                &database,
                &repository,
                project_id(),
                session,
                new_operation(&repository, session),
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

    /// Records a session with an explicit tracking context.
    fn tracked_session(
        repository: &SqliteChangeRepository,
        project: ProjectId,
        agent: Option<&str>,
        parent: Option<SessionId>,
        task: Option<&str>,
        started_at: i64,
    ) -> SessionId {
        repository
            .record_session_with_tracking(project, agent, None, parent, task, timestamp(started_at))
            .expect("records tracked session")
    }

    /// Records one operation together with a provider and model.
    fn operation_with_model(
        repository: &SqliteChangeRepository,
        session: SessionId,
        provider: Option<&str>,
        model: Option<&str>,
        created_at: i64,
    ) -> OperationId {
        repository
            .record_operation_with_model(
                session,
                "agent",
                "agent",
                None,
                provider,
                model,
                timestamp(created_at),
            )
            .expect("records operation with model")
    }

    #[test]
    fn tracking_context_round_trips_and_absent_values_stay_null() {
        let (_database, repository) = repository();

        // A root session states a task but no parent; a child states both.
        let root = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            None,
            Some("AG-1"),
            10,
        );
        let child = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            Some(root),
            Some("AG-1"),
            20,
        );

        assert_eq!(
            repository.session_tracking(root).expect("reads root"),
            Some(SessionTrackingRecord {
                parent_session_id: None,
                task_ref: Some("AG-1".to_string()),
            })
        );
        assert_eq!(
            repository.session_tracking(child).expect("reads child"),
            Some(SessionTrackingRecord {
                parent_session_id: Some(root),
                task_ref: Some("AG-1".to_string()),
            })
        );
        assert_eq!(
            repository
                .session_tracking(child)
                .expect("reads")
                .map(|tracking| tracking.parent_session_id),
            Some(Some(root))
        );

        // A session recorded through the untracked entry point has no tracking
        // context at all, and an unknown session is reported as absent.
        let plain = repository
            .record_session(project_id(), None, None, timestamp(30))
            .expect("records plain session");
        assert_eq!(
            repository.session_tracking(plain).expect("reads plain"),
            Some(SessionTrackingRecord {
                parent_session_id: None,
                task_ref: None,
            })
        );
        let unknown = SessionId::new(9_999).expect("valid id");
        assert_eq!(repository.session_tracking(unknown).expect("reads"), None);
        assert_eq!(repository.session_project(unknown).expect("reads"), None);
        assert_eq!(
            repository.session_project(child).expect("reads"),
            Some(project_id())
        );

        // The provider and model live on the operation, so a later operation in
        // the same session can report a different model.
        let first =
            operation_with_model(&repository, child, Some("anthropic"), Some("claude-x"), 40);
        let second = operation_with_model(&repository, child, Some("openai"), Some("gpt-5"), 41);
        assert_eq!(
            repository.operation_model(first).expect("reads first"),
            Some(OperationModelRecord {
                provider: Some("anthropic".to_string()),
                model: Some("claude-x".to_string()),
            })
        );
        assert_eq!(
            repository.operation_model(second).expect("reads second"),
            Some(OperationModelRecord {
                provider: Some("openai".to_string()),
                model: Some("gpt-5".to_string()),
            })
        );

        // An operation recorded without a model reports absence, never a guess.
        let untracked = repository
            .record_operation(child, "agent", "agent", None, timestamp(42))
            .expect("records untracked operation");
        assert_eq!(
            repository.operation_model(untracked).expect("reads"),
            Some(OperationModelRecord {
                provider: None,
                model: None,
            })
        );
        assert_eq!(
            repository
                .operation_model(OperationId::new(9_999).expect("valid id"))
                .expect("reads"),
            None
        );
    }

    #[test]
    fn tracking_context_is_validated_before_writing() {
        let (database, repository) = repository();
        add_project(&database, 2, "/work/other");
        let project_two = ProjectId::new(2).expect("valid project id");
        let foreign_parent =
            tracked_session(&repository, project_two, Some("codex"), None, None, 10);

        // Blank values are rejected: they would render as empty options and
        // cannot be told apart from a missing value.
        for task in ["", "   "] {
            let error = repository
                .record_session_with_tracking(
                    project_id(),
                    None,
                    None,
                    None,
                    Some(task),
                    timestamp(20),
                )
                .expect_err("blank task must be rejected");
            assert!(
                matches!(error, StorageError::InvalidInput { .. }),
                "{error:?}"
            );
        }

        let operation_session = tracked_session(&repository, project_id(), None, None, None, 21);
        let blank_cases: [(Option<&str>, Option<&str>); 4] = [
            (Some(""), None),
            (Some("   "), None),
            (None, Some("")),
            (None, Some("   ")),
        ];
        for (provider, model) in blank_cases {
            let error = repository
                .record_operation_with_model(
                    operation_session,
                    "agent",
                    "agent",
                    None,
                    provider,
                    model,
                    timestamp(22),
                )
                .expect_err("blank provider or model must be rejected");
            assert!(
                matches!(error, StorageError::InvalidInput { .. }),
                "{error:?}"
            );
        }

        // A parent must exist and belong to the same project, otherwise the
        // session tree would reach into another project's history.
        let error = repository
            .record_session_with_tracking(
                project_id(),
                None,
                None,
                Some(SessionId::new(9_999).expect("valid id")),
                None,
                timestamp(30),
            )
            .expect_err("unknown parent must be rejected");
        assert!(matches!(error, StorageError::NotFound { .. }), "{error:?}");

        let error = repository
            .record_session_with_tracking(
                project_id(),
                None,
                None,
                Some(foreign_parent),
                None,
                timestamp(31),
            )
            .expect_err("cross-project parent must be rejected");
        assert!(matches!(error, StorageError::Conflict { .. }), "{error:?}");
        assert!(error.to_string().contains("belongs to project"), "{error}");

        // Nothing was written by the rejected calls: only the valid session and
        // the parent recorded before the assertions exist.
        let sessions: i64 = database
            .with_connection(|connection| {
                Ok(connection.query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))?)
            })
            .expect("counts sessions");
        assert_eq!(sessions, 2, "rejected calls must not insert a session");
    }

    #[test]
    fn session_tree_lists_the_root_and_its_descendants_within_the_project() {
        let (database, repository) = repository();
        add_project(&database, 2, "/work/other");
        let project_two = ProjectId::new(2).expect("valid project id");

        // root -> child -> grandchild, plus an unrelated sibling root.
        let root = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            None,
            Some("AG-1"),
            10,
        );
        let child = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            Some(root),
            Some("AG-1"),
            20,
        );
        let grandchild = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            Some(child),
            Some("AG-1"),
            30,
        );
        let sibling = tracked_session(&repository, project_id(), Some("codex"), None, None, 40);

        let root_set = record_creates(
            &database,
            &repository,
            project_id(),
            root,
            new_operation(&repository, root),
            100,
            &["src/root.rs"],
        );
        let child_set = record_creates(
            &database,
            &repository,
            project_id(),
            child,
            new_operation(&repository, child),
            200,
            &["src/child.rs"],
        );
        let grandchild_set = record_creates(
            &database,
            &repository,
            project_id(),
            grandchild,
            new_operation(&repository, grandchild),
            300,
            &["src/grandchild.rs"],
        );
        let sibling_set = record_creates(
            &database,
            &repository,
            project_id(),
            sibling,
            new_operation(&repository, sibling),
            400,
            &["src/sibling.rs"],
        );

        let tree_ids = |project: ProjectId, session: SessionId, limit: usize| -> Vec<ChangeSetId> {
            repository
                .change_sets_for_session_tree(project, session, limit)
                .expect("lists the session tree")
                .iter()
                .filter_map(ChangeSet::id)
                .collect()
        };

        // Newest first, and the sibling root is not part of this tree.
        assert_eq!(
            tree_ids(project_id(), root, 10),
            vec![grandchild_set, child_set, root_set]
        );
        assert!(!tree_ids(project_id(), root, 10).contains(&sibling_set));
        assert_eq!(tree_ids(project_id(), root, 2).len(), 2);

        // A root from another project yields nothing rather than this project's
        // tree, even when its id exists.
        assert!(tree_ids(project_two, root, 10).is_empty());

        // A corrupt cross-project parent link cannot pull a session into the
        // tree: the recursive step filters on the child's own project.
        let foreign_session = tracked_session(&repository, project_two, None, None, None, 50);
        let leech_set = record_creates(
            &database,
            &repository,
            project_two,
            foreign_session,
            new_operation(&repository, foreign_session),
            500,
            &["src/leech.rs"],
        );
        database
            .with_connection(|connection| {
                connection.execute(
                    "UPDATE sessions SET parent_session_id = ?1 WHERE id = ?2",
                    params![root.get(), foreign_session.get()],
                )?;
                Ok(())
            })
            .expect("forges a cross-project parent link");
        assert!(!tree_ids(project_id(), root, 10).contains(&leech_set));

        // A parent cycle is terminated by `UNION`, which deduplicates visited
        // ids instead of recursing forever.
        let first = tracked_session(&repository, project_id(), None, None, None, 60);
        let second = tracked_session(&repository, project_id(), None, Some(first), None, 61);
        let first_set = record_creates(
            &database,
            &repository,
            project_id(),
            first,
            new_operation(&repository, first),
            600,
            &["src/cycle_first.rs"],
        );
        let second_set = record_creates(
            &database,
            &repository,
            project_id(),
            second,
            new_operation(&repository, second),
            601,
            &["src/cycle_second.rs"],
        );
        database
            .with_connection(|connection| {
                connection.execute(
                    "UPDATE sessions SET parent_session_id = ?1 WHERE id = ?2",
                    params![second.get(), first.get()],
                )?;
                Ok(())
            })
            .expect("forges a cycle");
        let cycle_ids = tree_ids(project_id(), first, 10);
        assert_eq!(cycle_ids, vec![second_set, first_set]);
    }

    #[test]
    fn task_listing_is_isolated_per_project() {
        let (database, repository) = repository();
        add_project(&database, 2, "/work/other");
        let project_two = ProjectId::new(2).expect("valid project id");

        // Both projects reuse the same task reference, which must not merge.
        let one = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            None,
            Some("T-1"),
            10,
        );
        let two = tracked_session(
            &repository,
            project_two,
            Some("codex"),
            None,
            Some("T-1"),
            20,
        );
        let one_set = record_creates(
            &database,
            &repository,
            project_id(),
            one,
            new_operation(&repository, one),
            100,
            &["src/one.rs"],
        );
        let two_set = record_creates(
            &database,
            &repository,
            project_two,
            two,
            new_operation(&repository, two),
            200,
            &["src/two.rs"],
        );

        let project_one_sets = repository
            .change_sets_for_task(project_id(), "T-1", 10)
            .expect("lists the task");
        assert_eq!(
            project_one_sets
                .iter()
                .filter_map(ChangeSet::id)
                .collect::<Vec<_>>(),
            vec![one_set]
        );
        // The row still names the session that produced it.
        assert_eq!(project_one_sets[0].session(), one);

        let project_two_sets = repository
            .change_sets_for_task(project_two, " T-1 ", 10)
            .expect("lists the task of the other project");
        assert_eq!(
            project_two_sets
                .iter()
                .filter_map(ChangeSet::id)
                .collect::<Vec<_>>(),
            vec![two_set]
        );
        assert_eq!(project_two_sets[0].session(), two);

        // Unknown and blank task references select nothing or are rejected.
        assert!(repository
            .change_sets_for_task(project_id(), "T-2", 10)
            .expect("lists nothing")
            .is_empty());
        let error = repository
            .change_sets_for_task(project_id(), "  ", 10)
            .expect_err("blank task must be rejected");
        assert!(
            matches!(error, StorageError::InvalidInput { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn statistics_group_by_agent_provider_model_and_task() {
        let (database, repository) = repository();
        add_project(&database, 2, "/work/other");
        let project_two = ProjectId::new(2).expect("valid project id");

        // codex / openai / gpt-5 / T-1, two files.
        let first = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            None,
            Some("T-1"),
            10,
        );
        let first_set = record_creates(
            &database,
            &repository,
            project_id(),
            first,
            operation_with_model(&repository, first, Some("openai"), Some("gpt-5"), 11),
            100,
            &["src/alpha.rs", "src/beta.rs"],
        );

        // An unknown agent, provider, model and task, one file.
        let second = tracked_session(&repository, project_id(), None, None, None, 20);
        let second_set = record_creates(
            &database,
            &repository,
            project_id(),
            second,
            operation_with_model(&repository, second, None, None, 21),
            200,
            &["src/plain.rs"],
        );

        // codex / openai / gpt-6 / T-2, one file.
        let third = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            None,
            Some("T-2"),
            30,
        );
        let third_set = record_creates(
            &database,
            &repository,
            project_id(),
            third,
            operation_with_model(&repository, third, Some("openai"), Some("gpt-6"), 31),
            300,
            &["src/gamma.rs"],
        );

        // Noise in another project that reuses every label.
        let foreign = tracked_session(
            &repository,
            project_two,
            Some("codex"),
            None,
            Some("T-1"),
            40,
        );
        let foreign_set = record_creates(
            &database,
            &repository,
            project_two,
            foreign,
            operation_with_model(&repository, foreign, Some("openai"), Some("gpt-5"), 41),
            400,
            &["src/foreign.rs"],
        );
        assert!(![first_set, second_set, third_set].contains(&foreign_set));

        let stats = repository
            .activity_stats(&stats_query(project_id()), 10)
            .expect("computes statistics");

        // Totals describe the three operations of this project only.
        assert_eq!(stats.operation_count(), 3);
        assert_eq!(stats.change_set_count(), 3);
        assert_eq!(stats.file_count(), 4);

        let bucket = |label: Option<&str>, operations: usize, change_sets: usize, files: usize| {
            ActivityStatBucket::new(label.map(str::to_string), operations, change_sets, files)
                .expect("valid bucket")
        };

        // Largest first; the unknown bucket is reported as unknown and last.
        assert_eq!(
            stats.agents(),
            [bucket(Some("codex"), 2, 2, 3), bucket(None, 1, 1, 1)]
        );
        assert_eq!(
            stats.providers(),
            [bucket(Some("openai"), 2, 2, 3), bucket(None, 1, 1, 1)]
        );
        assert_eq!(
            stats.models(),
            [
                bucket(Some("gpt-5"), 1, 1, 2),
                bucket(Some("gpt-6"), 1, 1, 1),
                bucket(None, 1, 1, 1),
            ]
        );
        assert_eq!(
            stats.tasks(),
            [
                bucket(Some("T-1"), 1, 1, 2),
                bucket(Some("T-2"), 1, 1, 1),
                bucket(None, 1, 1, 1),
            ]
        );
        assert!(stats.agents()[1].is_unknown());

        // Across every project the reused task reference collects both
        // projects' operations, which shows the isolation above is the project
        // scope rather than a property of the label.
        let global = repository
            .activity_stats(&ActivityQuery::default(), 10)
            .expect("computes global statistics");
        assert_eq!(global.operation_count(), 4);
        assert_eq!(global.file_count(), 5);
        let task = global
            .tasks()
            .iter()
            .find(|bucket| bucket.label() == Some("T-1"))
            .expect("T-1 bucket");
        assert_eq!(task.operation_count(), 2);
    }

    #[test]
    fn two_agents_sharing_one_model_are_tracked_independently() {
        let (database, repository) = repository();

        // Two distinct agents run the same provider and model, each in its own
        // session. Sharing a model must never merge their history: the agent
        // lives on the session and the model on the operation, so a per-agent
        // query and a per-model query answer different questions.
        let codex = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            None,
            Some("T-shared"),
            10,
        );
        record_creates(
            &database,
            &repository,
            project_id(),
            codex,
            operation_with_model(&repository, codex, Some("openai"), Some("gpt-5"), 11),
            100,
            &["src/codex.rs"],
        );

        let claude = tracked_session(
            &repository,
            project_id(),
            Some("claude"),
            None,
            Some("T-shared"),
            20,
        );
        record_creates(
            &database,
            &repository,
            project_id(),
            claude,
            operation_with_model(&repository, claude, Some("openai"), Some("gpt-5"), 21),
            200,
            &["src/claude.rs"],
        );

        // Each agent's own listing contains only its own change set.
        let codex_sets = repository
            .change_sets_for_agent(project_id(), "codex", 10)
            .expect("lists codex");
        assert_eq!(codex_sets.len(), 1);
        assert_eq!(codex_sets[0].session(), codex);

        let claude_sets = repository
            .change_sets_for_agent(project_id(), "claude", 10)
            .expect("lists claude");
        assert_eq!(claude_sets.len(), 1);
        assert_eq!(claude_sets[0].session(), claude);

        // The shared model still groups both agents' work under one model label,
        // which is what the statistics screen reports as the model dimension.
        let query = ActivityQuery {
            project_id: Some(project_id()),
            ..ActivityQuery::default()
        };
        let stats = repository.activity_stats(&query, 10).expect("stats");
        assert_eq!(stats.operation_count(), 2);
        let model = stats
            .models()
            .iter()
            .find(|bucket| bucket.label() == Some("gpt-5"))
            .expect("gpt-5 bucket");
        assert_eq!(model.change_set_count(), 2);

        // The agent dimension keeps the two apart despite the shared model.
        let agents: Vec<_> = stats
            .agents()
            .iter()
            .filter_map(|bucket| bucket.label())
            .collect();
        assert!(agents.contains(&"codex"));
        assert!(agents.contains(&"claude"));
        assert_eq!(stats.agents().len(), 2);
    }

    #[test]
    fn statistics_respect_filters_and_label_limits() {
        let (database, repository) = repository();

        let tracked = tracked_session(
            &repository,
            project_id(),
            Some("codex"),
            None,
            Some("T-1"),
            10,
        );
        record_creates(
            &database,
            &repository,
            project_id(),
            tracked,
            operation_with_model(&repository, tracked, Some("openai"), Some("gpt-5"), 11),
            100,
            &["src/alpha.rs"],
        );
        let other = tracked_session(
            &repository,
            project_id(),
            Some("claude"),
            None,
            Some("T-2"),
            20,
        );
        record_creates(
            &database,
            &repository,
            project_id(),
            other,
            operation_with_model(&repository, other, Some("anthropic"), Some("claude-x"), 21),
            200,
            &["src/other.rs"],
        );

        // A model filter narrows both the totals and every dimension.
        let filtered = repository
            .activity_stats(
                &ActivityQuery {
                    project_id: Some(project_id()),
                    model: Some("gpt-5".to_string()),
                    limit: 10,
                    ..ActivityQuery::default()
                },
                10,
            )
            .expect("computes filtered statistics");
        assert_eq!(filtered.operation_count(), 1);
        assert_eq!(filtered.change_set_count(), 1);
        assert_eq!(filtered.file_count(), 1);
        assert_eq!(filtered.agents().len(), 1);
        assert_eq!(filtered.agents()[0].label(), Some("codex"));
        assert_eq!(filtered.providers()[0].label(), Some("openai"));
        assert_eq!(filtered.tasks()[0].label(), Some("T-1"));

        // A file filter follows the same change sets the history lists.
        let by_file = repository
            .activity_stats(
                &ActivityQuery {
                    project_id: Some(project_id()),
                    file_path: Some(PathBuf::from("src/other.rs")),
                    limit: 10,
                    ..ActivityQuery::default()
                },
                10,
            )
            .expect("computes file statistics");
        assert_eq!(by_file.operation_count(), 1);
        assert_eq!(by_file.agents()[0].label(), Some("claude"));

        // The label limit bounds each dimension, not the totals. Both agents
        // have one operation, so the case-insensitive label order decides.
        let bounded = repository
            .activity_stats(&stats_query(project_id()), 1)
            .expect("computes bounded statistics");
        assert_eq!(bounded.operation_count(), 2);
        for dimension in ActivityDimension::ALL {
            assert_eq!(bounded.buckets(dimension).len(), 1, "{dimension:?}");
        }
        assert_eq!(bounded.agents()[0].label(), Some("claude"));

        // `0` keeps the totals only, and the query page window is ignored.
        let totals_only = repository
            .activity_stats(
                &ActivityQuery {
                    project_id: Some(project_id()),
                    offset: 10,
                    limit: 0,
                    ..ActivityQuery::default()
                },
                0,
            )
            .expect("computes totals only");
        assert_eq!(totals_only.operation_count(), 2);
        assert_eq!(totals_only.file_count(), 2);
        for dimension in ActivityDimension::ALL {
            assert!(totals_only.buckets(dimension).is_empty(), "{dimension:?}");
        }

        // Blank filters are rejected, like the history listing.
        let error = repository
            .activity_stats(
                &ActivityQuery {
                    provider: Some("  ".to_string()),
                    limit: 10,
                    ..ActivityQuery::default()
                },
                10,
            )
            .expect_err("blank provider filter must be rejected");
        assert!(
            matches!(error, StorageError::InvalidInput { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn an_operation_records_at_most_one_change_set() {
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

        store_snapshot(&database, b"second");
        let duplicate = ChangeSet::new(
            project_id(),
            session,
            operation,
            timestamp(200),
            vec![FileChange::created("src/second.rs", state(b"second", false)).expect("created")],
        )
        .expect("valid change set");
        let error = repository
            .record_change_set(&duplicate)
            .expect_err("a second change set for one operation must be rejected");
        assert!(matches!(error, StorageError::Conflict { .. }), "{error:?}");
        let message = error.to_string();
        assert!(message.contains("already has a change set"), "{message}");
        assert!(message.contains(&operation.to_string()), "{message}");
        assert!(message.contains(&first.to_string()), "{message}");

        // The rejected write left no row behind.
        let stored: i64 = database
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT COUNT(*) FROM change_sets WHERE operation_id = ?1",
                    [operation.get()],
                    |row| row.get(0),
                )?)
            })
            .expect("counts change sets");
        assert_eq!(stored, 1);
    }
}
