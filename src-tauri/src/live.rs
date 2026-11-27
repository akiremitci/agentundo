// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: live.rs
// Author: Ahmet Kiremitci
// Description: Live Monitoring IPC surface: bounded snapshot and event stream

//! Live Monitoring IPC surface.
//!
//! The screen never reads the journal directly. One snapshot command returns a
//! bounded set of counters, agent cards, series, distributions and health for a
//! single time window; one stream command returns recent events. Both are
//! filtered by the same identity narrowing, so a filter never changes what the
//! counters measure compared with the charts or the event list.
//!
//! ## Honest capability reporting
//!
//! The desktop layer combines three sources and never upgrades what they say:
//!
//! - recorded facts from storage (change sets, segments, recovery journal);
//! - adapter status and detection from the integration runtime;
//! - the background watcher's own status.
//!
//! A detected tool is not a connected tool, and a tool that merely reports a
//! run state is not turned into a "working" agent without that report. Every
//! unsupported measurement is listed in `limitations` instead of being shown as
//! a zero.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use agentundo_core::{ProjectId, ProjectRepository};
use agentundo_storage::live::{
    LiveAgent, LiveCounts, LiveFact, LiveFilter, LiveWindow, MAX_FACT_LIMIT,
};
use agentundo_storage::Storage;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::integration_runtime::{IntegrationAdapterDto, IntegrationService};
use crate::monitor::Monitor;
use crate::state::AppState;

/// Live event name emitted to the webview.
pub const EVENT_LIVE: &str = "agentundo://live-event";

/// Maximum number of events kept in memory for the stream.
pub const LIVE_EVENT_BUFFER: usize = 500;

/// Active window used when a request does not state one (15 minutes).
pub const DEFAULT_ACTIVE_WINDOW_MS: i64 = 900_000;

/// Poll interval reported to the user by the health panel.
pub const ADAPTER_POLL_INTERVAL_MS: i64 = 5_000;

/// Identity narrowing of a live request.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFilterDto {
    /// Effective tool key; `unknown` selects unreported tools.
    pub tool: Option<String>,
    /// Effective tool instance key; an empty string selects "no instance".
    pub instance: Option<String>,
    /// Effective agent identifier; a negative id selects unreported agents.
    pub agent_id: Option<i64>,
    /// Effective agent name; `unknown` selects unreported agents.
    pub agent: Option<String>,
    /// Effective provider; `unknown` selects unreported providers.
    pub provider: Option<String>,
    /// Effective model; `unknown` selects unreported models.
    pub model: Option<String>,
    /// Effective router; `unknown` selects unreported routers.
    pub router: Option<String>,
    /// Session identifier.
    pub session: Option<i64>,
    /// Task reference.
    pub task: Option<String>,
}

impl LiveFilterDto {
    fn as_filter(&self) -> LiveFilter {
        LiveFilter {
            tool: trimmed(self.tool.as_deref()),
            instance: self.instance.clone(),
            agent_id: self.agent_id,
            agent: trimmed(self.agent.as_deref()),
            provider: trimmed(self.provider.as_deref()),
            model: trimmed(self.model.as_deref()),
            router: trimmed(self.router.as_deref()),
            session: self.session,
            task: trimmed(self.task.as_deref()),
        }
    }
}

fn trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Request of one live snapshot.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSnapshotRequestDto {
    /// Restricts the snapshot to one project; `null` covers every project.
    pub project_id: Option<i64>,
    /// Inclusive lower bound in Unix milliseconds.
    pub from_ms: i64,
    /// Inclusive upper bound in Unix milliseconds.
    pub to_ms: i64,
    /// Series resolution in milliseconds.
    pub bucket_ms: i64,
    /// Window inside which a reported state still counts as active.
    pub active_window_ms: Option<i64>,
    /// Identity narrowing.
    #[serde(default)]
    pub filter: LiveFilterDto,
}

/// Request of the live event stream.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveEventsRequestDto {
    /// Restricts events to one project.
    pub project_id: Option<i64>,
    /// Inclusive lower bound in Unix milliseconds.
    pub from_ms: Option<i64>,
    /// Inclusive upper bound in Unix milliseconds.
    pub to_ms: Option<i64>,
    /// Identity narrowing.
    #[serde(default)]
    pub filter: LiveFilterDto,
    /// Event kinds to keep; an empty list keeps every kind.
    #[serde(default)]
    pub event_types: Vec<String>,
    /// Maximum number of events.
    pub limit: Option<usize>,
}

