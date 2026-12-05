// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: hierarchy.rs
// Author: Ahmet Kiremitci
// Description: Aggregated, lazily loaded hierarchy of recorded changes

//! Hierarchical tracking queries.
//!
//! The tree is built from recorded facts only. Every change set resolves to one
//! *effective* attribution: the operation's own columns, or — when the built-in
//! watcher recorded the revision first and an adapter later linked trusted
//! metadata — the explicit annotation row. The annotation never replaces the
//! original record and never creates a second change set; `change_set_id` is
//! unique in `change_set_annotations`, so a linked revision is counted once.
//!
//! Aggregates are computed in SQL in one pass per tree level. A level is only
//! computed when it is expanded, and change set leaves are paginated, so a large
//! history is never loaded as one tree.
//!
//! Unknown identities are grouped under a stable `unknown` key with a
//! `COALESCE`d label. They are never merged into a real tool, agent or model and
//! never guessed from timing, a process name or a file path.

use std::collections::BTreeMap;

use agentundo_core::{ProjectId, Timestamp};
use rusqlite::types::Value;
use rusqlite::Row;

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// One level of the tracking tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierarchyLevel {
    /// Tools that recorded changes.
    Tools,
    /// Agents of one tool.
    Agents,
    /// Provider/model/router groups of one agent.
    Models,
    /// Execution segments of one agent and model group.
    Segments,
    /// Recorded change sets (the leaf level).
    ChangeSets,
}

impl HierarchyLevel {
    /// Stable text form used by the IPC layer.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tools => "tool",
            Self::Agents => "agent",
            Self::Models => "model",
            Self::Segments => "segment",
            Self::ChangeSets => "change_set",
        }
    }
}

/// Parent node whose children are requested.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HierarchyParent {
    /// Level the parent belongs to; children of a tool are agents, and so on.
    pub level: Option<HierarchyLevel>,
    /// Effective tool key, when the parent is below the tool level.
    pub tool: Option<String>,
    /// Effective instance key; an empty string is the "no instance" scope.
    pub instance: Option<String>,
    /// Effective agent identifier.
    pub agent_id: Option<i64>,
    /// Effective provider.
    pub provider: Option<String>,
    /// Effective model.
    pub model: Option<String>,
    /// Effective router.
    pub router: Option<String>,
    /// Execution segment identifier.
    pub segment_id: Option<i64>,
}

/// Narrowing applied to every level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HierarchyFilter {
    /// Only change sets of one effective tool.
    pub tool: Option<String>,
    /// Only change sets of one effective agent name.
    pub agent: Option<String>,
    /// Only change sets whose effective provider matches.
    pub provider: Option<String>,
    /// Only change sets whose effective model matches.
    pub model: Option<String>,
    /// Only change sets whose effective router matches.
    pub router: Option<String>,
    /// Case-insensitive text matched against tool, agent, model and file paths.
    pub search: Option<String>,
    /// Inclusive lower bound of the change set time, in milliseconds.
    pub from_ms: Option<i64>,
    /// Inclusive upper bound of the change set time, in milliseconds.
    pub to_ms: Option<i64>,
}

/// Exact, identity based scope used to resolve recovery change sets.
///
/// Every field is a stored identifier or exact stored key. A display name
/// comparison is never used, and an absent field means "any", so an empty
/// query resolves the whole project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScopeQuery {
    /// Effective tool key.
    pub tool: Option<String>,
    /// Effective tool instance id.
    pub instance: Option<i64>,
    /// Effective agent id.
    pub agent: Option<i64>,
    /// Whether an agent scope also covers every sub-agent below it.
    pub agent_subtree: bool,
    /// Effective provider.
    pub provider: Option<String>,
    /// Effective router.
    pub router: Option<String>,
    /// Whether the query selects only records without a router.
    ///
    /// An unknown router is its own scope. Treating it as "any router" would
    /// pull unrelated change sets into a recovery plan.
    pub router_unset: bool,
    /// Effective model.
    pub model: Option<String>,
    /// Execution segment id.
    pub segment: Option<i64>,
    /// Session id.
    pub session: Option<i64>,
    /// Task reference recorded on the session.
    pub task_ref: Option<String>,
    /// Project-relative portable path that one file change must touch.
    pub path: Option<String>,
    /// Exact change set id.
    pub change_set: Option<i64>,
}

impl ScopeQuery {
    /// Rejects blank keys that would otherwise select a real empty label.
    pub fn validate(&self) -> StorageResult<()> {
        for (name, value) in [
            ("tool", &self.tool),
            ("provider", &self.provider),
            ("router", &self.router),
            ("model", &self.model),
        ] {
            if value.as_ref().is_some_and(|value| value.trim().is_empty()) {
                return Err(StorageError::InvalidInput {
                    message: format!("{name} scope must not be blank"),
                });
            }
        }
        if self.router_unset && self.router.is_some() {
            return Err(StorageError::InvalidInput {
                message: "a router scope cannot be both set and unset".to_string(),
            });
        }
        if self
            .path
            .as_ref()
            .is_some_and(|path| path.trim().is_empty())
        {
            return Err(StorageError::InvalidInput {
                message: "a file change scope requires a path".to_string(),
            });
        }
        Ok(())
    }
}

/// One aggregated tree node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HierarchyNode {
    /// Stable node key inside the project.
    pub key: String,
    /// Level this node belongs to.
    pub level: HierarchyLevel,
    /// Display label. `None` only for an empty segment label, never invented.
    pub label: String,
    /// Effective tool key, when attributed.
    pub tool: Option<String>,
    /// Display name of the effective tool, when attributed.
    pub tool_display: Option<String>,
    /// Effective tool instance key, when reported.
    pub instance: Option<String>,
    /// Effective agent identifier, when attributed.
    pub agent_id: Option<i64>,
    /// Effective agent name, when attributed.
    pub agent_name: Option<String>,
    /// Effective agent kind (`orchestrator`, `main`, `subagent`, `unknown`).
    pub agent_kind: Option<String>,
    /// Parent agent identity, when the agent is a sub-agent.
    pub parent_agent_id: Option<i64>,
    /// Effective provider, when reported.
    pub provider: Option<String>,
    /// Effective model, when reported.
    pub model: Option<String>,
    /// Effective router, when reported.
    pub router: Option<String>,
    /// Execution segment identifier, for a segment node.
    pub segment_id: Option<i64>,
    /// One-based segment ordinal inside its session.
    pub ordinal: Option<u32>,
    /// Session the leaf belongs to.
    pub session_id: Option<i64>,
    /// Task reference recorded on the leaf's session.
    pub task_ref: Option<String>,
    /// Change set identifier, for a leaf.
    pub change_set_id: Option<i64>,
    /// Number of distinct sessions behind the node.
    pub session_count: u64,
    /// Number of distinct execution segments behind the node.
    pub segment_count: u64,
    /// Number of distinct operations behind the node.
    pub operation_count: u64,
    /// Number of change sets behind the node.
    pub change_set_count: u64,
    /// Number of file changes behind the node.
    pub file_count: u64,
    /// Recorded insertions, summed over known rows.
    pub insertions: u64,
    /// Recorded deletions, summed over known rows.
    pub deletions: u64,
    /// Whether every file change behind the node carries line counts.
    pub line_stats_complete: bool,
    /// Earliest change set time behind the node, in milliseconds.
    pub first_at: Option<i64>,
    /// Newest change set time behind the node, in milliseconds.
    pub last_at: Option<i64>,
    /// Whether an applied undo targeted this change set by identity.
    pub undoable: bool,
    /// Whether an applied undo targeted this change set and a redo can run.
    pub redoable: bool,
    /// Whether the newest applied undo moved only some recorded hunks.
    ///
    /// A partial undo leaves the change set undoable; it must never be shown as
    /// fully undone.
    pub partially_undone: bool,
    /// Whether the node groups an identity the tool did not report.
    pub unknown_attribution: bool,
}

/// One page of tree children.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HierarchyPage {
    /// Nodes of the requested level, newest activity first.
    pub nodes: Vec<HierarchyNode>,
    /// Total number of nodes of this level matching the query.
    pub total: u64,
}

/// Read-only hierarchy queries over recorded change sets.
#[derive(Clone)]
pub struct SqliteHierarchyRepository {
    database: Database,
}

/// Marker used in group keys for an identity that was never reported.
const UNKNOWN: &str = "unknown";

impl SqliteHierarchyRepository {
    /// Creates the repository.
    pub fn new(database: &Database) -> Self {
        Self {
            database: database.clone(),
        }
    }

    /// Loads the children of `parent`.
    ///
    /// A tool-level parent applies its tool (and real instance) scope only:
    /// identity fields are meaningless above the agent level and are ignored,
    /// so a tool node keeps every agent of the tool regardless of the identity
    /// sentinels the desktop tree sends for an unreported identity. `offset`
    /// and `limit` paginate change set leaves; an aggregate level is small
    /// enough to return whole, and `limit` still bounds it. No query loads
    /// descendants eagerly.
    pub fn children(
        &self,
        project: ProjectId,
        parent: &HierarchyParent,
        filter: &HierarchyFilter,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        validate_filter(filter)?;
        let level = next_level(parent.level)?;
        self.database.with_connection(|connection| {
            let mut query = FactsQuery::new(project, parent, filter);
            match level {
                HierarchyLevel::Tools => self.tools(connection, &mut query, offset, limit),
                HierarchyLevel::Agents => self.agents(connection, &mut query, offset, limit),
                HierarchyLevel::Models => self.models(connection, &mut query, offset, limit),
                HierarchyLevel::Segments => self.segments(connection, &mut query, offset, limit),
                HierarchyLevel::ChangeSets => {
                    self.change_sets(connection, &mut query, offset, limit)
                }
            }
        })
    }

