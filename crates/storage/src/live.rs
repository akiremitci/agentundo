// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: live.rs
// Author: Ahmet Kiremitci
// Description: Aggregated live monitoring queries over recorded change history

//! Live monitoring queries.
//!
//! The Live Monitoring screen needs a bounded snapshot, not the whole journal.
//! Every aggregate here is computed inside one time window for one project, and
//! the desktop layer merges the per-project results. That keeps a large history
//! from being loaded into the window at once and keeps the same query shape for
//! a single project and for the all-projects view.
//!
//! ## What these queries may and may not claim
//!
//! All values come from recorded facts: change sets, file statistics, execution
//! segments, adapter status and the recovery journal. Nothing is inferred from a
//! process name or the time of a file change:
//!
//! - an agent is *active* only when an adapter reported an active run state and
//!   the session is still open; a reported state older than the active window is
//!   shown as "last observed", never as active;
//! - a model switch exists only when two consecutive execution segments of one
//!   session and agent recorded different models;
//! - token usage is reported only when a segment recorded a non-zero usage.
//!
//! Line statistics stay incomplete when a file change was stored without them;
//! `incomplete_line_stats` is reported instead of an estimated number.

use std::collections::BTreeMap;

use agentundo_core::{ProjectId, Timestamp};
use rusqlite::Row;

use crate::database::Database;
use crate::error::StorageResult;
use crate::hierarchy::attributed_cte;

/// Default number of recent facts returned for the event stream.
pub const DEFAULT_FACT_LIMIT: usize = 200;

/// Hard upper bound of the recent fact query.
pub const MAX_FACT_LIMIT: usize = 500;

/// One time window, in Unix milliseconds, inclusive on both ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveWindow {
    /// Inclusive lower bound.
    pub from_ms: i64,
    /// Inclusive upper bound.
    pub to_ms: i64,
}

impl LiveWindow {
    /// Returns whether a timestamp falls inside the window.
    pub fn contains(&self, at_ms: i64) -> bool {
        at_ms >= self.from_ms && at_ms <= self.to_ms
    }
}

/// Identity narrowing applied consistently to every live aggregate.
///
/// The literal `unknown` selects records where the identity was never
/// reported; it is a real group, not "any value". A `None` field means the
/// filter does not narrow that identity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveFilter {
    /// Effective tool key.
    pub tool: Option<String>,
    /// Effective tool instance key; an empty string means "no instance".
    pub instance: Option<String>,
    /// Effective agent identifier; a negative id selects unreported agents.
    pub agent_id: Option<i64>,
    /// Effective agent name.
    pub agent: Option<String>,
    /// Effective provider.
    pub provider: Option<String>,
    /// Effective model.
    pub model: Option<String>,
    /// Effective router.
    pub router: Option<String>,
    /// Session identifier.
    pub session: Option<i64>,
    /// Task reference.
    pub task: Option<String>,
}

/// Sentinel that selects records without a reported identity.
pub const UNKNOWN: &str = "unknown";

/// Aggregated counters of one window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveCounts {
    /// Recorded change sets.
    pub change_sets: u64,
    /// Recorded operations.
    pub operations: u64,
    /// Changed files.
    pub changed_files: u64,
    /// Recorded insertions.
    pub insertions: u64,
    /// Recorded deletions.
    pub deletions: u64,
    /// File changes without line statistics.
    pub incomplete_line_stats: u64,
    /// Sessions that recorded a change set.
    pub sessions: u64,
    /// Distinct task references.
    pub tasks: u64,
    /// Consecutive execution segments with a different model.
    pub model_switches: u64,
    /// Recovery file actions that reported a conflict.
    pub recovery_conflicts: u64,
    /// Recovery operations journaled as applied.
    pub recovery_applied: u64,
    /// Reported input tokens.
    pub tokens_input: u64,
    /// Reported output tokens.
    pub tokens_output: u64,
    /// Segments that reported any token usage.
    pub token_reporting_segments: u64,
    /// Execution segments started in the window.
    pub segments: u64,
}

impl LiveCounts {
    /// Adds another project's counts into this one.
    pub fn merge(&mut self, other: &LiveCounts) {
        self.change_sets += other.change_sets;
        self.operations += other.operations;
        self.changed_files += other.changed_files;
        self.insertions += other.insertions;
        self.deletions += other.deletions;
        self.incomplete_line_stats += other.incomplete_line_stats;
        self.sessions += other.sessions;
        self.tasks += other.tasks;
        self.model_switches += other.model_switches;
        self.recovery_conflicts += other.recovery_conflicts;
        self.recovery_applied += other.recovery_applied;
        self.tokens_input += other.tokens_input;
        self.tokens_output += other.tokens_output;
        self.token_reporting_segments += other.token_reporting_segments;
        self.segments += other.segments;
    }
}

/// One time bucket of the activity series.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveBucket {
    /// Bucket start in Unix milliseconds.
    pub start_ms: i64,
    /// Change sets recorded inside the bucket.
    pub change_sets: u64,
    /// Changed files inside the bucket.
    pub changed_files: u64,
    /// Insertions inside the bucket.
    pub insertions: u64,
    /// Deletions inside the bucket.
    pub deletions: u64,
    /// Operations inside the bucket.
    pub operations: u64,
    /// Reported input tokens of segments started inside the bucket.
    pub tokens_input: u64,
    /// Reported output tokens of segments started inside the bucket.
    pub tokens_output: u64,
}

/// One execution segment as shown on an agent card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveAgent {
    /// Project the segment belongs to.
    pub project_id: i64,
    /// Effective tool key.
    pub tool: Option<String>,
    /// Tool display name.
    pub tool_display: Option<String>,
    /// Tool instance key (`""` means no instance).
    pub instance: Option<String>,
    /// Agent id, when the segment has one.
    pub agent_id: Option<i64>,
    /// Agent name, when reported.
    pub agent_name: Option<String>,
    /// Agent kind (`orchestrator`, `main`, `subagent`, `unknown`).
    pub agent_kind: Option<String>,
    /// Parent agent id, when the agent is a sub-agent.
    pub parent_agent_id: Option<i64>,
    /// Session id.
    pub session_id: i64,
    /// Parent session id, when the tool reported one.
    pub parent_session_id: Option<i64>,
    /// Task reference recorded on the session.
    pub task_ref: Option<String>,
    /// Execution segment id.
    pub segment_id: i64,
    /// Segment ordinal inside the session.
    pub ordinal: i64,
    /// Router recorded on the segment.
    pub router: Option<String>,
    /// Provider recorded on the segment.
    pub provider: Option<String>,
    /// Model recorded on the segment.
    pub model: Option<String>,
    /// Last reported run state, when an adapter reported one.
    pub run_state: Option<String>,
    /// Segment start.
    pub started_at: i64,
    /// Segment end, when it was closed.
    pub ended_at: Option<i64>,
    /// Last recorded activity of the session.
    pub last_activity_at: Option<i64>,
    /// Change sets recorded by this segment.
    pub change_sets: u64,
    /// Files changed by this segment.
    pub changed_files: u64,
    /// Insertions recorded by this segment.
    pub insertions: u64,
    /// Deletions recorded by this segment.
    pub deletions: u64,
    /// Reported input tokens.
    pub tokens_input: u64,
    /// Reported output tokens.
    pub tokens_output: u64,
    /// Session start.
    pub session_started_at: i64,
}