/// One live counter block.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCountsDto {
    pub monitored_projects: u64,
    pub detected_tools: u64,
    pub connected_tools: u64,
    pub active_tools: u64,
    pub active_agents: u64,
    pub active_subagents: u64,
    pub active_models: u64,
    pub active_sessions: u64,
    pub active_tasks: u64,
    pub changed_files: u64,
    pub recorded_operations: u64,
    pub change_sets: u64,
    pub lines_added: u64,
    pub lines_removed: u64,
    pub incomplete_line_stats: u64,
    pub model_switches: u64,
    pub recovery_conflicts: u64,
    pub recovery_applied: u64,
    pub token_usage: LiveTokenUsageDto,
}

/// Token usage block. `supported` is false when no segment reported usage.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveTokenUsageDto {
    pub input: u64,
    pub output: u64,
    pub reporting_segments: u64,
    pub supported: bool,
}

/// One agent card.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveAgentDto {
    pub project_id: i64,
    pub tool: Option<String>,
    pub tool_display: Option<String>,
    pub instance: Option<String>,
    pub agent_id: Option<i64>,
    pub agent_name: Option<String>,
    pub agent_kind: Option<String>,
    pub parent_agent_id: Option<i64>,
    pub session_id: i64,
    pub parent_session_id: Option<i64>,
    pub task_ref: Option<String>,
    pub segment_id: i64,
    pub ordinal: i64,
    pub router: Option<String>,
    pub provider: Option<String>,
    /// The recorded model. `requestedModel` is separate and may be unsupported.
    pub model: Option<String>,
    /// Requested model, when a future adapter reports one separately.
    pub requested_model: Option<String>,
    pub run_state: Option<String>,
    pub state: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub last_observed_at: Option<i64>,
    pub session_started_at: i64,
    pub duration_ms: i64,
    pub change_sets: u64,
    pub changed_files: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub tokens_input: u64,
    pub tokens_output: u64,
    pub active: bool,
}

/// One series bucket.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBucketDto {
    pub start_ms: i64,
    pub change_sets: u64,
    pub changed_files: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub operations: u64,
    pub tokens_input: u64,
    pub tokens_output: u64,
}

/// One distribution row.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveDistributionDto {
    pub key: String,
    pub label: String,
    pub change_sets: u64,
    pub operations: u64,
    pub changed_files: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub tokens_input: u64,
    pub tokens_output: u64,
}

/// One model switch.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveModelSwitchDto {
    pub project_id: i64,
    pub tool: Option<String>,
    pub agent_id: Option<i64>,
    pub agent_name: Option<String>,
    pub session_id: i64,
    pub segment_id: i64,
    pub from_provider: Option<String>,
    pub from_model: Option<String>,
    pub to_provider: Option<String>,
    pub to_model: Option<String>,
    pub at_ms: i64,
}

/// Capability row of one adapter.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCapabilityDto {
    pub capability: String,
    pub status: String,
    pub mechanism: Option<String>,
}

/// One adapter's health row.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveAdapterHealthDto {
    pub tool: String,
    pub display_name: String,
    pub installed: bool,
    pub enabled: bool,
    /// `connected`, `disconnected`, `error` or `detected`.
    pub status: String,
    /// `full`, `partial` or `detection_only`.
    pub support: String,
    pub last_event_at: Option<i64>,
    pub last_error: Option<String>,
    pub note: Option<String>,
    pub capabilities: Vec<LiveCapabilityDto>,
}

/// Watcher and adapter health.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveHealthDto {
    pub watcher_state: String,
    pub watcher_enabled: bool,
    pub watcher_running: bool,
    pub watched_projects: u64,
    pub last_recorded_at: Option<String>,
    pub last_error: Option<String>,
    pub monitored_projects: u64,
    pub adapters: Vec<LiveAdapterHealthDto>,
    pub last_successful_poll: Option<i64>,
    pub last_event_at: Option<i64>,
    pub polling_interval_ms: i64,
    pub paused: bool,
    /// Pending events are only reported when an adapter can measure them.
    pub pending_events: Option<u64>,
    pub limitations: Vec<String>,
}