    fn tools(
        &self,
        connection: &rusqlite::Connection,
        query: &mut FactsQuery,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        // The aggregate runs on the derived read model and the dimension row is
        // joined afterwards, so the scan is a covering index walk over the
        // facts table instead of a join to `file_changes` for every change set.
        let where_sql = query.where_sql("f.project_id", true);
        let sql = format!(
            "SELECT COALESCE(t.key, '{UNKNOWN}') AS group_key,
                    COALESCE(t.display_name, 'Unknown source') AS label,
                    t.key, t.display_name,
                    a.session_count, a.segment_count, a.operation_count,
                    a.change_set_count, a.file_count, a.insertions, a.deletions,
                    a.missing_line_stats, a.first_at, a.last_at
             FROM (
                 SELECT tool_id,
                        COUNT(DISTINCT session_id) AS session_count,
                        COUNT(DISTINCT segment_id) AS segment_count,
                        COUNT(DISTINCT operation_id) AS operation_count,
                        COUNT(*) AS change_set_count,
                        SUM(file_count) AS file_count,
                        SUM(insertions) AS insertions,
                        SUM(deletions) AS deletions,
                        SUM(missing_line_stats) AS missing_line_stats,
                        MIN(created_at) AS first_at,
                        MAX(created_at) AS last_at
                 FROM change_set_facts f
                 {where_sql}
                 GROUP BY tool_id
             ) a
             LEFT JOIN tools t ON t.id = a.tool_id
             ORDER BY a.last_at DESC, group_key ASC
             LIMIT ? OFFSET ?"
        );
        query.push_limit(offset, limit);
        let mut nodes = collect(connection, &sql, &query.values, map_tool)?;
        for node in &mut nodes {
            node.recompute_unknown();
        }
        Ok(HierarchyPage {
            total: nodes.len() as u64,
            nodes,
        })
    }

    fn agents(
        &self,
        connection: &rusqlite::Connection,
        query: &mut FactsQuery,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        let where_sql = query.where_sql("f.project_id", false);
        let sql = format!(
            "SELECT COALESCE(a.agent_id, -1) AS group_key,
                    COALESCE(ag.name, 'Unknown agent') AS label,
                    t.key, t.display_name, ti.instance_key,
                    a.agent_id, ag.name, ag.kind, ag.parent_agent_id,
                    a.session_count, a.segment_count, a.operation_count,
                    a.change_set_count, a.file_count, a.insertions, a.deletions,
                    a.missing_line_stats, a.first_at, a.last_at
             FROM (
                 SELECT tool_id, tool_instance_id, agent_id,
                        COUNT(DISTINCT session_id) AS session_count,
                        COUNT(DISTINCT segment_id) AS segment_count,
                        COUNT(DISTINCT operation_id) AS operation_count,
                        COUNT(*) AS change_set_count,
                        SUM(file_count) AS file_count,
                        SUM(insertions) AS insertions,
                        SUM(deletions) AS deletions,
                        SUM(missing_line_stats) AS missing_line_stats,
                        MIN(created_at) AS first_at,
                        MAX(created_at) AS last_at
                 FROM change_set_facts f
                 {where_sql}
                 GROUP BY tool_id, tool_instance_id, agent_id
             ) a
             LEFT JOIN tools t ON t.id = a.tool_id
             LEFT JOIN tool_instances ti ON ti.id = a.tool_instance_id
             LEFT JOIN agents ag ON ag.id = a.agent_id
             ORDER BY a.last_at DESC, ag.name ASC
             LIMIT ? OFFSET ?"
        );
        query.push_limit(offset, limit);
        let mut nodes = collect(connection, &sql, &query.values, map_agent)?;
        for node in &mut nodes {
            node.recompute_unknown();
        }
        Ok(HierarchyPage {
            total: nodes.len() as u64,
            nodes,
        })
    }

    fn models(
        &self,
        connection: &rusqlite::Connection,
        query: &mut FactsQuery,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        let where_sql = query.where_sql("f.project_id", false);
        let sql = format!(
            "SELECT COALESCE(a.provider, '-') || '|' || COALESCE(a.model, '-') || '|' ||
                    COALESCE(a.router, '-') AS group_key,
                    COALESCE(a.model, 'Unknown model') AS label,
                    t.key, t.display_name, ti.instance_key,
                    a.agent_id, ag.name, ag.kind, ag.parent_agent_id,
                    a.provider, a.model, a.router,
                    a.session_count, a.segment_count, a.operation_count,
                    a.change_set_count, a.file_count, a.insertions, a.deletions,
                    a.missing_line_stats, a.first_at, a.last_at
             FROM (
                 SELECT tool_id, agent_id, provider, model, router,
                        MIN(tool_instance_id) AS tool_instance_id,
                        COUNT(DISTINCT session_id) AS session_count,
                        COUNT(DISTINCT segment_id) AS segment_count,
                        COUNT(DISTINCT operation_id) AS operation_count,
                        COUNT(*) AS change_set_count,
                        SUM(file_count) AS file_count,
                        SUM(insertions) AS insertions,
                        SUM(deletions) AS deletions,
                        SUM(missing_line_stats) AS missing_line_stats,
                        MIN(created_at) AS first_at,
                        MAX(created_at) AS last_at
                 FROM change_set_facts f
                 {where_sql}
                 GROUP BY tool_id, agent_id, provider, model, router
             ) a
             LEFT JOIN tools t ON t.id = a.tool_id
             LEFT JOIN tool_instances ti ON ti.id = a.tool_instance_id
             LEFT JOIN agents ag ON ag.id = a.agent_id
             ORDER BY a.last_at DESC, label ASC
             LIMIT ? OFFSET ?"
        );
        query.push_limit(offset, limit);
        let mut nodes = collect(connection, &sql, &query.values, map_model)?;
        for node in &mut nodes {
            node.recompute_unknown();
        }
        Ok(HierarchyPage {
            total: nodes.len() as u64,
            nodes,
        })
    }

    fn segments(
        &self,
        connection: &rusqlite::Connection,
        query: &mut FactsQuery,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        let where_sql = query.where_sql("f.project_id", false);
        let sql = format!(
            "SELECT COALESCE(a.segment_id, -1) AS group_key,
                    CASE
                        WHEN a.segment_id IS NULL THEN 'No execution segment'
                        ELSE 'Segment ' || COALESCE(es.ordinal, 0)
                    END AS label,
                    t.key, t.display_name, ti.instance_key,
                    a.agent_id, ag.name, ag.kind, ag.parent_agent_id,
                    a.provider, a.model, a.router,
                    a.segment_id, es.ordinal,
                    a.session_id, s.task_ref,
                    a.session_count, a.segment_count, a.operation_count,
                    a.change_set_count, a.file_count, a.insertions, a.deletions,
                    a.missing_line_stats, a.first_at, a.last_at
             FROM (
                 SELECT segment_id, session_id,
                        MIN(tool_id) AS tool_id,
                        MIN(tool_instance_id) AS tool_instance_id,
                        MIN(agent_id) AS agent_id,
                        MIN(provider) AS provider,
                        MIN(model) AS model,
                        MIN(router) AS router,
                        -- One row is one segment of one session, so both counts
                        -- are exact without a distinct pass over the group.
                        1 AS session_count,
                        CASE WHEN segment_id IS NULL THEN 0 ELSE 1 END AS segment_count,
                        COUNT(DISTINCT operation_id) AS operation_count,
                        COUNT(*) AS change_set_count,
                        SUM(file_count) AS file_count,
                        SUM(insertions) AS insertions,
                        SUM(deletions) AS deletions,
                        SUM(missing_line_stats) AS missing_line_stats,
                        MIN(created_at) AS first_at,
                        MAX(created_at) AS last_at
                 FROM change_set_facts f
                 {where_sql}
                 GROUP BY segment_id, session_id
             ) a
             LEFT JOIN tools t ON t.id = a.tool_id
             LEFT JOIN tool_instances ti ON ti.id = a.tool_instance_id
             LEFT JOIN agents ag ON ag.id = a.agent_id
             LEFT JOIN execution_segments es ON es.id = a.segment_id
             LEFT JOIN sessions s ON s.id = a.session_id
             ORDER BY a.last_at DESC, group_key DESC
             LIMIT ? OFFSET ?"
        );
        query.push_limit(offset, limit);
        let mut nodes = collect(connection, &sql, &query.values, map_segment)?;
        for node in &mut nodes {
            node.recompute_unknown();
            node.undoable = true;
        }
        Ok(HierarchyPage {
            total: nodes.len() as u64,
            nodes,
        })
    }