impl LiveAgent {
    /// Returns whether the segment is an honestly verifiable active run.
    ///
    /// Only an adapter reported state counts. An unreported state stays
    /// `unknown` and is shown as last observed, never guessed from timing.
    pub fn is_active(&self, now_ms: i64, active_window_ms: i64) -> bool {
        if self.ended_at.is_some() {
            return false;
        }
        if !matches!(
            self.run_state.as_deref(),
            Some("working" | "waiting" | "testing" | "reviewing")
        ) {
            return false;
        }
        self.last_activity_at
            .or(Some(self.started_at))
            .is_some_and(|at| now_ms.saturating_sub(at) <= active_window_ms)
    }
}

/// One distribution row (tool, agent or model).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveDistribution {
    /// Stable key of the group. `unknown` is its own group.
    pub key: String,
    /// Display label.
    pub label: String,
    /// Change sets in the group.
    pub change_sets: u64,
    /// Operations in the group.
    pub operations: u64,
    /// Changed files in the group.
    pub changed_files: u64,
    /// Insertions in the group.
    pub insertions: u64,
    /// Deletions in the group.
    pub deletions: u64,
    /// Reported input tokens in the group.
    pub tokens_input: u64,
    /// Reported output tokens in the group.
    pub tokens_output: u64,
}

/// One model change of an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveModelSwitch {
    /// Project of the session.
    pub project_id: i64,
    /// Tool key, when attributed.
    pub tool: Option<String>,
    /// Agent id, when attributed.
    pub agent_id: Option<i64>,
    /// Agent name, when reported.
    pub agent_name: Option<String>,
    /// Session the switch happened in.
    pub session_id: i64,
    /// Segment that started with the new model.
    pub segment_id: i64,
    /// Provider of the previous segment.
    pub from_provider: Option<String>,
    /// Model of the previous segment.
    pub from_model: Option<String>,
    /// Provider of the new segment.
    pub to_provider: Option<String>,
    /// Model of the new segment.
    pub to_model: Option<String>,
    /// Switch time.
    pub at_ms: i64,
}

/// One derived event of the live stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveFact {
    /// Stable deduplication key.
    pub key: String,
    /// Event kind, for example `file.changed`.
    pub kind: String,
    /// Project the fact belongs to.
    pub project_id: i64,
    /// Tool key, when attributed.
    pub tool: Option<String>,
    /// Agent name, when attributed.
    pub agent: Option<String>,
    /// Provider, when recorded.
    pub provider: Option<String>,
    /// Model, when recorded.
    pub model: Option<String>,
    /// Router, when recorded.
    pub router: Option<String>,
    /// Session id, when the fact belongs to a recorded session.
    pub session_id: Option<i64>,
    /// Change set id, when the fact is a change.
    pub change_set_id: Option<i64>,
    /// Agent id, when attributed.
    pub agent_id: Option<i64>,
    /// Execution segment id, when attributed.
    pub segment_id: Option<i64>,
    /// Time the event happened.
    pub at_ms: i64,
    /// Time AgentUndo observed it. Equal to `at_ms` for recorded facts.
    pub observed_ms: i64,
    /// `info`, `warning` or `error`.
    pub severity: String,
    /// Short human readable detail.
    pub message: Option<String>,
}

/// Complete storage snapshot of one or all projects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveOverview {
    /// Aggregated counters.
    pub counts: LiveCounts,
    /// Segment cards inside the window.
    pub agents: Vec<LiveAgent>,
    /// Activity series with a continuous, zero-filled bucket list.
    pub series: Vec<LiveBucket>,
    /// Tool distribution.
    pub tools: Vec<LiveDistribution>,
    /// Agent distribution.
    pub agent_distribution: Vec<LiveDistribution>,
    /// Model distribution.
    pub model_distribution: Vec<LiveDistribution>,
    /// Model switches inside the window.
    pub model_switches: Vec<LiveModelSwitch>,
}

/// Read-only live monitoring repository.
#[derive(Clone)]
pub struct SqliteLiveRepository {
    database: Database,
}

impl SqliteLiveRepository {
    /// Creates the repository over an open database.
    pub fn new(database: &Database) -> Self {
        Self {
            database: database.clone(),
        }
    }

    /// Returns a bounded snapshot for one project or for every project.
    ///
    /// `bucket_ms` controls the series resolution; a value of zero falls back
    /// to one minute. The result is built inside one connection so the counters
    /// and the series describe the same moment.
    pub fn overview(
        &self,
        project: Option<ProjectId>,
        window: LiveWindow,
        bucket_ms: i64,
        filter: &LiveFilter,
    ) -> StorageResult<LiveOverview> {
        let bucket_ms = bucket_ms.max(1_000);
        self.database.with_connection(|connection| {
            let projects = project_ids(connection, project)?;
            let mut overview = LiveOverview::default();
            let mut buckets: BTreeMap<i64, LiveBucket> = BTreeMap::new();
            for project in projects {
                let counts = counts(connection, project, window, filter)?;
                overview.counts.merge(&counts);
                overview
                    .agents
                    .extend(agents(connection, project, window, filter)?);
                overview
                    .model_switches
                    .extend(model_switches(connection, project, window, filter)?);
                for bucket in series(connection, project, window, bucket_ms, filter)? {
                    let entry = buckets
                        .entry(bucket.start_ms)
                        .or_insert_with(|| LiveBucket {
                            start_ms: bucket.start_ms,
                            ..LiveBucket::default()
                        });
                    entry.change_sets += bucket.change_sets;
                    entry.changed_files += bucket.changed_files;
                    entry.insertions += bucket.insertions;
                    entry.deletions += bucket.deletions;
                    entry.operations += bucket.operations;
                    entry.tokens_input += bucket.tokens_input;
                    entry.tokens_output += bucket.tokens_output;
                }
                merge_distribution(
                    &mut overview.tools,
                    tool_distribution(connection, project, window, filter)?,
                );
                merge_distribution(
                    &mut overview.agent_distribution,
                    agent_distribution(connection, project, window, filter)?,
                );
                merge_distribution(
                    &mut overview.model_distribution,
                    model_distribution(connection, project, window, filter)?,
                );
            }
            overview.counts.model_switches = overview.model_switches.len() as u64;
            overview.agents.sort_by(|left, right| {
                right
                    .started_at
                    .cmp(&left.started_at)
                    .then_with(|| right.segment_id.cmp(&left.segment_id))
            });
            overview.model_switches.sort_by(|left, right| {
                right
                    .at_ms
                    .cmp(&left.at_ms)
                    .then_with(|| right.segment_id.cmp(&left.segment_id))
            });
            overview.series = fill_series(window, bucket_ms, buckets);
            overview.tools.sort_by(|left, right| {
                right
                    .change_sets
                    .cmp(&left.change_sets)
                    .then_with(|| left.key.cmp(&right.key))
            });
            overview.agent_distribution.sort_by(|left, right| {
                right
                    .change_sets
                    .cmp(&left.change_sets)
                    .then_with(|| left.key.cmp(&right.key))
            });
            overview.model_distribution.sort_by(|left, right| {
                right
                    .change_sets
                    .cmp(&left.change_sets)
                    .then_with(|| left.key.cmp(&right.key))
            });
            Ok(overview)
        })
    }