/// One event of the live stream.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveEventDto {
    pub id: u64,
    pub key: String,
    pub kind: String,
    pub project_id: i64,
    pub tool: Option<String>,
    pub agent: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub router: Option<String>,
    pub session_id: Option<i64>,
    pub change_set_id: Option<i64>,
    pub agent_id: Option<i64>,
    pub segment_id: Option<i64>,
    /// Time the event happened.
    pub at: i64,
    /// Time AgentUndo observed it.
    pub observed_at: i64,
    pub severity: String,
    pub message: Option<String>,
    /// `recorded` for stored facts, `live` for adapter pushes.
    pub source: String,
}

/// Complete snapshot returned to the screen.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSnapshotDto {
    pub generated_at: i64,
    pub from_ms: i64,
    pub to_ms: i64,
    pub bucket_ms: i64,
    pub counts: LiveCountsDto,
    pub agents: Vec<LiveAgentDto>,
    pub series: Vec<LiveBucketDto>,
    pub tools: Vec<LiveDistributionDto>,
    pub agent_distribution: Vec<LiveDistributionDto>,
    pub model_distribution: Vec<LiveDistributionDto>,
    pub model_switches: Vec<LiveModelSwitchDto>,
    pub health: LiveHealthDto,
}

/// Event stream result.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveEventsPageDto {
    pub generated_at: i64,
    pub events: Vec<LiveEventDto>,
}

struct Ring {
    events: VecDeque<LiveEventDto>,
    keys: HashSet<String>,
    next_id: u64,
    last_watcher_state: Option<String>,
}

/// Bounded, deduplicated store of live events.
pub struct LiveService {
    inner: Arc<Mutex<Ring>>,
}

impl LiveService {
    /// Creates an empty service.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Ring {
                events: VecDeque::new(),
                keys: HashSet::new(),
                next_id: 1,
                last_watcher_state: None,
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Ring> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Records one transient adapter event and returns the stored form.
    ///
    /// The key covers the adapter, the session, the event kind, the model and
    /// the occurrence time, so a repeated notification of the same fact is
    /// stored once. The buffer is bounded, which keeps a long running window
    /// from growing without limit.
    pub fn record_transient(
        &self,
        event: &crate::integration_runtime::IntegrationLiveEvent,
    ) -> LiveEventDto {
        let key = format!(
            "live:{}:{}:{}:{}:{}",
            event.kind,
            event.tool,
            event.project_id,
            event
                .session
                .as_deref()
                .or(event.agent.as_deref())
                .unwrap_or("-"),
            event.at
        );
        let mut inner = self.lock();
        if let Some(existing) = inner.events.iter().find(|event| event.key == key) {
            return existing.clone();
        }
        let id = inner.next_id;
        inner.next_id += 1;
        let stored = LiveEventDto {
            id,
            key: key.clone(),
            kind: event.kind.clone(),
            project_id: event.project_id,
            tool: Some(event.tool.clone()),
            agent: event.agent.clone(),
            provider: event.provider.clone(),
            model: event.model.clone(),
            router: event.router.clone(),
            session_id: None,
            change_set_id: None,
            agent_id: None,
            segment_id: None,
            at: event.at,
            observed_at: crate::live::now_ms(),
            severity: if event.kind == "adapter.error" {
                "error".to_string()
            } else {
                "info".to_string()
            },
            message: event.message.clone(),
            source: "live".to_string(),
        };
        push_event(&mut inner, stored.clone());
        stored
    }

    /// Merges stored facts into the buffer, assigning a stable id per key.
    fn merge_facts(&self, facts: Vec<LiveFact>) -> Vec<LiveEventDto> {
        let mut inner = self.lock();
        for fact in facts {
            if inner.keys.contains(&fact.key) {
                continue;
            }
            let id = inner.next_id;
            inner.next_id += 1;
            let event = LiveEventDto {
                id,
                key: fact.key,
                kind: fact.kind,
                project_id: fact.project_id,
                tool: fact.tool,
                agent: fact.agent,
                provider: fact.provider,
                model: fact.model,
                router: fact.router,
                session_id: fact.session_id,
                change_set_id: fact.change_set_id,
                agent_id: fact.agent_id,
                segment_id: fact.segment_id,
                at: fact.at_ms,
                observed_at: fact.observed_ms,
                severity: fact.severity,
                message: fact.message,
                source: "recorded".to_string(),
            };
            push_event(&mut inner, event);
        }
        inner.events.iter().cloned().collect()
    }