    fn change_sets(
        &self,
        connection: &rusqlite::Connection,
        query: &mut FactsQuery,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        // The count and the page share one predicate but filter different
        // tables: the count reads the facts table, the page is ordered through
        // `change_sets`. The clauses are built once, so the bound values are
        // pushed exactly once.
        let extra = {
            let clauses = query.extra_clauses(false);
            if clauses.is_empty() {
                String::new()
            } else {
                format!(" AND {}", clauses.join(" AND "))
            }
        };
        let total: u64 = {
            let count_sql =
                format!("SELECT COUNT(*) FROM change_set_facts f WHERE f.project_id = ?{extra}");
            connection.query_row(
                &count_sql,
                rusqlite::params_from_iter(query.values.iter()),
                |row| row.get::<_, i64>(0),
            )? as u64
        };
        let where_sql = format!(" WHERE cs.project_id = ?{extra}");
        // The page is ordered through `change_sets`, whose (project_id,
        // created_at DESC, id DESC) index already exists, so only the rows of
        // the page are looked up in the facts table.
        let sql = format!(
            "SELECT f.change_set_id AS group_key,
                    'Change set ' || f.change_set_id AS label,
                    t.key, t.display_name, ti.instance_key,
                    f.agent_id, ag.name, ag.kind, ag.parent_agent_id,
                    f.provider, f.model, f.router, f.segment_id, NULL AS ordinal,
                    f.session_id, s.task_ref, f.change_set_id,
                    1, CASE WHEN f.segment_id IS NULL THEN 0 ELSE 1 END, 1, 1,
                    f.file_count, f.insertions, f.deletions, f.missing_line_stats,
                    f.created_at, f.created_at,
                    COALESCE(undone.redo_of, 0), COALESCE(undone.applied, 0),
                    COALESCE(undone.partial, 0), COALESCE(undone.left_behind, 0)
             FROM change_sets cs
             JOIN change_set_facts f ON f.change_set_id = cs.id
             LEFT JOIN tools t ON t.id = f.tool_id
             LEFT JOIN tool_instances ti ON ti.id = f.tool_instance_id
             LEFT JOIN agents ag ON ag.id = f.agent_id
             LEFT JOIN sessions s ON s.id = f.session_id
             LEFT JOIN (SELECT undo.target_change_set_id,
                               COUNT(*) AS redo_of,
                               MAX(undo.all_applied) AS applied,
                               MAX(undo.partial) AS partial,
                               MAX(undo.left_behind) AS left_behind
                        FROM (SELECT o.id,
                                     o.target_change_set_id,
                                     MAX(o.partial) AS partial,
                                     CASE WHEN COUNT(a.id) = 0 THEN 1
                                          ELSE MIN(CASE WHEN a.status = 'applied' THEN 1 ELSE 0 END)
                                     END AS all_applied,
                                     MAX(CASE WHEN a.status IN ('conflict', 'skipped',
                                                                'failed', 'pending')
                                              THEN 1 ELSE 0 END) AS left_behind
                              FROM recovery_operations o
                              LEFT JOIN recovery_file_actions a
                                     ON a.recovery_operation_id = o.id
                              WHERE o.kind = 'undo' AND o.status = 'applied'
                                AND o.target_change_set_id IS NOT NULL
                              GROUP BY o.id) undo
                        GROUP BY undo.target_change_set_id) undone
                    ON undone.target_change_set_id = f.change_set_id
             {where_sql}
             ORDER BY cs.created_at DESC, cs.id DESC
             LIMIT ? OFFSET ?"
        );
        query.push_limit(offset, limit);
        let mut nodes = collect(connection, &sql, &query.values, map_change_set)?;
        for node in &mut nodes {
            node.recompute_unknown();
            node.undoable = !node.redoable || node.partially_undone;
        }
        Ok(HierarchyPage { nodes, total })
    }
}

/// The shared attribution view.
///
/// An annotation wins over the operation columns per field: it exists only when
/// an adapter proved the watcher-recorded revision belongs to a tool run, and it
/// is never written over an already attributed operation. `COALESCE` therefore
/// upgrades a watcher record without losing context that was already trusted.
pub(crate) fn attributed_cte() -> &'static str {
    "WITH attributed AS (
        SELECT cs.id AS change_set_id, cs.project_id, cs.session_id, cs.operation_id,
               cs.created_at,
               COALESCE(a.tool_id, o.tool_id) AS tool_id,
               COALESCE(a.tool_instance_id, o.tool_instance_id) AS tool_instance_id,
               COALESCE(a.agent_id, o.agent_id) AS agent_id,
               COALESCE(a.execution_segment_id, o.execution_segment_id) AS segment_id,
               COALESCE(a.router, o.router) AS router,
               COALESCE(a.provider, o.provider) AS provider,
               COALESCE(a.model, o.model) AS model,
               t.key AS tool_key, t.display_name AS tool_display,
               ti.instance_key AS instance_key,
               ag.name AS agent_name, ag.kind AS agent_kind,
               ag.parent_agent_id AS parent_agent_id,
               s.task_ref AS task_ref
        FROM change_sets cs
        JOIN operations o ON o.id = cs.operation_id
        LEFT JOIN change_set_annotations a ON a.change_set_id = cs.id
        LEFT JOIN tools t ON t.id = COALESCE(a.tool_id, o.tool_id)
        LEFT JOIN tool_instances ti ON ti.id = COALESCE(a.tool_instance_id, o.tool_instance_id)
        LEFT JOIN agents ag ON ag.id = COALESCE(a.agent_id, o.agent_id)
        LEFT JOIN sessions s ON s.id = cs.session_id
        WHERE cs.project_id = ?
    )"
}

/// One query's project, parent scope, filter and bound values.
///
/// The scope is expressed against the derived facts table. Identity keys are
/// resolved through their unique dimension tables inside the SQL, which keeps
/// the aggregate a single covering index scan instead of a join to every
/// dimension row of the project.
struct FactsQuery {
    values: Vec<Value>,
    scope: Vec<String>,
    filter: HierarchyFilter,
}

impl FactsQuery {
    fn new(project: ProjectId, parent: &HierarchyParent, filter: &HierarchyFilter) -> Self {
        let mut values = vec![Value::Integer(project.get())];
        let mut scope = Vec::new();

        if let Some(tool) = &parent.tool {
            if tool == UNKNOWN {
                scope.push("f.tool_id IS NULL".to_string());
            } else {
                scope.push("f.tool_id = (SELECT id FROM tools WHERE key = ?)".to_string());
                values.push(Value::Text(tool.clone()));
            }
        }
        // A tool node is an aggregate over every fact of one tool: `tools()`
        // groups by `tool_id` alone and the node never carries an identity.
        // Its children are the agents of the tool across every instance, agent
        // and model, so identity is not part of a tool-level parent's scope.
        // The desktop tree still sends identity sentinels for a tool node
        // (`agent_id = -1`, `provider`/`model`/`router` = "unknown"), and
        // applying them over-constrains the query: the OpenCode tool, whose
        // facts carry a real provider and model, then matches zero rows because
        // every sentinel becomes an `IS NULL` clause, while the watcher tool
        // (NULL identities) keeps its children. Identity only distinguishes
        // nodes below the tool level.
        //
        // A tool instance stays in scope: the tool aggregate ignores it, but the
        // agent children are grouped by `tool_instance_id`, so narrowing one
        // instance is a supported scope and is not an identity sentinel.
        let identity_scope = parent.level != Some(HierarchyLevel::Tools);
        if let Some(instance) = &parent.instance {
            if instance.is_empty() {
                scope.push(
                    "(f.tool_instance_id IS NULL OR f.tool_instance_id IN \
                     (SELECT id FROM tool_instances WHERE instance_key = ''))"
                        .to_string(),
                );
            } else {
                scope.push(
                    "f.tool_instance_id IN \
                     (SELECT id FROM tool_instances WHERE instance_key = ?)"
                        .to_string(),
                );
                values.push(Value::Text(instance.clone()));
            }
        }
        if identity_scope {
            if let Some(agent_id) = parent.agent_id {
                if agent_id < 0 {
                    scope.push("f.agent_id IS NULL".to_string());
                } else {
                    scope.push("f.agent_id = ?".to_string());
                    values.push(Value::Integer(agent_id));
                }
            }
            for (column, value) in [
                ("provider", parent.provider.as_ref()),
                ("model", parent.model.as_ref()),
                ("router", parent.router.as_ref()),
            ] {
                if let Some(value) = value {
                    if value == UNKNOWN {
                        scope.push(format!("f.{column} IS NULL"));
                    } else {
                        scope.push(format!("f.{column} = ?"));
                        values.push(Value::Text(value.clone()));
                    }
                }
            }
            if let Some(segment_id) = parent.segment_id {
                scope.push("f.segment_id = ?".to_string());
                values.push(Value::Integer(segment_id));
            }
        }

        Self {
            values,
            scope,
            filter: filter.clone(),
        }
    }

    /// Builds the `WHERE` fragment, starting with the project scope. The
    /// project value is bound first, so it must be the first placeholder.
    /// `project_expr` is the qualified column the project is matched on: an
    /// aggregate reads the facts table, while the leaf page is ordered through
    /// `change_sets` so it must be filtered on that table to keep its index
    /// order. `include_identity_search` adds the tool, agent and model labels to
    /// the text match; a leaf level already returns the file paths whose match
    /// is the useful part.
    fn where_sql(&mut self, project_expr: &str, include_identity_search: bool) -> String {
        let mut sql = format!(" WHERE {project_expr} = ?");
        for clause in self.extra_clauses(include_identity_search) {
            sql.push_str(" AND ");
            sql.push_str(&clause);
        }
        sql
    }

    /// The scope and filter clauses without the project, so the same predicate
    /// can be applied to either table. Bound values are pushed in order.
    fn extra_clauses(&mut self, include_identity_search: bool) -> Vec<String> {
        let mut clauses = self.scope.clone();
        if let Some(tool) = &self.filter.tool {
            if tool == UNKNOWN {
                clauses.push("f.tool_id IS NULL".to_string());
            } else {
                clauses.push("f.tool_id = (SELECT id FROM tools WHERE key = ?)".to_string());
                self.values.push(Value::Text(tool.clone()));
            }
        }
        if let Some(agent) = &self.filter.agent {
            if agent == UNKNOWN {
                clauses.push("f.agent_id IS NULL".to_string());
            } else {
                clauses.push("f.agent_id IN (SELECT id FROM agents WHERE name = ?)".to_string());
                self.values.push(Value::Text(agent.clone()));
            }
        }
        for (column, value) in [
            ("provider", self.filter.provider.as_ref()),
            ("model", self.filter.model.as_ref()),
            ("router", self.filter.router.as_ref()),
        ] {
            if let Some(value) = value {
                if value == UNKNOWN {
                    clauses.push(format!("f.{column} IS NULL"));
                } else {
                    clauses.push(format!("f.{column} = ?"));
                    self.values.push(Value::Text(value.clone()));
                }
            }
        }
        if let Some(from) = self.filter.from_ms {
            clauses.push("f.created_at >= ?".to_string());
            self.values.push(Value::Integer(from));
        }
        if let Some(to) = self.filter.to_ms {
            clauses.push("f.created_at <= ?".to_string());
            self.values.push(Value::Integer(to));
        }
        if let Some(search) = &self.filter.search {
            let pattern = format!("%{}%", search.trim());
            // One scan of `file_changes` with a bloom filter beats one index
            // probe per change set: measured at one million change sets this is
            // 0.58 s instead of 1.44 s for the same predicate.
            let mut parts = vec!["f.change_set_id IN \
                 (SELECT sx.change_set_id FROM file_changes sx WHERE sx.path LIKE ?)"
                .to_string()];
            self.values.push(Value::Text(pattern.clone()));
            if include_identity_search {
                parts.push(
                    "EXISTS (SELECT 1 FROM tools st WHERE st.id = f.tool_id \
                     AND COALESCE(st.display_name, '') LIKE ?)"
                        .to_string(),
                );
                self.values.push(Value::Text(pattern.clone()));
                parts.push(
                    "EXISTS (SELECT 1 FROM agents sa WHERE sa.id = f.agent_id \
                     AND COALESCE(sa.name, '') LIKE ?)"
                        .to_string(),
                );
                self.values.push(Value::Text(pattern.clone()));
                parts.push("COALESCE(f.model, '') LIKE ?".to_string());
                self.values.push(Value::Text(pattern));
            }
            clauses.push(format!("({})", parts.join(" OR ")));
        }
        clauses
    }