    /// Returns recent recorded facts for the live event stream.
    ///
    /// Facts are derived from the same records the rest of the application
    /// reads. They are bounded and ordered newest first, so a large history is
    /// never loaded into the window.
    pub fn recent_facts(
        &self,
        project: Option<ProjectId>,
        limit: usize,
    ) -> StorageResult<Vec<LiveFact>> {
        let limit = limit.clamp(1, MAX_FACT_LIMIT);
        self.database.with_connection(|connection| {
            let projects = project_ids(connection, project)?;
            let mut facts = Vec::new();
            for project in projects {
                session_facts(connection, project, limit, &mut facts)?;
                segment_facts(connection, project, limit, &mut facts)?;
                change_facts(connection, project, limit, &mut facts)?;
                recovery_facts(connection, project, limit, &mut facts)?;
                adapter_facts(connection, project, limit, &mut facts)?;
            }
            facts.sort_by(|left, right| {
                right
                    .at_ms
                    .cmp(&left.at_ms)
                    .then_with(|| right.key.cmp(&left.key))
            });
            facts.truncate(limit);
            Ok(facts)
        })
    }
}

/// Builds the SQL narrowing over the `attributed` CTE.
fn attributed_clauses(filter: &LiveFilter) -> (String, Vec<rusqlite::types::Value>) {
    let mut clauses = Vec::new();
    let mut values = Vec::new();
    for (column, value) in [
        ("tool_key", filter.tool.as_ref()),
        ("provider", filter.provider.as_ref()),
        ("model", filter.model.as_ref()),
        ("router", filter.router.as_ref()),
        ("agent_name", filter.agent.as_ref()),
        ("task_ref", filter.task.as_ref()),
    ] {
        if let Some(value) = value {
            if value == UNKNOWN {
                clauses.push(format!("attributed.{column} IS NULL"));
            } else {
                clauses.push(format!("attributed.{column} = ?"));
                values.push(rusqlite::types::Value::Text(value.clone()));
            }
        }
    }
    if let Some(instance) = &filter.instance {
        if instance.is_empty() {
            clauses.push(
                "(attributed.instance_key IS NULL OR attributed.instance_key = '')".to_string(),
            );
        } else {
            clauses.push("attributed.instance_key = ?".to_string());
            values.push(rusqlite::types::Value::Text(instance.clone()));
        }
    }
    if let Some(agent_id) = filter.agent_id {
        if agent_id < 0 {
            clauses.push("attributed.agent_id IS NULL".to_string());
        } else {
            clauses.push("attributed.agent_id = ?".to_string());
            values.push(rusqlite::types::Value::Integer(agent_id));
        }
    }
    if let Some(session) = filter.session {
        clauses.push("attributed.session_id = ?".to_string());
        values.push(rusqlite::types::Value::Integer(session));
    }
    (clause_sql(&clauses), values)
}

/// Builds the same narrowing over explicit segment aliases.
fn segment_clauses(filter: &LiveFilter) -> (String, Vec<rusqlite::types::Value>) {
    let mut clauses = Vec::new();
    let mut values = Vec::new();
    for (expression, value) in [
        ("t.key", filter.tool.as_ref()),
        ("ag.name", filter.agent.as_ref()),
        ("es.provider", filter.provider.as_ref()),
        ("es.model", filter.model.as_ref()),
        ("es.router", filter.router.as_ref()),
    ] {
        if let Some(value) = value {
            if value == UNKNOWN {
                clauses.push(format!("{expression} IS NULL"));
            } else {
                clauses.push(format!("{expression} = ?"));
                values.push(rusqlite::types::Value::Text(value.clone()));
            }
        }
    }
    if let Some(instance) = &filter.instance {
        if instance.is_empty() {
            clauses.push("(ti.instance_key IS NULL OR ti.instance_key = '')".to_string());
        } else {
            clauses.push("ti.instance_key = ?".to_string());
            values.push(rusqlite::types::Value::Text(instance.clone()));
        }
    }
    if let Some(agent_id) = filter.agent_id {
        if agent_id < 0 {
            clauses.push("es.agent_id IS NULL".to_string());
        } else {
            clauses.push("es.agent_id = ?".to_string());
            values.push(rusqlite::types::Value::Integer(agent_id));
        }
    }
    if let Some(session) = filter.session {
        clauses.push("es.session_id = ?".to_string());
        values.push(rusqlite::types::Value::Integer(session));
    }
    if let Some(task) = &filter.task {
        clauses.push("s.task_ref = ?".to_string());
        values.push(rusqlite::types::Value::Text(task.clone()));
    }
    (clause_sql(&clauses), values)
}

/// Joins clauses with `AND` and prepends `AND` when any exists.
fn clause_sql(clauses: &[String]) -> String {
    if clauses.is_empty() {
        String::new()
    } else {
        format!(" AND {}", clauses.join(" AND "))
    }
}

fn project_ids(
    connection: &rusqlite::Connection,
    project: Option<ProjectId>,
) -> StorageResult<Vec<ProjectId>> {
    match project {
        Some(project) => Ok(vec![project]),
        None => {
            let mut statement = connection.prepare("SELECT id FROM projects ORDER BY id")?;
            let rows = statement.query_map([], |row| row.get::<_, i64>(0))?;
            let mut projects = Vec::new();
            for row in rows {
                let id = row?;
                projects.push(ProjectId::new(id).map_err(|error| {
                    crate::error::StorageError::InvalidInput {
                        message: format!("stored project id {id} is invalid: {error}"),
                    }
                })?);
            }
            Ok(projects)
        }
    }
}