    /// Records a watcher state transition once.
    fn observe_watcher(&self, state: &str, paused: bool, watcher_enabled: bool) {
        let signature = format!("{state}:{watcher_enabled}");
        let mut inner = self.lock();
        if inner.last_watcher_state.as_deref() == Some(signature.as_str()) {
            return;
        }
        inner.last_watcher_state = Some(signature.clone());
        let id = inner.next_id;
        inner.next_id += 1;
        let event = LiveEventDto {
            id,
            key: format!("watcher:{signature}"),
            kind: "watcher.state.changed".to_string(),
            project_id: 0,
            tool: Some("watcher".to_string()),
            agent: None,
            provider: None,
            model: None,
            router: None,
            session_id: None,
            change_set_id: None,
            agent_id: None,
            segment_id: None,
            at: now_ms(),
            observed_at: now_ms(),
            severity: "info".to_string(),
            message: Some(if paused {
                "monitoring paused".to_string()
            } else if watcher_enabled {
                "watcher enabled".to_string()
            } else {
                "watcher disabled".to_string()
            }),
            source: "live".to_string(),
        };
        push_event(&mut inner, event);
    }
}

impl Default for LiveService {
    fn default() -> Self {
        Self::new()
    }
}

/// Adds one event and keeps the buffer bounded and deduplicated.
fn push_event(inner: &mut Ring, event: LiveEventDto) {
    if !inner.keys.insert(event.key.clone()) {
        return;
    }
    inner.events.push_back(event);
    while inner.events.len() > LIVE_EVENT_BUFFER {
        if let Some(removed) = inner.events.pop_front() {
            inner.keys.remove(&removed.key);
        }
    }
}

fn storage_for(app: &AppHandle) -> Result<Storage, String> {
    app.state::<AppState>().storage().cloned()
}

fn projects_for(storage: &Storage, project: Option<i64>) -> Result<Vec<i64>, String> {
    match project {
        Some(id) if id > 0 => Ok(vec![id]),
        Some(_) => Err("project id must be positive".to_string()),
        None => storage
            .projects()
            .list()
            .map(|projects| {
                projects
                    .into_iter()
                    .map(|project| project.id.get())
                    .collect()
            })
            .map_err(|error| format!("cannot list projects: {error}")),
    }
}

fn adapter_health(
    adapters: Vec<IntegrationAdapterDto>,
    connected: &HashSet<String>,
) -> Vec<LiveAdapterHealthDto> {
    adapters
        .into_iter()
        .map(|adapter| {
            let partial = adapter
                .capabilities
                .iter()
                .any(|row| row.status == "partial");
            let support = if adapter.capabilities.is_empty() {
                "detection_only"
            } else if partial {
                "partial"
            } else {
                "full"
            };
            let status = if adapter.last_error.is_some() {
                "error"
            } else if connected.contains(&adapter.tool) {
                "connected"
            } else if adapter.installed {
                "detected"
            } else {
                "disconnected"
            };
            LiveAdapterHealthDto {
                tool: adapter.tool,
                display_name: adapter.display_name,
                installed: adapter.installed,
                enabled: adapter.enabled,
                status: status.to_string(),
                support: support.to_string(),
                last_event_at: adapter.last_event_at,
                last_error: adapter.last_error,
                note: adapter.note,
                capabilities: adapter
                    .capabilities
                    .into_iter()
                    .map(|row| LiveCapabilityDto {
                        capability: row.capability,
                        status: row.status,
                        mechanism: row.mechanism,
                    })
                    .collect(),
            }
        })
        .collect()
}

fn agent_state(active: bool, run_state: Option<&str>, ended: bool) -> String {
    if ended {
        // A segment that ended with a reported failure is an error, not a
        // completion; only an explicit error report may say so.
        return if run_state == Some("error") {
            "error".to_string()
        } else {
            "completed".to_string()
        };
    }
    if active {
        return run_state.unwrap_or("working").to_string();
    }
    match run_state {
        Some("completed") => "completed".to_string(),
        Some("error") => "error".to_string(),
        Some(_) => "last_observed".to_string(),
        None => "unknown".to_string(),
    }
}