    fn push_limit(&mut self, offset: usize, limit: usize) {
        // `LIMIT` is bound before `OFFSET` in SQL, so the values follow that
        // order; swapping them would make a limit of zero drop every row.
        self.values
            .push(Value::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));
        self.values
            .push(Value::Integer(i64::try_from(offset).unwrap_or(i64::MAX)));
    }
}

fn collect(
    connection: &rusqlite::Connection,
    sql: &str,
    values: &[Value],
    map: fn(&Row<'_>) -> rusqlite::Result<HierarchyNode>,
) -> StorageResult<Vec<HierarchyNode>> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), map)?;
    let mut nodes = Vec::new();
    for row in rows {
        nodes.push(row?);
    }
    Ok(nodes)
}

fn next_level(parent: Option<HierarchyLevel>) -> StorageResult<HierarchyLevel> {
    match parent {
        None | Some(HierarchyLevel::ChangeSets) => {
            if matches!(parent, Some(HierarchyLevel::ChangeSets)) {
                Err(StorageError::InvalidInput {
                    message: "change set leaves have no children in the tracking tree".to_string(),
                })
            } else {
                Ok(HierarchyLevel::Tools)
            }
        }
        Some(HierarchyLevel::Tools) => Ok(HierarchyLevel::Agents),
        Some(HierarchyLevel::Agents) => Ok(HierarchyLevel::Models),
        Some(HierarchyLevel::Models) => Ok(HierarchyLevel::Segments),
        Some(HierarchyLevel::Segments) => Ok(HierarchyLevel::ChangeSets),
    }
}

fn validate_filter(filter: &HierarchyFilter) -> StorageResult<()> {
    for (name, value) in [
        ("provider", &filter.provider),
        ("model", &filter.model),
        ("router", &filter.router),
    ] {
        if value.as_ref().is_some_and(|value| value.trim().is_empty()) {
            return Err(StorageError::InvalidInput {
                message: format!("{name} filter must not be blank"),
            });
        }
    }
    if let (Some(from), Some(to)) = (filter.from_ms, filter.to_ms) {
        if from > to {
            return Err(StorageError::InvalidInput {
                message: "the start of a date filter must not be after its end".to_string(),
            });
        }
    }
    Ok(())
}