fn counts(
    connection: &rusqlite::Connection,
    project: ProjectId,
    window: LiveWindow,
    filter: &LiveFilter,
) -> StorageResult<LiveCounts> {
    let (clauses, mut values) = attributed_clauses(filter);
    let sql = format!(
        "{} SELECT COUNT(DISTINCT attributed.change_set_id),
                COUNT(DISTINCT attributed.operation_id),
                COUNT(fc.id),
                COALESCE(SUM(fc.insertions), 0),
                COALESCE(SUM(fc.deletions), 0),
                COALESCE(SUM(CASE WHEN fc.id IS NOT NULL AND fc.insertions IS NULL THEN 1 ELSE 0 END), 0),
                COUNT(DISTINCT attributed.session_id),
                COUNT(DISTINCT attributed.task_ref)
         FROM attributed
         LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
         WHERE attributed.created_at BETWEEN ? AND ?{clauses}",
        attributed_cte()
    );
    let mut params = vec![
        rusqlite::types::Value::Integer(project.get()),
        rusqlite::types::Value::Integer(window.from_ms),
        rusqlite::types::Value::Integer(window.to_ms),
    ];
    params.append(&mut values);
    let mut counts = connection.query_row(&sql, rusqlite::params_from_iter(params), |row| {
        Ok(LiveCounts {
            change_sets: number(row, 0)?,
            operations: number(row, 1)?,
            changed_files: number(row, 2)?,
            insertions: number(row, 3)?,
            deletions: number(row, 4)?,
            incomplete_line_stats: number(row, 5)?,
            sessions: number(row, 6)?,
            tasks: number(row, 7)?,
            ..LiveCounts::default()
        })
    })?;
    let (segments_sql, mut segment_values) = segment_clauses(filter);
    let token_sql = format!(
        "SELECT COALESCE(SUM(es.tokens_input), 0), COALESCE(SUM(es.tokens_output), 0),
                COALESCE(SUM(CASE WHEN es.tokens_input > 0 OR es.tokens_output > 0 THEN 1 ELSE 0 END), 0),
                COUNT(*)
         FROM execution_segments es
         LEFT JOIN sessions s ON s.id = es.session_id
         LEFT JOIN agents ag ON ag.id = es.agent_id
         LEFT JOIN tools t ON t.id = ag.tool_id
         LEFT JOIN tool_instances ti ON ti.id = ag.tool_instance_id
         WHERE es.project_id = ? AND es.started_at BETWEEN ? AND ?{segments_sql}"
    );
    let mut segment_params = vec![
        rusqlite::types::Value::Integer(project.get()),
        rusqlite::types::Value::Integer(window.from_ms),
        rusqlite::types::Value::Integer(window.to_ms),
    ];
    segment_params.append(&mut segment_values);
    let (tokens_input, tokens_output, reporting, segments) = connection.query_row(
        &token_sql,
        rusqlite::params_from_iter(segment_params),
        |row| {
            Ok((
                number(row, 0)?,
                number(row, 1)?,
                number(row, 2)?,
                number(row, 3)?,
            ))
        },
    )?;
    counts.tokens_input = tokens_input;
    counts.tokens_output = tokens_output;
    counts.token_reporting_segments = reporting;
    counts.segments = segments;
    counts.recovery_conflicts = connection.query_row(
        "SELECT COUNT(*)
         FROM recovery_file_actions fa
         JOIN recovery_operations ro ON ro.id = fa.recovery_operation_id
         WHERE ro.project_id = ? AND ro.created_at BETWEEN ? AND ?
           AND fa.status = 'conflict'",
        rusqlite::params![project.get(), window.from_ms, window.to_ms],
        |row| Ok(row.get::<_, i64>(0)?.max(0) as u64),
    )?;
    counts.recovery_applied = connection.query_row(
        "SELECT COUNT(*) FROM recovery_operations
         WHERE project_id = ? AND created_at BETWEEN ? AND ? AND status = 'applied'",
        rusqlite::params![project.get(), window.from_ms, window.to_ms],
        |row| Ok(row.get::<_, i64>(0)?.max(0) as u64),
    )?;
    Ok(counts)
}

fn agents(
    connection: &rusqlite::Connection,
    project: ProjectId,
    window: LiveWindow,
    filter: &LiveFilter,
) -> StorageResult<Vec<LiveAgent>> {
    let (filter_sql, mut filter_values) = segment_clauses(filter);
    let sql = format!(
        "SELECT es.id, es.session_id, es.agent_id, es.ordinal, es.router, es.provider,
                      es.model, es.run_state, es.started_at, es.ended_at,
                      s.parent_session_id, s.task_ref, s.started_at,
                      ag.name, ag.kind, ag.parent_agent_id,
                      t.key, t.display_name, ti.instance_key,
                      (SELECT MAX(cs.created_at) FROM change_sets cs
                        WHERE cs.session_id = es.session_id),
                      (SELECT COUNT(DISTINCT cs.id) FROM change_sets cs
                        JOIN operations o ON o.id = cs.operation_id
                        WHERE o.execution_segment_id = es.id),
                      (SELECT COUNT(fc.id) FROM change_sets cs
                        JOIN operations o ON o.id = cs.operation_id
                        JOIN file_changes fc ON fc.change_set_id = cs.id
                        WHERE o.execution_segment_id = es.id),
                      (SELECT COALESCE(SUM(fc.insertions), 0) FROM change_sets cs
                        JOIN operations o ON o.id = cs.operation_id
                        JOIN file_changes fc ON fc.change_set_id = cs.id
                        WHERE o.execution_segment_id = es.id),
                      (SELECT COALESCE(SUM(fc.deletions), 0) FROM change_sets cs
                        JOIN operations o ON o.id = cs.operation_id
                        JOIN file_changes fc ON fc.change_set_id = cs.id
                        WHERE o.execution_segment_id = es.id),
                      es.tokens_input, es.tokens_output
               FROM execution_segments es
               JOIN sessions s ON s.id = es.session_id
               LEFT JOIN agents ag ON ag.id = es.agent_id
               LEFT JOIN tools t ON t.id = ag.tool_id
               LEFT JOIN tool_instances ti ON ti.id = ag.tool_instance_id
               WHERE es.project_id = ?
                 AND es.started_at <= ?
                 AND (es.ended_at IS NULL OR es.ended_at >= ?){filter_sql}
               ORDER BY es.started_at DESC, es.id DESC
               LIMIT 200"
    );
    let mut statement = connection.prepare(&sql)?;
    let mut params = vec![
        rusqlite::types::Value::Integer(project.get()),
        rusqlite::types::Value::Integer(window.to_ms),
        rusqlite::types::Value::Integer(window.from_ms),
    ];
    params.append(&mut filter_values);
    let rows = statement.query_map(rusqlite::params_from_iter(params), |row| {
        Ok(LiveAgent {
            project_id: project.get(),
            tool: text(row, 16)?,
            tool_display: text(row, 17)?,
            instance: text(row, 18)?,
            agent_id: optional_number(row, 2)?,
            agent_name: text(row, 13)?,
            agent_kind: text(row, 14)?,
            parent_agent_id: row.get(15)?,
            session_id: row.get(1)?,
            parent_session_id: row.get(10)?,
            task_ref: text(row, 11)?,
            segment_id: row.get(0)?,
            ordinal: row.get(3)?,
            router: text(row, 4)?,
            provider: text(row, 5)?,
            model: text(row, 6)?,
            run_state: text(row, 7)?,
            started_at: row.get(8)?,
            ended_at: row.get(9)?,
            last_activity_at: row.get(19)?,
            change_sets: number(row, 20)?,
            changed_files: number(row, 21)?,
            insertions: number(row, 22)?,
            deletions: number(row, 23)?,
            tokens_input: number(row, 24)?,
            tokens_output: number(row, 25)?,
            session_started_at: row.get(12)?,
        })
    })?;
    let mut agents = Vec::new();
    for row in rows {
        agents.push(row?);
    }
    Ok(agents)
}

