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
    /// `parent` is ignored for the tool level. `offset` and `limit` paginate
    /// change set leaves; an aggregate level is small enough to return whole,
    /// and `limit` still bounds it. No query loads descendants eagerly.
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
            let mut query = Query::new(project, parent, filter);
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
        query: &mut Query,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        let filter = query.filter_sql(true);
        let sql = format!(
            "{} SELECT COALESCE(tool_key, '{UNKNOWN}') AS group_key,
                    COALESCE(tool_display, 'Unknown source') AS label,
                    tool_key, tool_display,
                    COUNT(DISTINCT attributed.session_id), COUNT(DISTINCT attributed.segment_id),
                    COUNT(DISTINCT attributed.operation_id),
                    COUNT(DISTINCT attributed.change_set_id),
                    COUNT(fc.id), SUM(COALESCE(fc.insertions, 0)),
                    SUM(COALESCE(fc.deletions, 0)),
                    SUM(CASE WHEN fc.insertions IS NULL THEN 1 ELSE 0 END),
                    MIN(attributed.created_at), MAX(attributed.created_at)
             FROM attributed
             LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
             {filter}
             GROUP BY tool_key, tool_display
             ORDER BY MAX(attributed.created_at) DESC, group_key ASC
             LIMIT ? OFFSET ?",
            attributed_cte()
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
        query: &mut Query,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        let filter = query.filter_sql(false);
        let sql = format!(
            "{} SELECT COALESCE(agent_id, -1) AS group_key,
                    COALESCE(agent_name, 'Unknown agent') AS label,
                    tool_key, tool_display, instance_key,
                    agent_id, agent_name, agent_kind, parent_agent_id,
                    COUNT(DISTINCT attributed.session_id), COUNT(DISTINCT attributed.segment_id),
                    COUNT(DISTINCT attributed.operation_id),
                    COUNT(DISTINCT attributed.change_set_id),
                    COUNT(fc.id), SUM(COALESCE(fc.insertions, 0)),
                    SUM(COALESCE(fc.deletions, 0)),
                    SUM(CASE WHEN fc.insertions IS NULL THEN 1 ELSE 0 END),
                    MIN(attributed.created_at), MAX(attributed.created_at)
             FROM attributed
             LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
             {filter}
             GROUP BY tool_key, instance_key, agent_id, agent_name, agent_kind, parent_agent_id
             ORDER BY MAX(attributed.created_at) DESC, agent_name ASC
             LIMIT ? OFFSET ?",
            attributed_cte()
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
        query: &mut Query,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        let filter = query.filter_sql(false);
        let sql = format!(
            "{} SELECT COALESCE(provider, '-') || '|' || COALESCE(model, '-') || '|' ||
                    COALESCE(router, '-') AS group_key,
                    COALESCE(model, 'Unknown model') AS label,
                    tool_key, tool_display, instance_key,
                    agent_id, agent_name, agent_kind, parent_agent_id,
                    provider, model, router,
                    COUNT(DISTINCT attributed.session_id), COUNT(DISTINCT attributed.segment_id),
                    COUNT(DISTINCT attributed.operation_id),
                    COUNT(DISTINCT attributed.change_set_id),
                    COUNT(fc.id), SUM(COALESCE(fc.insertions, 0)),
                    SUM(COALESCE(fc.deletions, 0)),
                    SUM(CASE WHEN fc.insertions IS NULL THEN 1 ELSE 0 END),
                    MIN(attributed.created_at), MAX(attributed.created_at)
             FROM attributed
             LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
             {filter}
             GROUP BY tool_key, agent_id, provider, model, router
             ORDER BY MAX(attributed.created_at) DESC, label ASC
             LIMIT ? OFFSET ?",
            attributed_cte()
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
        query: &mut Query,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        let filter = query.filter_sql(false);
        let sql = format!(
            "{} SELECT COALESCE(attributed.segment_id, -1) AS group_key,
                    CASE
                        WHEN attributed.segment_id IS NULL THEN 'No execution segment'
                        ELSE 'Segment ' || COALESCE(es.ordinal, 0)
                    END AS label,
                    tool_key, tool_display, instance_key,
                    attributed.agent_id, agent_name, agent_kind, parent_agent_id,
                    attributed.provider, attributed.model, attributed.router,
                    attributed.segment_id, es.ordinal,
                    attributed.session_id, attributed.task_ref,
                    COUNT(DISTINCT attributed.session_id),
                    COUNT(DISTINCT attributed.segment_id),
                    COUNT(DISTINCT attributed.operation_id),
                    COUNT(DISTINCT attributed.change_set_id),
                    COUNT(fc.id), SUM(COALESCE(fc.insertions, 0)),
                    SUM(COALESCE(fc.deletions, 0)),
                    SUM(CASE WHEN fc.insertions IS NULL THEN 1 ELSE 0 END),
                    MIN(attributed.created_at), MAX(attributed.created_at)
             FROM attributed
             LEFT JOIN execution_segments es ON es.id = attributed.segment_id
             LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
             {filter}
             GROUP BY attributed.segment_id, es.ordinal, attributed.session_id, attributed.task_ref
             ORDER BY MAX(attributed.created_at) DESC, group_key DESC
             LIMIT ? OFFSET ?",
            attributed_cte()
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
        query: &mut Query,
        offset: usize,
        limit: usize,
    ) -> StorageResult<HierarchyPage> {
        let filter = query.filter_sql(false);
        let total: u64 = {
            let count_sql = format!(
                "{} SELECT COUNT(DISTINCT attributed.change_set_id) FROM attributed {filter}",
                attributed_cte()
            );
            connection.query_row(
                &count_sql,
                rusqlite::params_from_iter(query.values.iter()),
                |row| row.get::<_, i64>(0),
            )? as u64
        };
        let sql = format!(
            "{} SELECT attributed.change_set_id AS group_key,
                    'Change set ' || attributed.change_set_id AS label,
                    tool_key, tool_display, instance_key,
                    agent_id, agent_name, agent_kind, parent_agent_id,
                    provider, model, router, segment_id, NULL AS ordinal,
                    session_id, task_ref, attributed.change_set_id,
                    COUNT(DISTINCT session_id), COUNT(DISTINCT segment_id),
                    COUNT(DISTINCT operation_id), COUNT(DISTINCT attributed.change_set_id),
                    COUNT(fc.id), SUM(COALESCE(fc.insertions, 0)),
                    SUM(COALESCE(fc.deletions, 0)),
                    SUM(CASE WHEN fc.insertions IS NULL THEN 1 ELSE 0 END),
                    MIN(attributed.created_at), MAX(attributed.created_at),
                    COALESCE(undone.redo_of, 0), COALESCE(undone.applied, 0),
                    COALESCE(undone.partial, 0)
             FROM attributed
             LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
             LEFT JOIN (SELECT target_change_set_id, COUNT(*) AS redo_of, 1 AS applied,
                               MAX(partial) AS partial
                        FROM recovery_operations
                        WHERE kind = 'undo' AND status = 'applied'
                          AND target_change_set_id IS NOT NULL
                        GROUP BY target_change_set_id) undone
                    ON undone.target_change_set_id = attributed.change_set_id
             {filter}
             GROUP BY attributed.change_set_id, tool_key, tool_display, instance_key,
                      agent_id, agent_name, agent_kind, parent_agent_id,
                      provider, model, router, segment_id, session_id, task_ref
             ORDER BY MAX(attributed.created_at) DESC, attributed.change_set_id DESC
             LIMIT ? OFFSET ?",
            attributed_cte()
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
struct Query {
    values: Vec<Value>,
    scope_sql: String,
    filter: HierarchyFilter,
}

impl Query {
    fn new(project: ProjectId, parent: &HierarchyParent, filter: &HierarchyFilter) -> Self {
        let mut values = vec![Value::Integer(project.get())];
        let mut clauses = Vec::new();

        if let Some(tool) = &parent.tool {
            if tool == UNKNOWN {
                clauses.push("attributed.tool_key IS NULL".to_string());
            } else {
                clauses.push("attributed.tool_key = ?".to_string());
                values.push(Value::Text(tool.clone()));
            }
        }
        if let Some(instance) = &parent.instance {
            if instance.is_empty() {
                clauses.push(
                    "(attributed.instance_key IS NULL OR attributed.instance_key = '')".to_string(),
                );
            } else {
                clauses.push("attributed.instance_key = ?".to_string());
                values.push(Value::Text(instance.clone()));
            }
        }
        if let Some(agent_id) = parent.agent_id {
            if agent_id < 0 {
                clauses.push("attributed.agent_id IS NULL".to_string());
            } else {
                clauses.push("attributed.agent_id = ?".to_string());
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
                    clauses.push(format!("attributed.{column} IS NULL"));
                } else {
                    clauses.push(format!("attributed.{column} = ?"));
                    values.push(Value::Text(value.clone()));
                }
            }
        }
        if let Some(segment_id) = parent.segment_id {
            clauses.push("attributed.segment_id = ?".to_string());
            values.push(Value::Integer(segment_id));
        }

        let scope_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        Self {
            values,
            scope_sql,
            filter: filter.clone(),
        }
    }

    /// Builds the filter fragment. `include_identity_search` adds the tool,
    /// agent and model labels to the text match; a leaf level already returns
    /// the file paths whose match is the useful part.
    fn filter_sql(&mut self, include_identity_search: bool) -> String {
        let mut clauses = Vec::new();
        if !self.scope_sql.is_empty() {
            clauses.push(self.scope_sql.trim_start_matches(" WHERE ").to_string());
        }
        if let Some(tool) = &self.filter.tool {
            if tool == UNKNOWN {
                clauses.push("attributed.tool_key IS NULL".to_string());
            } else {
                clauses.push("attributed.tool_key = ?".to_string());
                self.values.push(Value::Text(tool.clone()));
            }
        }
        if let Some(agent) = &self.filter.agent {
            if agent == UNKNOWN {
                clauses.push("attributed.agent_name IS NULL".to_string());
            } else {
                clauses.push("attributed.agent_name = ?".to_string());
                self.values.push(Value::Text(agent.clone()));
            }
        }
        if let Some(provider) = &self.filter.provider {
            if provider == UNKNOWN {
                clauses.push("attributed.provider IS NULL".to_string());
            } else {
                clauses.push("attributed.provider = ?".to_string());
                self.values.push(Value::Text(provider.clone()));
            }
        }
        if let Some(model) = &self.filter.model {
            if model == UNKNOWN {
                clauses.push("attributed.model IS NULL".to_string());
            } else {
                clauses.push("attributed.model = ?".to_string());
                self.values.push(Value::Text(model.clone()));
            }
        }
        if let Some(router) = &self.filter.router {
            if router == UNKNOWN {
                clauses.push("attributed.router IS NULL".to_string());
            } else {
                clauses.push("attributed.router = ?".to_string());
                self.values.push(Value::Text(router.clone()));
            }
        }
        if let Some(from) = self.filter.from_ms {
            clauses.push("attributed.created_at >= ?".to_string());
            self.values.push(Value::Integer(from));
        }
        if let Some(to) = self.filter.to_ms {
            clauses.push("attributed.created_at <= ?".to_string());
            self.values.push(Value::Integer(to));
        }
        if let Some(search) = &self.filter.search {
            let pattern = format!("%{}%", search.trim());
            let mut parts = vec!["EXISTS (SELECT 1 FROM file_changes sx \
                 WHERE sx.change_set_id = attributed.change_set_id AND sx.path LIKE ?)"
                .to_string()];
            self.values.push(Value::Text(pattern.clone()));
            if include_identity_search {
                parts.push("COALESCE(tool_display, '') LIKE ?".to_string());
                self.values.push(Value::Text(pattern.clone()));
                parts.push("COALESCE(agent_name, '') LIKE ?".to_string());
                self.values.push(Value::Text(pattern.clone()));
                parts.push("COALESCE(model, '') LIKE ?".to_string());
                self.values.push(Value::Text(pattern));
            }
            clauses.push(format!("({})", parts.join(" OR ")));
        }
        if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        }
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
        undoable: applied == 0 || partial > 0,
        redoable: applied > 0 && redo_of > 0,
        partially_undone: partial > 0,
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
    use crate::storage::Storage;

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
                instance: None,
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
}