fn text(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<String>> {
    row.get(index)
}

fn number(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    Ok(u64::try_from(value).unwrap_or(0))
}

fn optional_number(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<u64>> {
    let value: Option<i64> = row.get(index)?;
    Ok(value.and_then(|value| u64::try_from(value).ok()))
}

fn map_tool(row: &Row<'_>) -> rusqlite::Result<HierarchyNode> {
    Ok(HierarchyNode {
        key: format!("tool:{}", row.get::<_, String>(0)?),
        level: HierarchyLevel::Tools,
        label: row.get(1)?,
        tool: text(row, 2)?,
        tool_display: text(row, 3)?,
        instance: None,
        agent_id: None,
        agent_name: None,
        agent_kind: None,
        parent_agent_id: None,
        provider: None,
        model: None,
        router: None,
        segment_id: None,
        ordinal: None,
        session_id: None,
        task_ref: None,
        change_set_id: None,
        session_count: number(row, 4)?,
        segment_count: number(row, 5)?,
        operation_count: number(row, 6)?,
        change_set_count: number(row, 7)?,
        file_count: number(row, 8)?,
        insertions: number(row, 9)?,
        deletions: number(row, 10)?,
        line_stats_complete: number(row, 11)? == 0,
        first_at: row.get(12)?,
        last_at: row.get(13)?,
        undoable: true,
        redoable: false,
        partially_undone: false,
        unknown_attribution: false,
    })
}

fn map_agent(row: &Row<'_>) -> rusqlite::Result<HierarchyNode> {
    Ok(HierarchyNode {
        key: format!(
            "agent:{}:{}:{}",
            text(row, 2)?.unwrap_or_else(|| UNKNOWN.to_string()),
            text(row, 4)?.unwrap_or_default(),
            row.get::<_, i64>(0)?
        ),
        level: HierarchyLevel::Agents,
        label: row.get(1)?,
        tool: text(row, 2)?,
        tool_display: text(row, 3)?,
        instance: text(row, 4)?,
        agent_id: optional_number(row, 5)?.map(|value| value as i64),
        agent_name: text(row, 6)?,
        agent_kind: text(row, 7)?,
        parent_agent_id: row.get(8)?,
        provider: None,
        model: None,
        router: None,
        segment_id: None,
        ordinal: None,
        session_id: None,
        task_ref: None,
        change_set_id: None,
        session_count: number(row, 9)?,
        segment_count: number(row, 10)?,
        operation_count: number(row, 11)?,
        change_set_count: number(row, 12)?,
        file_count: number(row, 13)?,
        insertions: number(row, 14)?,
        deletions: number(row, 15)?,
        line_stats_complete: number(row, 16)? == 0,
        first_at: row.get(17)?,
        last_at: row.get(18)?,
        undoable: true,
        redoable: false,
        partially_undone: false,
        unknown_attribution: false,
    })
}

fn map_model(row: &Row<'_>) -> rusqlite::Result<HierarchyNode> {
    Ok(HierarchyNode {
        key: format!(
            "model:{}:{}:{}:{}:{}",
            text(row, 2)?.unwrap_or_else(|| UNKNOWN.to_string()),
            text(row, 4)?.unwrap_or_default(),
            row.get::<_, Option<i64>>(5)?.unwrap_or(-1),
            text(row, 9)?.unwrap_or_else(|| "-".to_string()),
            text(row, 10)?.unwrap_or_else(|| "-".to_string())
        ),
        level: HierarchyLevel::Models,
        label: row.get(1)?,
        tool: text(row, 2)?,
        tool_display: text(row, 3)?,
        instance: text(row, 4)?,
        agent_id: optional_number(row, 5)?.map(|value| value as i64),
        agent_name: text(row, 6)?,
        agent_kind: text(row, 7)?,
        parent_agent_id: row.get(8)?,
        provider: text(row, 9)?,
        model: text(row, 10)?,
        router: text(row, 11)?,
        segment_id: None,
        ordinal: None,
        session_id: None,
        task_ref: None,
        change_set_id: None,
        session_count: number(row, 12)?,
        segment_count: number(row, 13)?,
        operation_count: number(row, 14)?,
        change_set_count: number(row, 15)?,
        file_count: number(row, 16)?,
        insertions: number(row, 17)?,
        deletions: number(row, 18)?,
        line_stats_complete: number(row, 19)? == 0,
        first_at: row.get(20)?,
        last_at: row.get(21)?,
        undoable: true,
        redoable: false,
        partially_undone: false,
        unknown_attribution: false,
    })
}

fn map_segment(row: &Row<'_>) -> rusqlite::Result<HierarchyNode> {
    Ok(HierarchyNode {
        key: format!("segment:{}", row.get::<_, i64>(0)?),
        level: HierarchyLevel::Segments,
        label: row.get(1)?,
        tool: text(row, 2)?,
        tool_display: text(row, 3)?,
        instance: text(row, 4)?,
        agent_id: optional_number(row, 5)?.map(|value| value as i64),
        agent_name: text(row, 6)?,
        agent_kind: text(row, 7)?,
        parent_agent_id: row.get(8)?,
        provider: text(row, 9)?,
        model: text(row, 10)?,
        router: text(row, 11)?,
        segment_id: row.get(12)?,
        ordinal: optional_number(row, 13)?.map(|value| value as u32),
        session_id: row.get(14)?,
        task_ref: text(row, 15)?,
        change_set_id: None,
        session_count: number(row, 16)?,
        segment_count: number(row, 17)?,
        operation_count: number(row, 18)?,
        change_set_count: number(row, 19)?,
        file_count: number(row, 20)?,
        insertions: number(row, 21)?,
        deletions: number(row, 22)?,
        line_stats_complete: number(row, 23)? == 0,
        first_at: row.get(24)?,
        last_at: row.get(25)?,
        undoable: true,
        redoable: false,
        partially_undone: false,
        unknown_attribution: false,
    })
}

fn map_change_set(row: &Row<'_>) -> rusqlite::Result<HierarchyNode> {
    let redo_of: i64 = row.get(27)?;
    let applied: i64 = row.get(28)?;
    let partial: i64 = row.get(29)?;
    let left_behind: i64 = row.get(30)?;
    Ok(HierarchyNode {
        key: format!("change_set:{}", row.get::<_, i64>(0)?),
        level: HierarchyLevel::ChangeSets,
        label: row.get(1)?,
        tool: text(row, 2)?,
        tool_display: text(row, 3)?,
        instance: text(row, 4)?,
        agent_id: optional_number(row, 5)?.map(|value| value as i64),
        agent_name: text(row, 6)?,
        agent_kind: text(row, 7)?,
        parent_agent_id: row.get(8)?,
        provider: text(row, 9)?,
        model: text(row, 10)?,
        router: text(row, 11)?,
        segment_id: row.get(12)?,
        ordinal: None,
        session_id: row.get(14)?,
        task_ref: text(row, 15)?,
        change_set_id: row.get(16)?,
        session_count: number(row, 17)?,
        segment_count: number(row, 18)?,
        operation_count: number(row, 19)?,
        change_set_count: number(row, 20)?,
        file_count: number(row, 21)?,
        insertions: number(row, 22)?,
        deletions: number(row, 23)?,
        line_stats_complete: number(row, 24)? == 0,
        first_at: row.get(25)?,
        last_at: row.get(26)?,
        undoable: applied == 0 || partial > 0 || left_behind > 0,
        redoable: redo_of > 0,
        partially_undone: partial > 0 || left_behind > 0,
        unknown_attribution: false,
    })
}

impl HierarchyNode {
    /// Marks a group whose identity was never reported.
    fn recompute_unknown(&mut self) {
        self.unknown_attribution = match self.level {
            HierarchyLevel::Tools => self.tool.is_none(),
            HierarchyLevel::Agents => self.agent_id.is_none(),
            HierarchyLevel::Models | HierarchyLevel::Segments | HierarchyLevel::ChangeSets => {
                self.agent_id.is_none() || self.model.is_none() && self.provider.is_none()
            }
        };
    }

    /// Returns the label to show for the node's timestamp range.
    pub fn range(&self) -> Option<(Timestamp, Timestamp)> {
        let first = Timestamp::from_millis(self.first_at?).ok()?;
        let last = Timestamp::from_millis(self.last_at?).ok()?;
        Some((first, last))
    }
}

/// Groups change set identifiers by their effective tool key.
///
/// Used by the recovery scope resolver and by tests; the tree itself uses SQL
/// aggregates.
pub fn group_by_tool(rows: &[(String, i64)]) -> BTreeMap<String, Vec<i64>> {
    let mut grouped: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for (tool, change_set) in rows {
        grouped.entry(tool.clone()).or_default().push(*change_set);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    use agentundo_core::integration::{
        AdapterCapability, AgentIdentity, AgentKind, Attribution, AttributionConfidence,
        CapabilitySet, CapabilitySupport, IntegrationMechanism, ModelContext, OperationKind,
        SessionRef, ToolDescriptor, ToolKey,
    };
    use agentundo_core::{FileChange, FileState, ProjectRepository, SnapshotStore, Timestamp};

    use crate::data_dir::DataPaths;
    use crate::integration_repository::IngestRequest;
    use crate::recovery_journal::{NewFileAction, NewRecoveryOperation};
    use crate::storage::Storage;
    use crate::{
        RecoveryFileActionKind, RecoveryFileActionStatus, RecoveryOperationKind,
        RecoveryOperationStatus,
    };

    fn fixture() -> (tempfile::TempDir, Storage, ProjectId) {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("paths");
        let storage = Storage::open(paths).expect("opens");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("registers")
            .id;
        (temp, storage, project)
    }

    fn descriptor(key: &str, display: &str) -> ToolDescriptor {
        ToolDescriptor::new(
            ToolKey::new(key).expect("key"),
            display,
            CapabilitySet::new([CapabilitySupport::new(
                AdapterCapability::FileChanges,
                IntegrationMechanism::EventStream,
            )])
            .expect("capabilities"),
        )
        .expect("descriptor")
    }

    fn attribution() -> Attribution {
        Attribution::new("test", AttributionConfidence::Reported).expect("attribution")
    }

    fn line_stats(
        before: Option<&[u8]>,
        after: Option<&[u8]>,
    ) -> Option<agentundo_core::LineStats> {
        let hunks =
            agentundo_diff::generate_hunks(before.unwrap_or_default(), after.unwrap_or_default())
                .ok()?;
        let insertions: usize = hunks.iter().map(|hunk| hunk.after_lines.len()).sum();
        let deletions: usize = hunks.iter().map(|hunk| hunk.before_lines.len()).sum();
        Some(agentundo_core::LineStats::new(
            u32::try_from(insertions).ok()?,
            u32::try_from(deletions).ok()?,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        storage: &Storage,
        project: ProjectId,
        tool: &ToolDescriptor,
        agent: &str,
        model: &str,
        session: &str,
        path: &str,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
        at: i64,
    ) -> agentundo_core::ChangeSetId {
        record_in(
            storage, project, tool, None, agent, model, session, path, before, after, at,
        )
    }

    /// Records one change set under an explicit tool instance key.
    #[allow(clippy::too_many_arguments)]
    fn record_in(
        storage: &Storage,
        project: ProjectId,
        tool: &ToolDescriptor,
        instance: Option<&str>,
        agent: &str,
        model: &str,
        session: &str,
        path: &str,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
        at: i64,
    ) -> agentundo_core::ChangeSetId {
        let snapshots = storage.snapshots().expect("snapshots");
        let state = |bytes: &[u8]| {
            let stored = snapshots.store_bytes(bytes).expect("stores");
            FileState::new(stored.hash, stored.size, false)
        };
        let mut change = FileChange::from_states(path, before.map(state), after.map(state))
            .expect("valid change")
            .expect("changed");
        if let Some(stats) = line_stats(before, after) {
            change = change.with_line_stats(stats);
        }
        let outcome = storage
            .integrations()
            .ingest_change_set(IngestRequest {
                project,
                tool: tool.clone(),
                instance: instance.map(|key| {
                    agentundo_core::integration::ToolInstanceKey::new(key).expect("instance key")
                }),
                attribution: attribution(),
                agent: Some(AgentIdentity::new(agent, AgentKind::Main).expect("identity")),
                session: SessionRef::new(session).expect("session"),
                parent_session: None,
                task_ref: None,
                at: Timestamp::from_millis(at).expect("time"),
                kind: OperationKind::Agent,
                instruction: None,
                external_ref: None,
                dedup_key: Some(format!("{tool_key}:{session}:{at}", tool_key = tool.key())),
                model: ModelContext::unknown()
                    .with_provider("acme")
                    .expect("provider")
                    .with_model(model)
                    .expect("model"),
                files: vec![change],
            })
            .expect("records");
        match outcome {
            agentundo_core::integration::IngestOutcome::Recorded { change_set } => change_set,
            other => panic!("expected a recorded change set, got {other:?}"),
        }
    }

    /// Builds the parent the desktop tree sends for a tool node: the tool key
    /// plus an explicit sentinel for every identity it cannot report.
    fn tool_level_sentinel_parent(tool: &str) -> HierarchyParent {
        HierarchyParent {
            level: Some(HierarchyLevel::Tools),
            tool: Some(tool.to_string()),
            agent_id: Some(-1),
            provider: Some(UNKNOWN.to_string()),
            model: Some(UNKNOWN.to_string()),
            router: Some(UNKNOWN.to_string()),
            ..HierarchyParent::default()
        }
    }

    /// Records a watcher-style revision with no identity of its own and links it
    /// to one tool through an annotation, so its facts row keeps the tool but
    /// NULL agent, provider, model and router.
    fn annotate_watcher_revision(
        storage: &Storage,
        project: ProjectId,
        tool: &ToolDescriptor,
        at: i64,
    ) -> agentundo_core::ChangeSetId {
        let tool_id = storage
            .integrations()
            .ensure_tool(tool, Timestamp::from_millis(at).expect("time"))
            .expect("tool");
        let changes = storage.changes();
        let session = changes
            .record_session(
                project,
                None,
                None,
                Timestamp::from_millis(at).expect("time"),
            )
            .expect("session");
        let operation = changes
            .record_operation(
                session,
                "agent",
                "agent",
                None,
                Timestamp::from_millis(at).expect("time"),
            )
            .expect("operation");
        let snapshots = storage.snapshots().expect("snapshots");
        let stored = snapshots.store_bytes(b"watched\n").expect("stores");
        let change = FileChange::from_states(
            "watched.rs",
            None,
            Some(FileState::new(stored.hash, stored.size, false)),
        )
        .expect("valid")
        .expect("changed");
        let change_set = agentundo_core::ChangeSet::new(
            project,
            session,
            operation,
            Timestamp::from_millis(at).expect("time"),
            vec![change],
        )
        .expect("change set");
        let id = changes.record_change_set(&change_set).expect("records");
        storage
            .integrations()
            .annotate_change_set(
                project,
                id,
                tool_id,
                None,
                None,
                None,
                &ModelContext::unknown(),
                Some("run-1"),
                &attribution(),
                Timestamp::from_millis(at).expect("time"),
            )
            .expect("annotates");
        id
    }

    /// Collects every change set id reachable below a tool-level parent.
    ///
    /// The walk descends with the identity a node reports; an unreported
    /// instance is passed as the explicit "no instance" scope so the walk cannot
    /// widen to another instance of the same agent.
    fn collect_tool_change_sets(
        hierarchy: &SqliteHierarchyRepository,
        project: ProjectId,
        parent: &HierarchyParent,
    ) -> Vec<i64> {
        let mut ids = Vec::new();
        let agents = hierarchy
            .children(project, parent, &HierarchyFilter::default(), 0, 200)
            .expect("agents");
        for agent in &agents.nodes {
            let models = hierarchy
                .children(
                    project,
                    &HierarchyParent {
                        level: Some(HierarchyLevel::Agents),
                        tool: agent.tool.clone(),
                        instance: Some(agent.instance.clone().unwrap_or_default()),
                        agent_id: agent.agent_id,
                        ..HierarchyParent::default()
                    },
                    &HierarchyFilter::default(),
                    0,
                    200,
                )
                .expect("models");
            for model in &models.nodes {
                let segments = hierarchy
                    .children(
                        project,
                        &HierarchyParent {
                            level: Some(HierarchyLevel::Models),
                            tool: model.tool.clone(),
                            instance: Some(model.instance.clone().unwrap_or_default()),
                            agent_id: model.agent_id,
                            provider: model.provider.clone(),
                            model: model.model.clone(),
                            router: model.router.clone(),
                            ..HierarchyParent::default()
                        },
                        &HierarchyFilter::default(),
                        0,
                        200,
                    )
                    .expect("segments");
                for segment in &segments.nodes {
                    let leaves = hierarchy
                        .children(
                            project,
                            &HierarchyParent {
                                level: Some(HierarchyLevel::Segments),
                                tool: segment.tool.clone(),
                                instance: Some(segment.instance.clone().unwrap_or_default()),
                                agent_id: segment.agent_id,
                                provider: segment.provider.clone(),
                                model: segment.model.clone(),
                                router: segment.router.clone(),
                                segment_id: segment.segment_id,
                            },
                            &HierarchyFilter::default(),
                            0,
                            200,
                        )
                        .expect("leaves");
                    ids.extend(leaves.nodes.iter().filter_map(|node| node.change_set_id));
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    #[test]
    fn tools_agents_models_and_leaves_are_aggregated_from_real_rows() {
        let (_temp, storage, project) = fixture();
        let opencode = descriptor("opencode", "OpenCode");
        let codex = descriptor("codex", "Codex");
        record(
            &storage,
            project,
            &opencode,
            "orchestrator",
            "deepseek",
            "s1",
            "a.rs",
            None,
            Some(b"one\n"),
            1_000,
        );
        record(
            &storage,
            project,
            &opencode,
            "rust-engineer",
            "gemini",
            "s2",
            "b.rs",
            None,
            Some(b"two\nthree\n"),
            2_000,
        );
        record(
            &storage,
            project,
            &codex,
            "main",
            "gpt",
            "s3",
            "a.rs",
            Some(b"one\n"),
            Some(b"one\ntwo\n"),
            3_000,
        );

        let hierarchy = storage.hierarchy();
        let tools = hierarchy
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("tools");
        assert_eq!(tools.total, 2);
        let names: Vec<_> = tools
            .nodes
            .iter()
            .map(|node| node.tool.as_deref())
            .collect();
        assert!(names.contains(&Some("opencode")));
        assert!(names.contains(&Some("codex")));
        let opencode_node = tools
            .nodes
            .iter()
            .find(|node| node.tool.as_deref() == Some("opencode"))
            .expect("opencode node");
        assert_eq!(opencode_node.change_set_count, 2);
        assert_eq!(opencode_node.session_count, 2);
        assert_eq!(opencode_node.file_count, 2);
        assert_eq!(opencode_node.insertions, 3);
        assert!(opencode_node.line_stats_complete);

        let agents = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Tools),
                    tool: Some("opencode".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("agents");
        assert_eq!(agents.nodes.len(), 2);
        let engineer = agents
            .nodes
            .iter()
            .find(|node| node.agent_name.as_deref() == Some("rust-engineer"))
            .expect("engineer");
        assert_eq!(engineer.change_set_count, 1);

        let models = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Agents),
                    tool: Some("opencode".to_string()),
                    agent_id: engineer.agent_id,
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("models");
        assert_eq!(models.nodes.len(), 1);
        assert_eq!(models.nodes[0].model.as_deref(), Some("gemini"));
        assert_eq!(models.nodes[0].provider.as_deref(), Some("acme"));

        let segments = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Models),
                    tool: Some("opencode".to_string()),
                    agent_id: engineer.agent_id,
                    provider: Some("acme".to_string()),
                    model: Some("gemini".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("segments");
        assert_eq!(segments.nodes.len(), 1);
        let segment = &segments.nodes[0];
        assert_eq!(segment.label, "Segment 1");

        let leaves = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Segments),
                    tool: Some("opencode".to_string()),
                    agent_id: engineer.agent_id,
                    provider: Some("acme".to_string()),
                    model: Some("gemini".to_string()),
                    segment_id: segment.segment_id,
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("leaves");
        assert_eq!(leaves.total, 1);
        assert_eq!(leaves.nodes[0].file_count, 1);
        assert_eq!(leaves.nodes[0].insertions, 2);
    }

    #[test]
    fn change_set_leaves_are_paginated_newest_first() {
        let (_temp, storage, project) = fixture();
        let tool = descriptor("opencode", "OpenCode");
        for index in 0..5 {
            record(
                &storage,
                project,
                &tool,
                "main",
                "deepseek",
                "s1",
                &format!("file{index}.rs"),
                None,
                Some(b"line\n"),
                1_000 + index,
            );
        }
        let leaves = storage
            .hierarchy()
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Segments),
                    tool: Some("opencode".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                2,
            )
            .expect("page");
        assert_eq!(leaves.total, 5);
        assert_eq!(leaves.nodes.len(), 2);
        // Newest first.
        assert!(leaves.nodes[0].first_at > leaves.nodes[1].first_at);
    }

    #[test]
    fn an_unknown_identity_is_grouped_under_unknown_not_a_real_tool() {
        let (_temp, storage, project) = fixture();
        let tool = descriptor("opencode", "OpenCode");
        record(
            &storage,
            project,
            &tool,
            "main",
            "deepseek",
            "s1",
            "a.rs",
            None,
            Some(b"x\n"),
            1_000,
        );
        storage
            .database()
            .with_connection(|connection| {
                connection.execute("UPDATE operations SET tool_id = NULL, agent_id = NULL, provider = NULL, model = NULL, execution_segment_id = NULL", [])?;
                Ok(())
            })
            .expect("clears attribution");
        let tools = storage
            .hierarchy()
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("tools");
        assert_eq!(tools.nodes.len(), 1);
        assert!(tools.nodes[0].unknown_attribution);
        assert_eq!(tools.nodes[0].label, "Unknown source");
    }

    #[test]
    fn recovery_scope_resolves_exact_identities_and_dedupes_annotations() {
        let (_temp, storage, project) = fixture();
        let tool = descriptor("opencode", "OpenCode");
        let attributed = record(
            &storage,
            project,
            &tool,
            "main",
            "deepseek",
            "s1",
            "a.rs",
            None,
            Some(b"one\n"),
            1_000,
        );

        // A watcher-style revision that carries no attribution of its own.
        let changes = storage.changes();
        let session = changes
            .record_session(
                project,
                None,
                None,
                Timestamp::from_millis(2_000).expect("time"),
            )
            .expect("session");
        let operation = changes
            .record_operation(
                session,
                "agent",
                "agent",
                None,
                Timestamp::from_millis(2_000).expect("time"),
            )
            .expect("operation");
        let snapshots = storage.snapshots().expect("snapshots");
        let stored = snapshots.store_bytes(b"two\n").expect("stores");
        let change = FileChange::from_states(
            "b.rs",
            None,
            Some(FileState::new(stored.hash, stored.size, false)),
        )
        .expect("valid")
        .expect("changed");
        let watcher_set = agentundo_core::ChangeSet::new(
            project,
            session,
            operation,
            Timestamp::from_millis(2_000).expect("time"),
            vec![change],
        )
        .expect("change set");
        let watcher_id = changes.record_change_set(&watcher_set).expect("records");

        let tool_id: i64 = storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT id FROM tools WHERE key = 'opencode'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .expect("tool id");
        storage
            .integrations()
            .annotate_change_set(
                project,
                watcher_id,
                agentundo_core::ToolId::new(tool_id).expect("tool id"),
                None,
                None,
                None,
                &ModelContext::unknown(),
                Some("run-1"),
                &attribution(),
                Timestamp::from_millis(2_000).expect("time"),
            )
            .expect("annotates");

        // Exactly one change set per revision: the annotation links the
        // watcher record instead of adding a second one.
        let total: i64 = storage
            .database()
            .with_connection(|connection| {
                Ok(connection
                    .query_row("SELECT COUNT(*) FROM change_sets", [], |row| row.get(0))?)
            })
            .expect("count");
        assert_eq!(total, 2);

        let scoped = changes
            .change_sets_for_scope(
                project,
                &ScopeQuery {
                    tool: Some("opencode".to_string()),
                    ..ScopeQuery::default()
                },
                100,
            )
            .expect("scope");
        assert_eq!(scoped.len(), 2);
        let ids: Vec<i64> = scoped
            .iter()
            .filter_map(|set| set.id())
            .map(|id| id.get())
            .collect();
        assert!(ids.contains(&attributed.get()));
        assert!(ids.contains(&watcher_id.get()));

        let only_attributed = changes
            .change_sets_for_scope(
                project,
                &ScopeQuery {
                    tool: Some("opencode".to_string()),
                    change_set: Some(attributed.get()),
                    ..ScopeQuery::default()
                },
                100,
            )
            .expect("scope");
        assert_eq!(only_attributed.len(), 1);

        let other_tool = changes
            .change_sets_for_scope(
                project,
                &ScopeQuery {
                    tool: Some("codex".to_string()),
                    ..ScopeQuery::default()
                },
                100,
            )
            .expect("scope");
        assert!(other_tool.is_empty());
    }

    #[test]
    fn unknown_marker_is_not_a_real_label() {
        assert_eq!(UNKNOWN, "unknown");
    }

    #[test]
    fn a_leaf_level_has_no_children() {
        assert!(next_level(Some(HierarchyLevel::ChangeSets)).is_err());
        assert_eq!(next_level(None).expect("tools"), HierarchyLevel::Tools);
        assert_eq!(
            next_level(Some(HierarchyLevel::Segments)).expect("leaves"),
            HierarchyLevel::ChangeSets
        );
    }

    #[test]
    fn a_reversed_date_filter_is_refused() {
        let filter = HierarchyFilter {
            from_ms: Some(20),
            to_ms: Some(10),
            ..HierarchyFilter::default()
        };
        assert!(validate_filter(&filter).is_err());
    }

    /// The derived facts table must agree with the live tables for every level.
    /// The reference aggregate below reads the live tables through the same
    /// attribution rule recovery uses, so a trigger that missed a write path or
    /// a backfill that misread a row shows up here as a mismatch.
    #[test]
    fn facts_read_model_agrees_with_the_live_tables() {
        let (_temp, storage, project) = fixture();
        let opencode = descriptor("opencode", "OpenCode");
        let codex = descriptor("codex", "Codex");
        record_in(
            &storage,
            project,
            &opencode,
            Some("window-1"),
            "main",
            "deepseek",
            "s1",
            "a.rs",
            None,
            Some(b"one\n"),
            1_000,
        );
        record_in(
            &storage,
            project,
            &opencode,
            Some("window-2"),
            "main",
            "deepseek",
            "s2",
            "b.rs",
            Some(b"one\n"),
            Some(b"one\ntwo\n"),
            2_000,
        );
        record(
            &storage,
            project,
            &codex,
            "main",
            "gpt",
            "s3",
            "c.rs",
            None,
            Some(b"x\n"),
            3_000,
        );

        // A watcher revision that carries no attribution of its own and no line
        // statistics; the annotation adds only the tool.
        let changes = storage.changes();
        let session = changes
            .record_session(
                project,
                None,
                None,
                Timestamp::from_millis(4_000).expect("time"),
            )
            .expect("session");
        let operation = changes
            .record_operation(
                session,
                "agent",
                "agent",
                None,
                Timestamp::from_millis(4_000).expect("time"),
            )
            .expect("operation");
        let snapshots = storage.snapshots().expect("snapshots");
        let stored = snapshots.store_bytes(b"watched\n").expect("stores");
        let change = FileChange::from_states(
            "d.rs",
            None,
            Some(FileState::new(stored.hash, stored.size, false)),
        )
        .expect("valid")
        .expect("changed");
        let watcher_set = agentundo_core::ChangeSet::new(
            project,
            session,
            operation,
            Timestamp::from_millis(4_000).expect("time"),
            vec![change],
        )
        .expect("change set");
        let watcher_id = changes.record_change_set(&watcher_set).expect("records");
        let tool_id: i64 = storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT id FROM tools WHERE key = 'opencode'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .expect("tool id");
        storage
            .integrations()
            .annotate_change_set(
                project,
                watcher_id,
                agentundo_core::ToolId::new(tool_id).expect("tool id"),
                None,
                None,
                None,
                &ModelContext::unknown(),
                Some("run-1"),
                &attribution(),
                Timestamp::from_millis(4_000).expect("time"),
            )
            .expect("annotates");

        // Reference aggregation over the live tables, keyed by tool key.
        type Totals = (i64, i64, i64, i64, bool);
        let reference: BTreeMap<String, Totals> = storage
            .database()
            .with_connection(|connection| {
                let sql = format!(
                    "{} SELECT COALESCE(tool_key, '{UNKNOWN}'),
                            COUNT(DISTINCT attributed.change_set_id),
                            COUNT(fc.id),
                            SUM(COALESCE(fc.insertions, 0)),
                            SUM(COALESCE(fc.deletions, 0)),
                            SUM(CASE WHEN fc.insertions IS NULL THEN 1 ELSE 0 END)
                     FROM attributed
                     LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
                     GROUP BY tool_key",
                    attributed_cte()
                );
                let mut statement = connection.prepare(&sql)?;
                let rows = statement.query_map([project.get()], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        (
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, i64>(4)?,
                            row.get::<_, i64>(5)? == 0,
                        ),
                    ))
                })?;
                let mut map = BTreeMap::new();
                for row in rows {
                    let (key, totals) = row?;
                    map.insert(key, totals);
                }
                Ok(map)
            })
            .expect("reference");

        let tools = storage
            .hierarchy()
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("tools");
        let derived: BTreeMap<String, Totals> = tools
            .nodes
            .iter()
            .map(|node| {
                (
                    node.tool.clone().unwrap_or_else(|| UNKNOWN.to_string()),
                    (
                        node.change_set_count as i64,
                        node.file_count as i64,
                        node.insertions as i64,
                        node.deletions as i64,
                        node.line_stats_complete,
                    ),
                )
            })
            .collect();
        assert_eq!(derived, reference);
        // The unknown line statistics of the watcher revision are reported as
        // incomplete instead of being counted as zero.
        assert!(!derived["opencode"].4);
        assert_eq!(derived["opencode"].0, 3);

        // The agent level splits the two instances of the same tool, because the
        // instance is part of an agent's identity.
        let agents = storage
            .hierarchy()
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Tools),
                    tool: Some("opencode".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("agents");
        let instances: Vec<_> = agents
            .nodes
            .iter()
            .map(|node| node.instance.clone())
            .collect();
        assert_eq!(
            instances,
            vec![
                None,
                Some("window-2".to_string()),
                Some("window-1".to_string())
            ],
            "agents are ordered newest first and an absent instance stays separate"
        );

        // A scope restricted to one instance never leaks the other one.
        let scoped = storage
            .hierarchy()
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Tools),
                    tool: Some("opencode".to_string()),
                    instance: Some("window-1".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("scoped agents");
        assert_eq!(scoped.nodes.len(), 1);
        assert_eq!(scoped.nodes[0].instance.as_deref(), Some("window-1"));
        assert_eq!(scoped.nodes[0].change_set_count, 1);

        // Every change set has exactly one facts row, and none is orphaned.
        let (facts, orphans): (i64, i64) = storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT (SELECT COUNT(*) FROM change_set_facts),
                            (SELECT COUNT(*) FROM change_sets cs
                              WHERE NOT EXISTS (SELECT 1 FROM change_set_facts f
                                                 WHERE f.change_set_id = cs.id))",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })
            .expect("facts count");
        assert_eq!(facts, 4);
        assert_eq!(orphans, 0);
    }

    /// Filters must narrow on stored values only: a path match finds the change
    /// sets that touch the path, an agent name match finds that agent, and a
    /// date range is inclusive on both ends.
    #[test]
    fn filters_narrow_on_recorded_values() {
        let (_temp, storage, project) = fixture();
        let opencode = descriptor("opencode", "OpenCode");
        let codex = descriptor("codex", "Codex");
        record(
            &storage,
            project,
            &opencode,
            "main",
            "deepseek",
            "s1",
            "src/alpha.rs",
            None,
            Some(b"one\n"),
            1_000,
        );
        record(
            &storage,
            project,
            &opencode,
            "rust-engineer",
            "gemini",
            "s2",
            "src/beta.rs",
            None,
            Some(b"two\n"),
            2_000,
        );
        record(
            &storage,
            project,
            &codex,
            "main",
            "gpt",
            "s3",
            "docs/readme.md",
            None,
            Some(b"three\n"),
            3_000,
        );
        let hierarchy = storage.hierarchy();

        let by_path = hierarchy
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter {
                    search: Some("alpha.rs".to_string()),
                    ..HierarchyFilter::default()
                },
                0,
                50,
            )
            .expect("path search");
        assert_eq!(by_path.nodes.len(), 1);
        assert_eq!(by_path.nodes[0].tool.as_deref(), Some("opencode"));
        assert_eq!(by_path.nodes[0].change_set_count, 1);

        // The tool label is part of the identity search on an aggregate level.
        let by_tool = hierarchy
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter {
                    search: Some("codex".to_string()),
                    ..HierarchyFilter::default()
                },
                0,
                50,
            )
            .expect("tool search");
        assert_eq!(by_tool.nodes.len(), 1);
        assert_eq!(by_tool.nodes[0].tool.as_deref(), Some("codex"));

        let by_agent = hierarchy
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter {
                    agent: Some("rust-engineer".to_string()),
                    ..HierarchyFilter::default()
                },
                0,
                50,
            )
            .expect("agent filter");
        assert_eq!(by_agent.nodes.len(), 1);
        assert_eq!(by_agent.nodes[0].change_set_count, 1);

        // An inclusive range selects the change set recorded exactly on the
        // boundary, and nothing outside it.
        let by_date = hierarchy
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter {
                    from_ms: Some(2_000),
                    to_ms: Some(3_000),
                    ..HierarchyFilter::default()
                },
                0,
                50,
            )
            .expect("date filter");
        assert_eq!(by_date.nodes.len(), 2);

        // A search that matches nothing returns no node instead of the whole
        // history: a failed filter is never widened silently.
        let empty = hierarchy
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter {
                    search: Some("does-not-exist".to_string()),
                    ..HierarchyFilter::default()
                },
                0,
                50,
            )
            .expect("empty search");
        assert!(empty.nodes.is_empty());
    }

    /// A change set whose undo kept a conflicted file is not fully undone. The
    /// tree must keep it undoable and flag it, otherwise the screen claims a
    /// file was restored while its content is still the agent's.
    #[test]
    fn an_undo_that_left_a_conflicted_file_is_not_reported_as_complete() {
        let (_temp, storage, project) = fixture();
        let opencode = descriptor("opencode", "OpenCode");
        let change_set = record(
            &storage,
            project,
            &opencode,
            "main",
            "deepseek",
            "s1",
            "a.rs",
            None,
            Some(b"one\n"),
            1_000,
        );

        let journal = storage.recovery_journal();
        let operation = journal
            .create_operation_with_actions(
                NewRecoveryOperation {
                    project_id: project,
                    kind: RecoveryOperationKind::Undo,
                    scope_json: "{\"file\":\"a.rs\"}".to_string(),
                    fingerprint: "sha256:test".to_string(),
                    target_change_set_id: Some(change_set),
                    redo_of: None,
                },
                &[
                    NewFileAction {
                        path: "a.rs".to_string(),
                        action: RecoveryFileActionKind::Restore,
                        expected_current_hash: None,
                        target_hash: None,
                    },
                    NewFileAction {
                        path: "b.rs".to_string(),
                        action: RecoveryFileActionKind::Restore,
                        expected_current_hash: None,
                        target_hash: None,
                    },
                ],
            )
            .expect("operation");
        journal
            .mark_file_action_status(operation, "a.rs", RecoveryFileActionStatus::Applied, None)
            .expect("applied");
        journal
            .mark_file_action_status(
                operation,
                "b.rs",
                RecoveryFileActionStatus::Conflict,
                Some("b.rs: current content kept; file skipped"),
            )
            .expect("conflict");
        journal
            .mark_status(operation, RecoveryOperationStatus::Applied, None)
            .expect("status");

        let hierarchy = storage.hierarchy();
        let tools = hierarchy
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("tools");
        drop(tools);
        let agents = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Tools),
                    tool: Some("opencode".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("agents");
        let agent_id = agents.nodes.first().and_then(|node| node.agent_id);
        let models = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Agents),
                    tool: Some("opencode".to_string()),
                    agent_id,
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("models");
        let segments = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Models),
                    tool: Some("opencode".to_string()),
                    agent_id,
                    provider: models.nodes[0].provider.clone(),
                    model: models.nodes[0].model.clone(),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("segments");
        let leaf = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Segments),
                    tool: Some("opencode".to_string()),
                    agent_id,
                    provider: models.nodes[0].provider.clone(),
                    model: models.nodes[0].model.clone(),
                    segment_id: segments.nodes[0].segment_id,
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("leaves");
        let node = leaf
            .nodes
            .iter()
            .find(|node| node.change_set_id == Some(change_set.get()))
            .expect("the change set");
        assert!(node.partially_undone, "a kept file makes the undo partial");
        assert!(node.undoable, "the change set stays undoable");
        assert!(node.redoable, "the applied part stays redoable");
    }

    /// The reported defect: a tool node whose facts carry a real provider and
    /// model returned zero children because the identity sentinels the tree
    /// sends for a tool-level parent became `IS NULL` clauses. A tool-level
    /// parent must ignore identity, so the sentinel request and the bare request
    /// return the same agents.
    #[test]
    fn tool_level_children_ignore_identity_sentinels() {
        let (_temp, storage, project) = fixture();
        let opencode = descriptor("opencode", "OpenCode");
        record(
            &storage,
            project,
            &opencode,
            "orchestrator",
            "deepseek",
            "s1",
            "a.rs",
            None,
            Some(b"one\n"),
            1_000,
        );
        record(
            &storage,
            project,
            &opencode,
            "rust-engineer",
            "gemini",
            "s2",
            "b.rs",
            None,
            Some(b"two\n"),
            2_000,
        );

        let hierarchy = storage.hierarchy();
        let bare = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Tools),
                    tool: Some("opencode".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("agents without sentinels");
        let sentinel = hierarchy
            .children(
                project,
                &tool_level_sentinel_parent("opencode"),
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("agents with sentinels");

        assert!(
            !sentinel.nodes.is_empty(),
            "a tool node with real identities must keep its children"
        );
        assert_eq!(sentinel.total, bare.total);
        assert_eq!(sentinel.nodes, bare.nodes);
        let mut names: Vec<_> = sentinel
            .nodes
            .iter()
            .filter_map(|node| node.agent_name.clone())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["orchestrator".to_string(), "rust-engineer".to_string()]
        );
    }

    /// The watcher tool records no identity at all. Its tool-level children were
    /// already visible through the sentinels, and the guard must not change
    /// that: the same unreported agent is returned with and without them.
    #[test]
    fn tool_level_children_keep_watcher_rows_without_identity() {
        let (_temp, storage, project) = fixture();
        let watcher = descriptor("watcher", "Filesystem watcher");
        let change_set = annotate_watcher_revision(&storage, project, &watcher, 1_000);

        let hierarchy = storage.hierarchy();
        let bare = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Tools),
                    tool: Some("watcher".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("agents without sentinels");
        let sentinel = hierarchy
            .children(
                project,
                &tool_level_sentinel_parent("watcher"),
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("agents with sentinels");

        assert_eq!(sentinel.nodes, bare.nodes);
        assert_eq!(sentinel.nodes.len(), 1);
        assert_eq!(sentinel.nodes[0].agent_id, None);
        assert_eq!(sentinel.nodes[0].change_set_count, 1);

        // The change set stays reachable below the tool node.
        let leaves = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Segments),
                    tool: Some("watcher".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("leaves");
        assert_eq!(leaves.nodes.len(), 1);
        assert_eq!(leaves.nodes[0].change_set_id, Some(change_set.get()));
    }

    /// The guard is scoped to tool-level parents only. An agent-level parent
    /// still turns every sentinel into the exact identity it names, so the
    /// selection below the tool level never widens.
    #[test]
    fn lower_level_identity_scope_still_applies_sentinels() {
        let (_temp, storage, project) = fixture();
        let opencode = descriptor("opencode", "OpenCode");
        record(
            &storage,
            project,
            &opencode,
            "rust-engineer",
            "gemini",
            "s1",
            "a.rs",
            None,
            Some(b"one\n"),
            1_000,
        );
        let watcher = annotate_watcher_revision(&storage, project, &opencode, 2_000);

        let hierarchy = storage.hierarchy();
        let agents = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Tools),
                    tool: Some("opencode".to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("agents");
        assert_eq!(agents.nodes.len(), 2, "one known and one unreported agent");
        let engineer = agents
            .nodes
            .iter()
            .find(|node| node.agent_name.as_deref() == Some("rust-engineer"))
            .expect("engineer");

        // The sentinels name the unreported agent, provider, model and router,
        // so exactly the watcher revision is selected.
        let unknown = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Agents),
                    tool: Some("opencode".to_string()),
                    agent_id: Some(-1),
                    provider: Some(UNKNOWN.to_string()),
                    model: Some(UNKNOWN.to_string()),
                    router: Some(UNKNOWN.to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("unreported models");
        assert_eq!(unknown.nodes.len(), 1);
        assert_eq!(unknown.nodes[0].agent_id, None);
        assert_eq!(unknown.nodes[0].provider, None);
        assert_eq!(unknown.nodes[0].model, None);
        assert_eq!(unknown.nodes[0].router, None);
        assert_eq!(unknown.nodes[0].change_set_count, 1);

        // Under the known agent the same sentinels match nothing: a real
        // identity is never widened to an unreported scope.
        let hidden = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Agents),
                    tool: Some("opencode".to_string()),
                    agent_id: engineer.agent_id,
                    provider: Some(UNKNOWN.to_string()),
                    model: Some(UNKNOWN.to_string()),
                    router: Some(UNKNOWN.to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("hidden models");
        assert!(hidden.nodes.is_empty());

        let leaves = hierarchy
            .children(
                project,
                &HierarchyParent {
                    level: Some(HierarchyLevel::Segments),
                    tool: Some("opencode".to_string()),
                    agent_id: Some(-1),
                    provider: Some(UNKNOWN.to_string()),
                    model: Some(UNKNOWN.to_string()),
                    router: Some(UNKNOWN.to_string()),
                    ..HierarchyParent::default()
                },
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("unreported leaves");
        assert_eq!(leaves.nodes.len(), 1);
        assert_eq!(leaves.nodes[0].change_set_id, Some(watcher.get()));
    }

    /// Undo and redo resolve a tool node to its whole tool scope. Ignoring the
    /// identity sentinels must neither widen that scope to another tool nor drop
    /// a change set: the covered set is identical with and without them and
    /// equals the tool node's own count.
    #[test]
    fn tool_level_selection_scope_is_unchanged_by_identity_sentinels() {
        let (_temp, storage, project) = fixture();
        let opencode = descriptor("opencode", "OpenCode");
        let codex = descriptor("codex", "Codex");
        let first = record(
            &storage,
            project,
            &opencode,
            "orchestrator",
            "deepseek",
            "s1",
            "a.rs",
            None,
            Some(b"one\n"),
            1_000,
        );
        let second = record(
            &storage,
            project,
            &opencode,
            "rust-engineer",
            "gemini",
            "s2",
            "b.rs",
            None,
            Some(b"two\n"),
            2_000,
        );
        let third = record(
            &storage,
            project,
            &opencode,
            "rust-engineer",
            "gemini",
            "s3",
            "c.rs",
            None,
            Some(b"three\n"),
            3_000,
        );
        let other = record(
            &storage,
            project,
            &codex,
            "main",
            "gpt",
            "s4",
            "d.rs",
            None,
            Some(b"four\n"),
            4_000,
        );

        let hierarchy = storage.hierarchy();
        let tools = hierarchy
            .children(
                project,
                &HierarchyParent::default(),
                &HierarchyFilter::default(),
                0,
                50,
            )
            .expect("tools");
        let opencode_node = tools
            .nodes
            .iter()
            .find(|node| node.tool.as_deref() == Some("opencode"))
            .expect("opencode node");

        let bare = HierarchyParent {
            level: Some(HierarchyLevel::Tools),
            tool: Some("opencode".to_string()),
            ..HierarchyParent::default()
        };
        let bare_ids = collect_tool_change_sets(&hierarchy, project, &bare);
        let sentinel_ids =
            collect_tool_change_sets(&hierarchy, project, &tool_level_sentinel_parent("opencode"));

        assert_eq!(
            sentinel_ids, bare_ids,
            "identity sentinels must not change the tool selection scope"
        );
        assert_eq!(bare_ids.len() as u64, opencode_node.change_set_count);
        let mut expected = vec![first.get(), second.get(), third.get()];
        expected.sort_unstable();
        assert_eq!(bare_ids, expected);
        assert!(
            !bare_ids.contains(&other.get()),
            "a tool node never covers another tool"
        );
    }
}