fn series(
    connection: &rusqlite::Connection,
    project: ProjectId,
    window: LiveWindow,
    bucket_ms: i64,
    filter: &LiveFilter,
) -> StorageResult<Vec<LiveBucket>> {
    let (clauses, mut values) = attributed_clauses(filter);
    let sql = format!(
        "{} SELECT (attributed.created_at / ?) * ? AS bucket,
                COUNT(DISTINCT attributed.change_set_id),
                COUNT(fc.id),
                COALESCE(SUM(fc.insertions), 0),
                COALESCE(SUM(fc.deletions), 0),
                COUNT(DISTINCT attributed.operation_id)
         FROM attributed
         LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
         WHERE attributed.created_at BETWEEN ? AND ?{clauses}
         GROUP BY bucket
         ORDER BY bucket",
        attributed_cte()
    );
    let mut params = vec![
        rusqlite::types::Value::Integer(project.get()),
        rusqlite::types::Value::Integer(bucket_ms),
        rusqlite::types::Value::Integer(bucket_ms),
        rusqlite::types::Value::Integer(window.from_ms),
        rusqlite::types::Value::Integer(window.to_ms),
    ];
    params.append(&mut values);
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(params), |row| {
        Ok(LiveBucket {
            start_ms: row.get(0)?,
            change_sets: number(row, 1)?,
            changed_files: number(row, 2)?,
            insertions: number(row, 3)?,
            deletions: number(row, 4)?,
            operations: number(row, 5)?,
            ..LiveBucket::default()
        })
    })?;
    let mut buckets = Vec::new();
    for row in rows {
        buckets.push(row?);
    }
    let (segment_filter_sql, mut segment_values) = segment_clauses(filter);
    let token_sql = format!(
        "SELECT (es.started_at / ?) * ? AS bucket,
                COALESCE(SUM(es.tokens_input), 0),
                COALESCE(SUM(es.tokens_output), 0)
         FROM execution_segments es
         LEFT JOIN sessions s ON s.id = es.session_id
         LEFT JOIN agents ag ON ag.id = es.agent_id
         LEFT JOIN tools t ON t.id = ag.tool_id
         LEFT JOIN tool_instances ti ON ti.id = ag.tool_instance_id
         WHERE es.project_id = ? AND es.started_at BETWEEN ? AND ?{segment_filter_sql}
         GROUP BY bucket"
    );
    let mut segment_params = vec![
        rusqlite::types::Value::Integer(bucket_ms),
        rusqlite::types::Value::Integer(bucket_ms),
        rusqlite::types::Value::Integer(project.get()),
        rusqlite::types::Value::Integer(window.from_ms),
        rusqlite::types::Value::Integer(window.to_ms),
    ];
    segment_params.append(&mut segment_values);
    let mut statement = connection.prepare(&token_sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(segment_params), |row| {
        Ok((row.get::<_, i64>(0)?, number(row, 1)?, number(row, 2)?))
    })?;
    for row in rows {
        let (start_ms, tokens_input, tokens_output) = row?;
        if let Some(bucket) = buckets
            .iter_mut()
            .find(|bucket| bucket.start_ms == start_ms)
        {
            bucket.tokens_input = tokens_input;
            bucket.tokens_output = tokens_output;
        } else {
            buckets.push(LiveBucket {
                start_ms,
                tokens_input,
                tokens_output,
                ..LiveBucket::default()
            });
        }
    }
    buckets.sort_by_key(|bucket| bucket.start_ms);
    Ok(buckets)
}

fn fill_series(
    window: LiveWindow,
    bucket_ms: i64,
    buckets: BTreeMap<i64, LiveBucket>,
) -> Vec<LiveBucket> {
    let first = (window.from_ms / bucket_ms) * bucket_ms;
    let last = (window.to_ms / bucket_ms) * bucket_ms;
    let mut series = Vec::new();
    let mut start = first;
    while start <= last {
        series.push(buckets.get(&start).cloned().unwrap_or(LiveBucket {
            start_ms: start,
            ..LiveBucket::default()
        }));
        start += bucket_ms;
    }
    series
}

fn tool_distribution(
    connection: &rusqlite::Connection,
    project: ProjectId,
    window: LiveWindow,
    filter: &LiveFilter,
) -> StorageResult<Vec<LiveDistribution>> {
    distribution(
        connection,
        project,
        window,
        filter,
        "COALESCE(attributed.tool_key, 'unknown') AS group_key,
         COALESCE(attributed.tool_display, 'Unknown source') AS label",
        "attributed.tool_key, attributed.tool_display",
    )
}

fn agent_distribution(
    connection: &rusqlite::Connection,
    project: ProjectId,
    window: LiveWindow,
    filter: &LiveFilter,
) -> StorageResult<Vec<LiveDistribution>> {
    distribution(
        connection,
        project,
        window,
        filter,
        "CASE WHEN attributed.agent_id IS NULL THEN 'unknown'
              ELSE 'agent:' || attributed.agent_id END AS group_key,
         COALESCE(attributed.agent_name, 'Unknown agent') AS label",
        "attributed.agent_id, attributed.agent_name",
    )
}

fn model_distribution(
    connection: &rusqlite::Connection,
    project: ProjectId,
    window: LiveWindow,
    filter: &LiveFilter,
) -> StorageResult<Vec<LiveDistribution>> {
    let mut rows = distribution(
        connection,
        project,
        window,
        filter,
        "COALESCE(attributed.provider, '-') || '|' || COALESCE(attributed.model, '-')
              || '|' || COALESCE(attributed.router, '-') AS group_key,
         COALESCE(attributed.model, 'Unknown model') AS label",
        "attributed.provider, attributed.model, attributed.router",
    )?;
    // Token usage is recorded per segment, so it is joined by the same model
    // key instead of being mixed into the change set aggregate.
    let (segment_filter_sql, mut segment_values) = segment_clauses(filter);
    let token_sql = format!(
        "SELECT COALESCE(ag.id, -1),
                COALESCE(es.provider, '-') || '|' || COALESCE(es.model, '-')
                  || '|' || COALESCE(es.router, '-') AS group_key,
                COALESCE(SUM(es.tokens_input), 0),
                COALESCE(SUM(es.tokens_output), 0)
         FROM execution_segments es
         LEFT JOIN sessions s ON s.id = es.session_id
         LEFT JOIN agents ag ON ag.id = es.agent_id
         LEFT JOIN tools t ON t.id = ag.tool_id
         LEFT JOIN tool_instances ti ON ti.id = ag.tool_instance_id
         WHERE es.project_id = ? AND es.started_at BETWEEN ? AND ?{segment_filter_sql}
         GROUP BY group_key"
    );
    let mut segment_params = vec![
        rusqlite::types::Value::Integer(project.get()),
        rusqlite::types::Value::Integer(window.from_ms),
        rusqlite::types::Value::Integer(window.to_ms),
    ];
    segment_params.append(&mut segment_values);
    let mut statement = connection.prepare(&token_sql)?;
    let tokens = statement.query_map(rusqlite::params_from_iter(segment_params), |row| {
        Ok((row.get::<_, String>(1)?, number(row, 2)?, number(row, 3)?))
    })?;
    for row in tokens {
        let (key, tokens_input, tokens_output) = row?;
        if let Some(entry) = rows.iter_mut().find(|entry| entry.key == key) {
            entry.tokens_input = tokens_input;
            entry.tokens_output = tokens_output;
        } else {
            rows.push(LiveDistribution {
                key,
                label: "Unknown model".to_string(),
                tokens_input,
                tokens_output,
                ..LiveDistribution::default()
            });
        }
    }
    Ok(rows)
}

fn distribution(
    connection: &rusqlite::Connection,
    project: ProjectId,
    window: LiveWindow,
    filter: &LiveFilter,
    group: &str,
    group_by: &str,
) -> StorageResult<Vec<LiveDistribution>> {
    let (filter_sql, mut filter_values) = attributed_clauses(filter);
    let sql = format!(
        "{} SELECT {group},
                COUNT(DISTINCT attributed.change_set_id),
                COUNT(DISTINCT attributed.operation_id),
                COUNT(fc.id),
                COALESCE(SUM(fc.insertions), 0),
                COALESCE(SUM(fc.deletions), 0)
         FROM attributed
         LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
         WHERE attributed.created_at BETWEEN ? AND ?{filter_sql}
         GROUP BY {group_by}
         ORDER BY COUNT(DISTINCT attributed.change_set_id) DESC",
        attributed_cte()
    );
    let mut params = vec![
        rusqlite::types::Value::Integer(project.get()),
        rusqlite::types::Value::Integer(window.from_ms),
        rusqlite::types::Value::Integer(window.to_ms),
    ];
    params.append(&mut filter_values);
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(params), |row| {
        Ok(LiveDistribution {
            key: row.get(0)?,
            label: row.get(1)?,
            change_sets: number(row, 2)?,
            operations: number(row, 3)?,
            changed_files: number(row, 4)?,
            insertions: number(row, 5)?,
            deletions: number(row, 6)?,
            ..LiveDistribution::default()
        })
    })?;
    let mut rows_out = Vec::new();
    for row in rows {
        rows_out.push(row?);
    }
    Ok(rows_out)
}