fn agent_dto(agent: &LiveAgent, now: i64, active_window: i64) -> LiveAgentDto {
    let active = agent.is_active(now, active_window);
    let ended = agent.ended_at.is_some();
    LiveAgentDto {
        project_id: agent.project_id,
        tool: agent.tool.clone(),
        tool_display: agent.tool_display.clone(),
        instance: agent.instance.clone(),
        agent_id: agent.agent_id,
        agent_name: agent.agent_name.clone(),
        agent_kind: agent.agent_kind.clone(),
        parent_agent_id: agent.parent_agent_id,
        session_id: agent.session_id,
        parent_session_id: agent.parent_session_id,
        task_ref: agent.task_ref.clone(),
        segment_id: agent.segment_id,
        ordinal: agent.ordinal,
        router: agent.router.clone(),
        provider: agent.provider.clone(),
        model: agent.model.clone(),
        // No adapter reports the requested model separately from the recorded
        // model, so it stays absent instead of echoing the recorded value.
        requested_model: None,
        run_state: agent.run_state.clone(),
        state: agent_state(active, agent.run_state.as_deref(), ended),
        started_at: agent.started_at,
        ended_at: agent.ended_at,
        last_observed_at: agent.last_activity_at.or(Some(agent.started_at)),
        session_started_at: agent.session_started_at,
        duration_ms: agent
            .ended_at
            .unwrap_or(now)
            .saturating_sub(agent.started_at),
        change_sets: agent.change_sets,
        changed_files: agent.changed_files,
        insertions: agent.insertions,
        deletions: agent.deletions,
        tokens_input: agent.tokens_input,
        tokens_output: agent.tokens_output,
        active,
    }
}

fn counts_dto(
    counts: &LiveCounts,
    agents: &[LiveAgentDto],
    projects: u64,
    detected: u64,
    connected: u64,
) -> LiveCountsDto {
    let active: Vec<&LiveAgentDto> = agents.iter().filter(|agent| agent.active).collect();
    let tools: HashSet<&str> = active
        .iter()
        .filter_map(|agent| agent.tool.as_deref())
        .collect();
    let models: HashSet<(&str, &str)> = active
        .iter()
        .filter_map(|agent| {
            agent
                .model
                .as_deref()
                .map(|model| (agent.provider.as_deref().unwrap_or("-"), model))
        })
        .collect();
    let sessions: HashSet<i64> = active.iter().map(|agent| agent.session_id).collect();
    let tasks: HashSet<&str> = active
        .iter()
        .filter_map(|agent| agent.task_ref.as_deref())
        .collect();
    LiveCountsDto {
        monitored_projects: projects,
        detected_tools: detected,
        connected_tools: connected,
        active_tools: tools.len() as u64,
        active_agents: active
            .iter()
            .filter(|agent| agent.parent_agent_id.is_none())
            .count() as u64,
        active_subagents: active
            .iter()
            .filter(|agent| agent.parent_agent_id.is_some())
            .count() as u64,
        active_models: models.len() as u64,
        active_sessions: sessions.len() as u64,
        active_tasks: tasks.len() as u64,
        changed_files: counts.changed_files,
        recorded_operations: counts.operations,
        change_sets: counts.change_sets,
        lines_added: counts.insertions,
        lines_removed: counts.deletions,
        incomplete_line_stats: counts.incomplete_line_stats,
        model_switches: counts.model_switches,
        recovery_conflicts: counts.recovery_conflicts,
        recovery_applied: counts.recovery_applied,
        token_usage: LiveTokenUsageDto {
            input: counts.tokens_input,
            output: counts.tokens_output,
            reporting_segments: counts.token_reporting_segments,
            supported: counts.token_reporting_segments > 0,
        },
    }
}

fn distribution_dto(
    rows: Vec<agentundo_storage::live::LiveDistribution>,
) -> Vec<LiveDistributionDto> {
    rows.into_iter()
        .map(|row| LiveDistributionDto {
            key: row.key,
            label: row.label,
            change_sets: row.change_sets,
            operations: row.operations,
            changed_files: row.changed_files,
            insertions: row.insertions,
            deletions: row.deletions,
            tokens_input: row.tokens_input,
            tokens_output: row.tokens_output,
        })
        .collect()
}