fn merge_distribution(target: &mut Vec<LiveDistribution>, source: Vec<LiveDistribution>) {
    for entry in source {
        if let Some(existing) = target.iter_mut().find(|existing| existing.key == entry.key) {
            existing.change_sets += entry.change_sets;
            existing.operations += entry.operations;
            existing.changed_files += entry.changed_files;
            existing.insertions += entry.insertions;
            existing.deletions += entry.deletions;
            existing.tokens_input += entry.tokens_input;
            existing.tokens_output += entry.tokens_output;
        } else {
            target.push(entry);
        }
    }
}

fn model_switches(
    connection: &rusqlite::Connection,
    project: ProjectId,
    window: LiveWindow,
    filter: &LiveFilter,
) -> StorageResult<Vec<LiveModelSwitch>> {
    let mut switch_clauses = Vec::new();
    let mut switch_values = Vec::new();
    for (expression, value) in [
        ("t.key", filter.tool.as_ref()),
        ("ag.name", filter.agent.as_ref()),
        ("ordered.provider", filter.provider.as_ref()),
        ("ordered.model", filter.model.as_ref()),
        ("ordered.router", filter.router.as_ref()),
    ] {
        if let Some(value) = value {
            if value == UNKNOWN {
                switch_clauses.push(format!("{expression} IS NULL"));
            } else {
                switch_clauses.push(format!("{expression} = ?"));
                switch_values.push(rusqlite::types::Value::Text(value.clone()));
            }
        }
    }
    if let Some(agent_id) = filter.agent_id {
        if agent_id < 0 {
            switch_clauses.push("ordered.agent_id IS NULL".to_string());
        } else {
            switch_clauses.push("ordered.agent_id = ?".to_string());
            switch_values.push(rusqlite::types::Value::Integer(agent_id));
        }
    }
    if let Some(session) = filter.session {
        switch_clauses.push("ordered.session_id = ?".to_string());
        switch_values.push(rusqlite::types::Value::Integer(session));
    }
    let switch_filter = clause_sql(&switch_clauses);
    let sql = format!(
        "WITH ordered AS (
                   SELECT es.id, es.session_id, es.agent_id, es.ordinal,
                          es.router, es.provider, es.model, es.started_at,
                          LAG(es.id) OVER (PARTITION BY es.session_id, es.agent_id
                                           ORDER BY es.ordinal) AS previous_id,
                          LAG(es.provider) OVER (PARTITION BY es.session_id, es.agent_id
                                                 ORDER BY es.ordinal) AS previous_provider,
                          LAG(es.model) OVER (PARTITION BY es.session_id, es.agent_id
                                              ORDER BY es.ordinal) AS previous_model
                   FROM execution_segments es
                   WHERE es.project_id = ?
               )
               SELECT ordered.id, ordered.session_id, ordered.agent_id, ordered.started_at,
                      ordered.previous_provider, ordered.previous_model,
                      ordered.provider, ordered.model,
                      ag.name, t.key
               FROM ordered
               LEFT JOIN agents ag ON ag.id = ordered.agent_id
               LEFT JOIN tools t ON t.id = ag.tool_id
               WHERE ordered.previous_id IS NOT NULL
                 AND ((ordered.previous_model IS NULL AND ordered.model IS NOT NULL)
                   OR (ordered.previous_model IS NOT NULL AND ordered.model IS NULL)
                   OR ordered.previous_model <> ordered.model
                   OR (ordered.previous_provider IS NULL AND ordered.provider IS NOT NULL)
                   OR (ordered.previous_provider IS NOT NULL AND ordered.provider IS NULL)
                   OR ordered.previous_provider <> ordered.provider)
                 AND ordered.started_at BETWEEN ? AND ?{switch_filter}
               ORDER BY ordered.started_at DESC
               LIMIT 200"
    );
    let mut params = vec![
        rusqlite::types::Value::Integer(project.get()),
        rusqlite::types::Value::Integer(window.from_ms),
        rusqlite::types::Value::Integer(window.to_ms),
    ];
    params.append(&mut switch_values);
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(params), |row| {
        Ok(LiveModelSwitch {
            project_id: project.get(),
            tool: text(row, 9)?,
            agent_id: optional_number(row, 2)?,
            agent_name: text(row, 8)?,
            session_id: row.get(1)?,
            segment_id: row.get(0)?,
            from_provider: text(row, 4)?,
            from_model: text(row, 5)?,
            to_provider: text(row, 6)?,
            to_model: text(row, 7)?,
            at_ms: row.get(3)?,
        })
    })?;
    let mut switches = Vec::new();
    for row in rows {
        switches.push(row?);
    }
    Ok(switches)
}

fn session_facts(
    connection: &rusqlite::Connection,
    project: ProjectId,
    limit: usize,
    facts: &mut Vec<LiveFact>,
) -> StorageResult<()> {
    let sql = "SELECT s.id, s.started_at, s.ended_at, s.agent_name, s.task_ref,
                      t.key, ag.name, ag.id
               FROM sessions s
               LEFT JOIN agents ag ON ag.project_id = s.project_id
                    AND ag.name = s.agent_name
               LEFT JOIN tools t ON t.id = ag.tool_id
               WHERE s.project_id = ?
               ORDER BY s.started_at DESC
               LIMIT ?";
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(rusqlite::params![project.get(), limit as i64], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, Option<i64>>(2)?,
            text(row, 3)?,
            text(row, 4)?,
            text(row, 5)?,
            text(row, 6)?,
            optional_number(row, 7)?,
        ))
    })?;
    for row in rows {
        let (session_id, started_at, ended_at, session_agent, task_ref, tool, agent, agent_id) =
            row?;
        facts.push(LiveFact {
            key: format!("session:{session_id}:started"),
            kind: "session.started".to_string(),
            project_id: project.get(),
            tool: tool.clone(),
            agent: session_agent.clone().or(agent.clone()),
            provider: None,
            model: None,
            router: None,
            session_id: Some(session_id),
            change_set_id: None,
            agent_id,
            segment_id: None,
            at_ms: started_at,
            observed_ms: started_at,
            severity: "info".to_string(),
            message: None,
        });
        if let Some(task_ref) = task_ref {
            facts.push(LiveFact {
                key: format!("task:{session_id}:started"),
                kind: "task.started".to_string(),
                project_id: project.get(),
                tool: tool.clone(),
                agent: session_agent.clone().or(agent.clone()),
                provider: None,
                model: None,
                router: None,
                session_id: Some(session_id),
                change_set_id: None,
                agent_id,
                segment_id: None,
                at_ms: started_at,
                observed_ms: started_at,
                severity: "info".to_string(),
                message: Some(task_ref),
            });
        }
        if let Some(ended_at) = ended_at {
            facts.push(LiveFact {
                key: format!("session:{session_id}:ended"),
                kind: "session.ended".to_string(),
                project_id: project.get(),
                tool,
                agent: session_agent.or(agent),
                provider: None,
                model: None,
                router: None,
                session_id: Some(session_id),
                change_set_id: None,
                agent_id,
                segment_id: None,
                at_ms: ended_at,
                observed_ms: ended_at,
                severity: "info".to_string(),
                message: None,
            });
        }
    }
    Ok(())
}

fn segment_facts(
    connection: &rusqlite::Connection,
    project: ProjectId,
    limit: usize,
    facts: &mut Vec<LiveFact>,
) -> StorageResult<()> {
    let sql = "SELECT es.id, es.session_id, es.agent_id, es.ordinal, es.started_at, es.ended_at,
                      es.router, es.provider, es.model, es.run_state,
                      ag.name, ag.kind, t.key,
                      LAG(es.model) OVER (PARTITION BY es.session_id, es.agent_id
                                          ORDER BY es.ordinal) AS previous_model
               FROM execution_segments es
               LEFT JOIN agents ag ON ag.id = es.agent_id
               LEFT JOIN tools t ON t.id = ag.tool_id
               WHERE es.project_id = ?
               ORDER BY es.started_at DESC
               LIMIT ?";
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(rusqlite::params![project.get(), limit as i64], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            optional_number(row, 2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, Option<i64>>(5)?,
            text(row, 6)?,
            text(row, 7)?,
            text(row, 8)?,
            text(row, 9)?,
            text(row, 10)?,
            text(row, 11)?,
            text(row, 12)?,
            text(row, 13)?,
        ))
    })?;
    for row in rows {
        let (
            segment_id,
            session_id,
            agent_id,
            ordinal,
            started_at,
            ended_at,
            router,
            provider,
            model,
            run_state,
            agent,
            agent_kind,
            tool,
            previous_model,
        ) = row?;
        let base = LiveFact {
            key: format!("segment:{segment_id}:started"),
            kind: "execution_segment.started".to_string(),
            project_id: project.get(),
            tool: tool.clone(),
            agent: agent.clone(),
            provider: provider.clone(),
            model: model.clone(),
            router: router.clone(),
            session_id: Some(session_id),
            change_set_id: None,
            agent_id,
            segment_id: Some(segment_id),
            at_ms: started_at,
            observed_ms: started_at,
            severity: "info".to_string(),
            message: None,
        };
        facts.push(base);
        if ordinal > 1 && previous_model != model {
            facts.push(LiveFact {
                key: format!("segment:{segment_id}:model"),
                kind: "model.changed".to_string(),
                project_id: project.get(),
                tool: tool.clone(),
                agent: agent.clone(),
                provider: provider.clone(),
                model: model.clone(),
                router: router.clone(),
                session_id: Some(session_id),
                change_set_id: None,
                agent_id,
                segment_id: Some(segment_id),
                at_ms: started_at,
                observed_ms: started_at,
                severity: "info".to_string(),
                message: previous_model,
            });
        }
        if let Some(ended_at) = ended_at {
            facts.push(LiveFact {
                key: format!("segment:{segment_id}:ended"),
                kind: "execution_segment.ended".to_string(),
                project_id: project.get(),
                tool: tool.clone(),
                agent: agent.clone(),
                provider: provider.clone(),
                model: model.clone(),
                router: None,
                session_id: Some(session_id),
                change_set_id: None,
                agent_id,
                segment_id: Some(segment_id),
                at_ms: ended_at,
                observed_ms: ended_at,
                severity: "info".to_string(),
                message: None,
            });
        }
        let kind = match run_state.as_deref() {
            Some("completed") => Some("task.completed"),
            Some("error") => Some("task.failed"),
            _ => None,
        };
        if let (Some(kind), Some(at)) = (kind, ended_at.or(Some(started_at))) {
            facts.push(LiveFact {
                key: format!("segment:{segment_id}:{kind}"),
                kind: kind.to_string(),
                project_id: project.get(),
                tool: None,
                agent: agent.clone(),
                provider: provider.clone(),
                model: model.clone(),
                router: None,
                session_id: Some(session_id),
                change_set_id: None,
                agent_id,
                segment_id: Some(segment_id),
                at_ms: at,
                observed_ms: at,
                severity: if kind == "task.failed" {
                    "error".to_string()
                } else {
                    "info".to_string()
                },
                message: Some(format!(
                    "{} agent ({} segment)",
                    agent_kind.unwrap_or_else(|| "unknown".to_string()),
                    ordinal
                )),
            });
        }
    }
    Ok(())
}

fn change_facts(
    connection: &rusqlite::Connection,
    project: ProjectId,
    limit: usize,
    facts: &mut Vec<LiveFact>,
) -> StorageResult<()> {
    let sql = format!(
        "{} SELECT attributed.change_set_id, attributed.created_at, attributed.session_id,
                attributed.operation_id, attributed.tool_key, attributed.agent_name,
                attributed.provider, attributed.model, attributed.router,
                attributed.agent_id, attributed.segment_id,
                COUNT(fc.id)
         FROM attributed
         LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
         GROUP BY attributed.change_set_id
         ORDER BY attributed.created_at DESC
         LIMIT ?",
        attributed_cte()
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(rusqlite::params![project.get(), limit as i64], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, i64>(3)?,
            text(row, 4)?,
            text(row, 5)?,
            text(row, 6)?,
            text(row, 7)?,
            text(row, 8)?,
            optional_number(row, 9)?,
            optional_number(row, 10)?,
            number(row, 11)?,
        ))
    })?;
    for row in rows {
        let (
            change_set_id,
            at,
            session_id,
            operation_id,
            tool,
            agent,
            provider,
            model,
            router,
            agent_id,
            segment_id,
            files,
        ) = row?;
        facts.push(LiveFact {
            key: format!("change_set:{change_set_id}"),
            kind: "file.changed".to_string(),
            project_id: project.get(),
            tool,
            agent,
            provider,
            model,
            router,
            session_id: Some(session_id),
            change_set_id: Some(change_set_id),
            agent_id,
            segment_id,
            at_ms: at,
            observed_ms: at,
            severity: "info".to_string(),
            message: Some(format!("{files} file(s)")),
        });
        facts.push(LiveFact {
            key: format!("operation:{operation_id}:recorded"),
            kind: "operation.recorded".to_string(),
            project_id: project.get(),
            tool: None,
            agent: None,
            provider: None,
            model: None,
            router: None,
            session_id: Some(session_id),
            change_set_id: Some(change_set_id),
            agent_id,
            segment_id,
            at_ms: at,
            observed_ms: at,
            severity: "info".to_string(),
            message: Some(format!("operation {operation_id}")),
        });
    }
    Ok(())
}