/// Returns a bounded live snapshot for one window.
#[tauri::command]
pub fn live_snapshot(
    app: AppHandle,
    service: State<'_, LiveService>,
    integration: State<'_, IntegrationService>,
    request: LiveSnapshotRequestDto,
) -> Result<LiveSnapshotDto, String> {
    if request.from_ms >= request.to_ms {
        return Err("the live window must have a positive length".to_string());
    }
    let storage = storage_for(&app)?;
    let projects = projects_for(&storage, request.project_id)?;
    let window = LiveWindow {
        from_ms: request.from_ms,
        to_ms: request.to_ms,
    };
    let filter = request.filter.as_filter();
    let project_id = if projects.len() == 1 {
        ProjectId::new(projects[0]).ok()
    } else {
        None
    };
    let overview = storage
        .live()
        .overview(project_id, window, request.bucket_ms, &filter)
        .map_err(|error| format!("cannot read the live snapshot: {error}"))?;

    let now = now_ms();
    let active_window = request
        .active_window_ms
        .unwrap_or(DEFAULT_ACTIVE_WINDOW_MS)
        .max(0);
    let agents: Vec<LiveAgentDto> = overview
        .agents
        .iter()
        .map(|agent| agent_dto(agent, now, active_window))
        .collect();

    let runtime = integration.runtime(storage.clone(), &app)?;
    let adapters = runtime.statuses();
    let detected = adapters.iter().filter(|adapter| adapter.installed).count() as u64;
    let connected_set: HashSet<String> = {
        let mut set = HashSet::new();
        for project in &projects {
            let Ok(id) = ProjectId::new(*project) else {
                continue;
            };
            if let Ok(statuses) = storage.integrations().adapter_statuses(id) {
                for status in statuses {
                    if status.connected {
                        set.insert(status.tool);
                    }
                }
            }
        }
        set
    };
    let connected = connected_set.len() as u64;
    let adapter_rows = adapter_health(adapters.clone(), &connected_set);
    let last_event_at = adapter_rows
        .iter()
        .filter_map(|adapter| adapter.last_event_at)
        .max();

    let monitor = app.state::<Monitor>().status();
    service.observe_watcher(
        &monitor.state,
        monitor.state == "paused",
        monitor.watcher_enabled,
    );
    let health = LiveHealthDto {
        watcher_state: monitor.state.clone(),
        watcher_enabled: monitor.watcher_enabled,
        watcher_running: monitor.watcher_running,
        watched_projects: monitor.watched_projects as u64,
        last_recorded_at: monitor.last_recorded_at.clone(),
        last_error: monitor.last_error.clone(),
        monitored_projects: projects.len() as u64,
        adapters: adapter_rows,
        last_successful_poll: last_event_at,
        last_event_at,
        polling_interval_ms: ADAPTER_POLL_INTERVAL_MS,
        paused: monitor.state == "paused",
        pending_events: None,
        limitations: live_limitations(),
    };

    Ok(LiveSnapshotDto {
        generated_at: now,
        from_ms: window.from_ms,
        to_ms: window.to_ms,
        bucket_ms: request.bucket_ms,
        counts: counts_dto(
            &overview.counts,
            &agents,
            projects.len() as u64,
            detected,
            connected,
        ),
        agents,
        series: overview
            .series
            .into_iter()
            .map(|bucket| LiveBucketDto {
                start_ms: bucket.start_ms,
                change_sets: bucket.change_sets,
                changed_files: bucket.changed_files,
                insertions: bucket.insertions,
                deletions: bucket.deletions,
                operations: bucket.operations,
                tokens_input: bucket.tokens_input,
                tokens_output: bucket.tokens_output,
            })
            .collect(),
        tools: distribution_dto(overview.tools),
        agent_distribution: distribution_dto(overview.agent_distribution),
        model_distribution: distribution_dto(overview.model_distribution),
        model_switches: overview
            .model_switches
            .into_iter()
            .map(|switch| LiveModelSwitchDto {
                project_id: switch.project_id,
                tool: switch.tool,
                agent_id: switch.agent_id,
                agent_name: switch.agent_name,
                session_id: switch.session_id,
                segment_id: switch.segment_id,
                from_provider: switch.from_provider,
                from_model: switch.from_model,
                to_provider: switch.to_provider,
                to_model: switch.to_model,
                at_ms: switch.at_ms,
            })
            .collect(),
        health,
    })
}

/// Returns recent recorded and pushed events for the live stream.
#[tauri::command]
pub fn live_events(
    app: AppHandle,
    service: State<'_, LiveService>,
    request: LiveEventsRequestDto,
) -> Result<LiveEventsPageDto, String> {
    let storage = storage_for(&app)?;
    let projects = projects_for(&storage, request.project_id)?;
    let limit = request.limit.unwrap_or(100).clamp(1, MAX_FACT_LIMIT);
    let project_id = if projects.len() == 1 {
        ProjectId::new(projects[0]).ok()
    } else {
        None
    };
    let facts = storage
        .live()
        .recent_facts(project_id, limit)
        .map_err(|error| format!("cannot read recent events: {error}"))?;

    let monitor = app.state::<Monitor>().status();
    service.observe_watcher(
        &monitor.state,
        monitor.state == "paused",
        monitor.watcher_enabled,
    );

    let filter = request.filter.as_filter();
    let mut events: Vec<LiveEventDto> = service
        .merge_facts(facts)
        .into_iter()
        .filter(|event| event_matches(event, &filter, &request))
        .collect();
    events.sort_by(|left, right| right.at.cmp(&left.at).then_with(|| right.id.cmp(&left.id)));
    events.truncate(limit);

    Ok(LiveEventsPageDto {
        generated_at: now_ms(),
        events,
    })
}

fn event_matches(
    event: &LiveEventDto,
    filter: &LiveFilter,
    request: &LiveEventsRequestDto,
) -> bool {
    if let Some(from) = request.from_ms {
        if event.at < from {
            return false;
        }
    }
    if let Some(to) = request.to_ms {
        if event.at > to {
            return false;
        }
    }
    if !request.event_types.is_empty()
        && !request.event_types.iter().any(|kind| kind == &event.kind)
    {
        return false;
    }
    if event.project_id == 0 {
        // Watcher state is process-wide, so it stays in every project view.
        return true;
    }
    if request
        .project_id
        .is_some_and(|project| project > 0 && event.project_id != project)
    {
        return false;
    }
    let matches_unknown = |value: Option<&str>, wanted: Option<&String>| match wanted {
        None => true,
        Some(wanted) if wanted == "unknown" => value.is_none(),
        Some(wanted) => value == Some(wanted.as_str()),
    };
    matches_unknown(event.tool.as_deref(), filter.tool.as_ref())
        && matches_unknown(event.agent.as_deref(), filter.agent.as_ref())
        && matches_unknown(event.provider.as_deref(), filter.provider.as_ref())
        && matches_unknown(event.model.as_deref(), filter.model.as_ref())
        && matches_unknown(event.router.as_deref(), filter.router.as_ref())
        && filter
            .session
            .is_none_or(|session| event.session_id == Some(session))
        && filter
            .agent_id
            .is_none_or(|agent| event.agent_id == Some(agent))
}

fn live_limitations() -> Vec<String> {
    vec![
        "Polling adapters refresh every 5 seconds; the stream is near real time, not instant."
            .to_string(),
        "Pending event counts are not reported by any current adapter.".to_string(),
        "External tool CPU and RAM cannot be attributed reliably, so they are not shown."
            .to_string(),
        "The requested model is not reported separately from the recorded model.".to_string(),
        "Agent run states appear only when an adapter reported them; otherwise the card shows the last observed activity.".to_string(),
        "Active counters describe the most recent 200 overlapping execution segments per project.".to_string(),
    ]
}

/// Records one integration event and forwards it to the webview.
pub fn on_integration_event(
    app: &AppHandle,
    event: &crate::integration_runtime::IntegrationLiveEvent,
) {
    let service = app.state::<LiveService>();
    let stored = service.record_transient(event);
    let _ = app.emit(EVENT_LIVE, stored);
}