fn recovery_facts(
    connection: &rusqlite::Connection,
    project: ProjectId,
    limit: usize,
    facts: &mut Vec<LiveFact>,
) -> StorageResult<()> {
    let sql = "SELECT ro.id, ro.kind, ro.created_at, ro.status, ro.error_message,
                      (SELECT COUNT(*) FROM recovery_file_actions fa
                        WHERE fa.recovery_operation_id = ro.id AND fa.status = 'conflict'),
                      (SELECT COUNT(*) FROM recovery_file_actions fa
                        WHERE fa.recovery_operation_id = ro.id)
               FROM recovery_operations ro
               WHERE ro.project_id = ?
               ORDER BY ro.created_at DESC
               LIMIT ?";
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(rusqlite::params![project.get(), limit as i64], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
            text(row, 4)?,
            number(row, 5)?,
            number(row, 6)?,
        ))
    })?;
    for row in rows {
        let (id, kind, at, status, error, conflicts, files) = row?;
        if status == "applied" {
            facts.push(LiveFact {
                key: format!("recovery:{id}:applied"),
                kind: "recovery.applied".to_string(),
                project_id: project.get(),
                tool: None,
                agent: None,
                provider: None,
                model: None,
                router: None,
                session_id: None,
                change_set_id: None,
                agent_id: None,
                segment_id: None,
                at_ms: at,
                observed_ms: at,
                severity: "info".to_string(),
                message: Some(format!("{kind}: {files} file(s)")),
            });
        }
        if conflicts > 0 || status == "failed" {
            facts.push(LiveFact {
                key: format!("recovery:{id}:conflict"),
                kind: "recovery.conflict".to_string(),
                project_id: project.get(),
                tool: None,
                agent: None,
                provider: None,
                model: None,
                router: None,
                session_id: None,
                change_set_id: None,
                agent_id: None,
                segment_id: None,
                at_ms: at,
                observed_ms: at,
                severity: "warning".to_string(),
                message: error.or_else(|| Some(format!("{conflicts} conflict(s)"))),
            });
        }
    }
    Ok(())
}

fn adapter_facts(
    connection: &rusqlite::Connection,
    project: ProjectId,
    limit: usize,
    facts: &mut Vec<LiveFact>,
) -> StorageResult<()> {
    let sql = "SELECT st.id, st.connected, st.last_event_at, st.last_error, st.updated_at,
                      t.key, t.display_name
               FROM adapter_status st
               JOIN tools t ON t.id = st.tool_id
               WHERE st.project_id = ?
               ORDER BY st.updated_at DESC
               LIMIT ?";
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(rusqlite::params![project.get(), limit as i64], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)? != 0,
            row.get::<_, Option<i64>>(2)?,
            text(row, 3)?,
            row.get::<_, i64>(4)?,
            text(row, 5)?,
            text(row, 6)?,
        ))
    })?;
    for row in rows {
        let (id, connected, last_event_at, last_error, updated_at, tool, display) = row?;
        facts.push(LiveFact {
            key: format!(
                "adapter:{id}:{}",
                if connected {
                    "connected"
                } else {
                    "disconnected"
                }
            ),
            kind: if connected {
                "adapter.connected".to_string()
            } else {
                "adapter.disconnected".to_string()
            },
            project_id: project.get(),
            tool: tool.clone(),
            agent: None,
            provider: None,
            model: None,
            router: None,
            session_id: None,
            change_set_id: None,
            agent_id: None,
            segment_id: None,
            at_ms: last_event_at.unwrap_or(updated_at),
            observed_ms: updated_at,
            severity: "info".to_string(),
            message: display,
        });
        if let Some(error) = last_error {
            facts.push(LiveFact {
                key: format!("adapter:{id}:error"),
                kind: "adapter.error".to_string(),
                project_id: project.get(),
                tool,
                agent: None,
                provider: None,
                model: None,
                router: None,
                session_id: None,
                change_set_id: None,
                agent_id: None,
                segment_id: None,
                at_ms: updated_at,
                observed_ms: updated_at,
                severity: "error".to_string(),
                message: Some(error),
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
    Ok(value.max(0) as u64)
}

fn optional_number(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<i64>> {
    row.get(index)
}

/// Returns the current Unix milliseconds.
pub fn now_ms() -> i64 {
    Timestamp::now().as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_filled_series_covers_the_whole_window() {
        let mut buckets = BTreeMap::new();
        buckets.insert(
            120_000,
            LiveBucket {
                start_ms: 120_000,
                change_sets: 3,
                ..LiveBucket::default()
            },
        );
        let series = fill_series(
            LiveWindow {
                from_ms: 60_000,
                to_ms: 180_000,
            },
            60_000,
            buckets,
        );
        assert_eq!(series.len(), 3);
        assert_eq!(series[0].start_ms, 60_000);
        assert_eq!(series[1].change_sets, 3);
        assert_eq!(series[2].start_ms, 180_000);
    }

    #[test]
    fn a_reported_active_state_outside_the_window_is_not_active() {
        let agent = LiveAgent {
            project_id: 1,
            tool: None,
            tool_display: None,
            instance: None,
            agent_id: Some(1),
            agent_name: Some("orchestrator".to_string()),
            agent_kind: Some("orchestrator".to_string()),
            parent_agent_id: None,
            session_id: 1,
            parent_session_id: None,
            task_ref: None,
            segment_id: 1,
            ordinal: 1,
            router: None,
            provider: None,
            model: None,
            run_state: Some("working".to_string()),
            started_at: 100,
            ended_at: None,
            last_activity_at: Some(100),
            change_sets: 0,
            changed_files: 0,
            insertions: 0,
            deletions: 0,
            tokens_input: 0,
            tokens_output: 0,
            session_started_at: 100,
        };
        assert!(!agent.is_active(100_000, 10_000));
        assert!(agent.is_active(5_000, 10_000));
    }

    #[test]
    fn an_unreported_run_state_is_never_active() {
        let mut agent = LiveAgent {
            project_id: 1,
            tool: None,
            tool_display: None,
            instance: None,
            agent_id: Some(1),
            agent_name: Some("agent".to_string()),
            agent_kind: Some("main".to_string()),
            parent_agent_id: None,
            session_id: 1,
            parent_session_id: None,
            task_ref: None,
            segment_id: 1,
            ordinal: 1,
            router: None,
            provider: None,
            model: None,
            run_state: None,
            started_at: 100,
            ended_at: None,
            last_activity_at: Some(4_000),
            change_sets: 0,
            changed_files: 0,
            insertions: 0,
            deletions: 0,
            tokens_input: 0,
            tokens_output: 0,
            session_started_at: 100,
        };
        assert!(!agent.is_active(5_000, 10_000));
        agent.run_state = Some("waiting".to_string());
        assert!(agent.is_active(5_000, 10_000));
        agent.ended_at = Some(4_500);
        assert!(!agent.is_active(5_000, 10_000));
    }

    #[test]
    fn distributions_add_up_across_projects() {
        let mut target = vec![LiveDistribution {
            key: "opencode".to_string(),
            label: "OpenCode".to_string(),
            change_sets: 2,
            tokens_input: 5,
            ..LiveDistribution::default()
        }];
        merge_distribution(
            &mut target,
            vec![
                LiveDistribution {
                    key: "opencode".to_string(),
                    label: "OpenCode".to_string(),
                    change_sets: 3,
                    tokens_input: 7,
                    ..LiveDistribution::default()
                },
                LiveDistribution {
                    key: "unknown".to_string(),
                    label: "Unknown source".to_string(),
                    change_sets: 1,
                    ..LiveDistribution::default()
                },
            ],
        );
        assert_eq!(target.len(), 2);
        assert_eq!(target[0].change_sets, 5);
        assert_eq!(target[0].tokens_input, 12);
        assert_eq!(target[1].key, "unknown");
    }
}