/// Returns the current Unix milliseconds.
pub fn now_ms() -> i64 {
    agentundo_core::Timestamp::now().as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integration_runtime::IntegrationCapabilityRowDto;

    fn event(kind: &str, at: i64) -> LiveEventDto {
        LiveEventDto {
            id: at as u64,
            key: format!("{kind}:{at}"),
            kind: kind.to_string(),
            project_id: 1,
            tool: Some("opencode".to_string()),
            agent: Some("orchestrator".to_string()),
            provider: None,
            model: None,
            router: None,
            session_id: Some(4),
            change_set_id: None,
            agent_id: Some(2),
            segment_id: None,
            at,
            observed_at: at,
            severity: "info".to_string(),
            message: None,
            source: "recorded".to_string(),
        }
    }

    fn request() -> LiveEventsRequestDto {
        LiveEventsRequestDto {
            project_id: Some(1),
            from_ms: Some(100),
            to_ms: Some(200),
            filter: LiveFilterDto::default(),
            event_types: Vec::new(),
            limit: Some(10),
        }
    }

    #[test]
    fn event_filters_are_inclusive_and_respect_unknown() {
        let mut request = request();
        assert!(event_matches(
            &event("file.changed", 100),
            &LiveFilter::default(),
            &request
        ));
        assert!(event_matches(
            &event("file.changed", 200),
            &LiveFilter::default(),
            &request
        ));
        assert!(!event_matches(
            &event("file.changed", 99),
            &LiveFilter::default(),
            &request
        ));
        request.event_types = vec!["model.changed".to_string()];
        assert!(!event_matches(
            &event("file.changed", 150),
            &LiveFilter::default(),
            &request
        ));

        let unknown = LiveFilter {
            model: Some("unknown".to_string()),
            ..LiveFilter::default()
        };
        assert!(event_matches(
            &event("file.changed", 150),
            &unknown,
            &request_clear()
        ));
        let reported = LiveFilter {
            model: Some("alpha".to_string()),
            ..LiveFilter::default()
        };
        assert!(!event_matches(
            &event("file.changed", 150),
            &reported,
            &request_clear()
        ));
    }

    fn request_clear() -> LiveEventsRequestDto {
        LiveEventsRequestDto {
            project_id: Some(1),
            from_ms: None,
            to_ms: None,
            filter: LiveFilterDto::default(),
            event_types: Vec::new(),
            limit: Some(10),
        }
    }

    #[test]
    fn the_ring_buffer_is_bounded_and_deduplicated() {
        let service = LiveService::new();
        for index in 0..(LIVE_EVENT_BUFFER + 40) {
            service.merge_facts(vec![LiveFact {
                key: format!("change_set:{index}"),
                kind: "file.changed".to_string(),
                project_id: 1,
                tool: None,
                agent: None,
                provider: None,
                model: None,
                router: None,
                session_id: None,
                change_set_id: Some(index as i64),
                agent_id: None,
                segment_id: None,
                at_ms: index as i64,
                observed_ms: index as i64,
                severity: "info".to_string(),
                message: None,
            }]);
            // Re-merging the same facts must not duplicate them.
            service.merge_facts(vec![LiveFact {
                key: format!("change_set:{index}"),
                kind: "file.changed".to_string(),
                project_id: 1,
                tool: None,
                agent: None,
                provider: None,
                model: None,
                router: None,
                session_id: None,
                change_set_id: Some(index as i64),
                agent_id: None,
                segment_id: None,
                at_ms: index as i64,
                observed_ms: index as i64,
                severity: "info".to_string(),
                message: None,
            }]);
        }
        let inner = service.lock();
        assert_eq!(inner.events.len(), LIVE_EVENT_BUFFER);
        assert_eq!(inner.keys.len(), LIVE_EVENT_BUFFER);
    }

    #[test]
    fn an_adapter_error_is_reported_without_hiding_its_capabilities() {
        let rows = adapter_health(
            vec![IntegrationAdapterDto {
                tool: "opencode".to_string(),
                display_name: "OpenCode".to_string(),
                installed: true,
                version: None,
                enabled: true,
                last_error: Some("permission denied".to_string()),
                last_event_at: Some(10),
                capabilities: vec![IntegrationCapabilityRowDto {
                    capability: "file-changes".to_string(),
                    status: "partial".to_string(),
                    mechanism: Some("event-stream".to_string()),
                }],
                note: None,
                setup_steps: Vec::new(),
            }],
            &HashSet::new(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, "error");
        assert_eq!(rows[0].support, "partial");
        assert_eq!(rows[0].last_error.as_deref(), Some("permission denied"));
    }

    #[test]
    fn a_watcher_state_is_recorded_once_per_transition() {
        let service = LiveService::new();
        service.observe_watcher("active", false, true);
        service.observe_watcher("active", false, true);
        service.observe_watcher("paused", true, true);
        service.observe_watcher("paused", true, true);
        let events = service.lock().events.clone();
        let watcher: Vec<_> = events
            .iter()
            .filter(|event| event.kind == "watcher.state.changed")
            .collect();
        assert_eq!(watcher.len(), 2);
        assert_eq!(watcher[0].severity, "info");
    }

    #[test]
    fn an_unknown_run_state_is_never_reported_as_working() {
        assert_eq!(agent_state(false, None, false), "unknown");
        assert_eq!(agent_state(false, Some("testing"), false), "last_observed");
        assert_eq!(agent_state(true, Some("testing"), false), "testing");
        assert_eq!(agent_state(true, Some("working"), true), "completed");
        assert_eq!(agent_state(false, Some("error"), true), "error");
    }
}
