// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: integration_runtime.rs
// Author: Ahmet Kiremitci
// Description: Background polling of independent tool adapters and live events

//! Background integration runtime.
//!
//! Every bundled adapter runs independently. The runtime keeps one cursor per
//! `(project, adapter)` pair, polls on a fixed interval, submits neutral events
//! through [`StorageEventSink`], and reports what happened as a live event.
//!
//! ## Failure isolation
//!
//! A missing tool, an unreadable database or a malformed record is recorded as
//! that adapter's error. The other adapters keep running, and the user can turn
//! the failing one off. No adapter can stop monitoring.
//!
//! ## Consent
//!
//! Nothing here writes a tool's configuration, installs a plugin or asks a tool
//! for anything beyond its own local, read-only files. Enabling an adapter only
//! allows AgentUndo to read what the tool already wrote.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::state::AppState;
use agentundo_core::integration::{AdapterCapability, AdapterEvent, AdapterEventKind, EventSink};
use agentundo_core::ProjectRepository;
use agentundo_core::{Project, ProjectId, Timestamp};
use agentundo_integrations::poller::{bundled_adapters, AdapterRuntime};
use agentundo_integrations::{PollContext, ToolAdapter};
use agentundo_storage::{Storage, StorageEventSink};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

/// Setting key prefix for one adapter's enabled switch.
const SETTING_PREFIX: &str = "integration.enabled.";

/// Poll interval of the adapters.
const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// Live event name emitted to the webview.
pub const EVENT_INTEGRATION: &str = "agentundo://integration-event";

/// One live event handed to the desktop layer.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationLiveEvent {
    /// Stable event kind such as `session.started` or `file.changed`.
    pub kind: String,
    /// Stable tool key.
    pub tool: String,
    /// Project the event belongs to.
    pub project_id: i64,
    /// Adapter session reference, when the event has one.
    pub session: Option<String>,
    /// Agent name, when reported.
    pub agent: Option<String>,
    /// Router, when reported.
    pub router: Option<String>,
    /// Provider, when reported.
    pub provider: Option<String>,
    /// Model, when reported.
    pub model: Option<String>,
    /// Observation time in Unix milliseconds.
    pub at: i64,
    /// Human readable detail, for errors and notes.
    pub message: Option<String>,
}

/// Capability support shown in the integration management screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SupportLevel {
    /// The adapter reports the fact from a documented source.
    Supported,
    /// The adapter reports part of the fact, with a stated limitation.
    Partial,
    /// The adapter does not report the fact.
    Unsupported,
}

impl SupportLevel {
    /// Wire spelling.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Partial => "partial",
            Self::Unsupported => "unsupported",
        }
    }
}

/// One capability row of the matrix.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationCapabilityRowDto {
    /// Stable capability key.
    pub capability: String,
    /// `supported`, `partial` or `unsupported`.
    pub status: String,
    /// How the adapter learns it, when supported.
    pub mechanism: Option<String>,
}

/// One adapter as shown in the integration management screen.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationAdapterDto {
    /// Stable tool key.
    pub tool: String,
    /// Display name.
    pub display_name: String,
    /// Whether the tool was detected.
    pub installed: bool,
    /// Reported version, when known.
    pub version: Option<String>,
    /// Whether the adapter is enabled.
    pub enabled: bool,
    /// Last adapter error, when one occurred.
    pub last_error: Option<String>,
    /// Time of the last event in Unix milliseconds.
    pub last_event_at: Option<i64>,
    /// Every capability, with its honest support level.
    pub capabilities: Vec<IntegrationCapabilityRowDto>,
    /// Short limitation note from detection.
    pub note: Option<String>,
    /// Steps the user may take to make the adapter useful.
    pub setup_steps: Vec<String>,
}

/// Callback that receives live events from the polling thread.
type LiveNotifier = Arc<dyn Fn(IntegrationLiveEvent) + Send + Sync>;

/// One runtime record: a project and an adapter.
struct ProjectAdapter {
    project: Project,
    runtime: AdapterRuntime,
    was_detected: bool,
}

struct Inner {
    adapters: Vec<ProjectAdapter>,
    enabled: Vec<(String, bool)>,
    stop: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
    sender: Option<mpsc::Sender<()>>,
    last_error: Option<String>,
}

/// Handle to the background integration runtime.
#[derive(Clone)]
pub struct IntegrationRuntime {
    inner: Arc<Mutex<Inner>>,
    storage: Storage,
    notifier: Arc<Mutex<Option<LiveNotifier>>>,
}

impl IntegrationRuntime {
    /// Creates a runtime over the given storage.
    pub fn new(storage: Storage) -> Self {
        let enabled = enabled_map(&storage);
        Self {
            inner: Arc::new(Mutex::new(Inner {
                adapters: Vec::new(),
                enabled,
                stop: None,
                handle: None,
                sender: None,
                last_error: None,
            })),
            storage,
            notifier: Arc::new(Mutex::new(None)),
        }
    }

    /// Sets the callback that receives live events.
    pub fn set_notifier(&self, notifier: LiveNotifier) {
        if let Ok(mut slot) = self.notifier.lock() {
            *slot = Some(notifier);
        }
    }

    /// Starts the polling thread when it is not already running.
    pub fn start(&self) {
        let mut inner = self.lock();
        if inner.handle.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let shared = self.clone();
        let thread_stop = stop.clone();
        let (sender, receiver) = mpsc::channel::<()>();
        let handle = thread::spawn(move || loop {
            if thread_stop.load(Ordering::SeqCst) {
                break;
            }
            shared.poll_once();
            match receiver.recv_timeout(POLL_INTERVAL) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        });
        inner.stop = Some(stop);
        inner.handle = Some(handle);
        inner.sender = Some(sender);
    }

    /// Stops the polling thread.
    ///
    /// The lock is released before the join: the polling thread takes the same
    /// lock inside `poll_once`, so waiting for it while holding the guard would
    /// deadlock.
    pub fn stop(&self) {
        let (stop, handle, sender) = {
            let mut inner = self.lock();
            (inner.stop.take(), inner.handle.take(), inner.sender.take())
        };
        if let Some(stop) = stop {
            stop.store(true, Ordering::SeqCst);
        }
        // Wake the thread out of its timed wait before joining it.
        if let Some(sender) = sender {
            let _ = sender.send(());
        }
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }

    /// Reports whether the polling thread is currently running.
    ///
    /// Used by diagnostics and by the regression test that proves a dropped
    /// clone cannot stop the shared thread.
    pub fn is_running(&self) -> bool {
        let inner = self.lock();
        let Some(stop) = inner.stop.as_ref() else {
            return false;
        };
        inner.handle.is_some() && !stop.load(Ordering::SeqCst)
    }

    /// Enables or disables one adapter and persists the choice.
    pub fn set_enabled(&self, tool: &str, enabled: bool) -> Result<(), String> {
        self.storage
            .settings()
            .set(
                &format!("{SETTING_PREFIX}{tool}"),
                if enabled { "true" } else { "false" },
            )
            .map_err(|error| format!("cannot persist the adapter switch: {error}"))?;
        let mut inner = self.lock();
        if let Some(entry) = inner.enabled.iter_mut().find(|(key, _)| key == tool) {
            entry.1 = enabled;
        } else {
            inner.enabled.push((tool.to_owned(), enabled));
        }
        for adapter in inner
            .adapters
            .iter_mut()
            .filter(|adapter| adapter.runtime.key() == tool)
        {
            adapter.runtime.set_enabled(enabled);
        }
        Ok(())
    }

    /// Returns the management view of every bundled adapter.
    pub fn statuses(&self) -> Vec<IntegrationAdapterDto> {
        self.ensure_project_adapters();
        let inner = self.lock();
        let mut statuses = Vec::new();
        for adapter in &inner.adapters {
            if statuses
                .iter()
                .any(|status: &IntegrationAdapterDto| status.tool == adapter.runtime.key())
            {
                continue;
            }
            statuses.push(adapter_dto(adapter));
        }
        // An adapter whose project list is empty still appears, so the user can
        // enable it before a project exists.
        for probe in bundled_adapters() {
            let key = probe.key();
            if statuses.iter().any(|status| status.tool == key) {
                continue;
            }
            let enabled = enabled_for(&inner, key);
            let home = home_dir();
            let detection = home
                .as_deref()
                .map(|home| probe.detect(home))
                .unwrap_or_default();
            statuses.push(IntegrationAdapterDto {
                tool: key.to_owned(),
                display_name: probe.descriptor().display_name().to_owned(),
                installed: detection.installed,
                version: detection.version,
                enabled,
                last_error: None,
                last_event_at: None,
                capabilities: capability_rows(&*probe),
                note: detection.note,
                setup_steps: setup_steps(key),
            });
        }
        statuses
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn notify(&self, event: IntegrationLiveEvent) {
        let callback = self.notifier.lock().ok().and_then(|slot| slot.clone());
        if let Some(callback) = callback {
            callback(event);
        }
    }

    /// Makes sure one runtime exists per active project and adapter.
    fn ensure_project_adapters(&self) {
        let projects = match self.storage.projects().list() {
            Ok(projects) => projects,
            Err(error) => {
                self.lock().last_error = Some(format!("cannot list projects: {error}"));
                return;
            }
        };
        let Some(home) = home_dir() else {
            return;
        };
        let mut inner = self.lock();
        for project in projects {
            for adapter in bundled_adapters() {
                let key = adapter.key();
                if inner.adapters.iter().any(|existing| {
                    existing.project.id == project.id && existing.runtime.key() == key
                }) {
                    continue;
                }
                let enabled = enabled_for(&inner, key);
                let mut runtime = AdapterRuntime::new(adapter, &home, enabled);
                let was_detected = runtime.detection().installed;
                // Resume the adapter where the previous process stopped, so a
                // restart neither replays old records nor counts tokens twice.
                let integrations = self.storage.integrations();
                let at = Timestamp::now();
                if let Ok(tool) = integrations.ensure_tool(&runtime.descriptor(), at) {
                    if let Ok(Some(cursor)) = integrations.adapter_cursor(project.id, tool) {
                        runtime.load_cursor_json(Some(&cursor));
                    }
                }
                inner.adapters.push(ProjectAdapter {
                    project: project.clone(),
                    runtime,
                    was_detected,
                });
            }
        }
    }

    /// Runs one poll cycle across every project and adapter.
    pub fn poll_once(&self) {
        self.ensure_project_adapters();
        let Some(home) = home_dir() else {
            return;
        };
        let projects: Vec<(ProjectId, PathBuf, Project)> = {
            let inner = self.lock();
            inner
                .adapters
                .iter()
                .map(|adapter| {
                    (
                        adapter.project.id,
                        adapter.project.root.clone(),
                        adapter.project.clone(),
                    )
                })
                .collect()
        };
        for (project_id, root, project) in projects {
            let descriptors: Vec<(
                &'static str,
                agentundo_core::integration::ToolDescriptor,
                bool,
            )> = {
                let inner = self.lock();
                inner
                    .adapters
                    .iter()
                    .filter(|adapter| adapter.project.id == project_id)
                    .map(|adapter| {
                        (
                            adapter.runtime.key(),
                            adapter.runtime.descriptor(),
                            adapter.runtime.enabled(),
                        )
                    })
                    .collect()
            };
            for (tool, descriptor, enabled) in descriptors {
                if !enabled {
                    continue;
                }
                let (result, cursor) = {
                    let mut inner = self.lock();
                    let Some(adapter) = inner.adapters.iter_mut().find(|adapter| {
                        adapter.project.id == project_id && adapter.runtime.key() == tool
                    }) else {
                        continue;
                    };
                    let now = Timestamp::now();
                    let context = PollContext {
                        project: project_id,
                        root: &root,
                        home: &home,
                        now,
                    };
                    let detected = adapter.runtime.detection().installed;
                    let result = adapter
                        .runtime
                        .poll(&context)
                        .map_err(|error| error.to_string());
                    let cursor = adapter.runtime.cursor_json();
                    if detected != adapter.was_detected {
                        adapter.was_detected = detected;
                        drop(inner);
                        self.notify(IntegrationLiveEvent {
                            kind: if detected {
                                "tool.connected"
                            } else {
                                "tool.disconnected"
                            }
                            .to_string(),
                            tool: tool.to_string(),
                            project_id: project_id.get(),
                            session: None,
                            agent: None,
                            router: None,
                            provider: None,
                            model: None,
                            at: now.as_millis(),
                            message: None,
                        });
                        inner = self.lock();
                    }
                    (result, cursor)
                };

                let integrations = self.storage.integrations();
                let tool_record = integrations.ensure_tool(&descriptor, Timestamp::now()).ok();
                // The cursor is the adapter's watermark: saving it is the point
                // where a poll is declared consumed. A failed submission must
                // therefore keep the previous cursor, otherwise the change it
                // describes is gone for good. Retrying is safe because every
                // recorded event carries a deduplication key.
                let mut consumed = true;
                match result {
                    Ok(events) => {
                        if events.is_empty() {
                            if let Some(tool) = tool_record {
                                let _ = integrations.save_adapter_cursor(
                                    project_id,
                                    tool,
                                    &cursor,
                                    Timestamp::now(),
                                );
                            }
                            continue;
                        }
                        let sink = StorageEventSink::new(
                            self.storage.clone(),
                            &project,
                            descriptor.clone(),
                        );
                        for event in events {
                            let live = live_event(project_id, tool, &event, "observed", None);
                            match sink.submit(event) {
                                Ok(outcome) => {
                                    if let Some(tool_id) = integrations
                                        .tool(
                                            &agentundo_core::integration::ToolKey::new(tool)
                                                .expect("bundled key"),
                                        )
                                        .ok()
                                        .flatten()
                                        .map(|record| record.id)
                                    {
                                        let _ = integrations.record_adapter_status(
                                            project_id,
                                            tool_id,
                                            "",
                                            true,
                                            Some(
                                                Timestamp::from_millis(live.at)
                                                    .unwrap_or_else(|_| Timestamp::now()),
                                            ),
                                            None,
                                            Timestamp::now(),
                                        );
                                    }
                                    self.notify(live);
                                    if !matches!(
                                        outcome,
                                        agentundo_core::integration::IngestOutcome::Applied
                                    ) {
                                        self.notify(IntegrationLiveEvent {
                                            kind: "operation.recorded".to_string(),
                                            tool: tool.to_string(),
                                            project_id: project_id.get(),
                                            session: None,
                                            agent: None,
                                            router: None,
                                            provider: None,
                                            model: None,
                                            at: Timestamp::now().as_millis(),
                                            message: None,
                                        });
                                    }
                                }
                                Err(error) => {
                                    consumed = false;
                                    self.notify(IntegrationLiveEvent {
                                        kind: "adapter.error".to_string(),
                                        tool: tool.to_string(),
                                        project_id: project_id.get(),
                                        session: None,
                                        agent: None,
                                        router: None,
                                        provider: None,
                                        model: None,
                                        at: Timestamp::now().as_millis(),
                                        message: Some(error.to_string()),
                                    });
                                }
                            }
                        }
                        if consumed {
                            if let Some(tool) = tool_record {
                                let _ = integrations.save_adapter_cursor(
                                    project_id,
                                    tool,
                                    &cursor,
                                    Timestamp::now(),
                                );
                            }
                        }
                    }
                    Err(error) => {
                        if let Some(tool_id) = integrations
                            .tool(
                                &agentundo_core::integration::ToolKey::new(tool)
                                    .expect("bundled key"),
                            )
                            .ok()
                            .flatten()
                            .map(|record| record.id)
                        {
                            let _ = integrations.record_adapter_status(
                                project_id,
                                tool_id,
                                "",
                                false,
                                None,
                                Some(&error),
                                Timestamp::now(),
                            );
                        }
                        self.notify(IntegrationLiveEvent {
                            kind: "adapter.error".to_string(),
                            tool: tool.to_string(),
                            project_id: project_id.get(),
                            session: None,
                            agent: None,
                            router: None,
                            provider: None,
                            model: None,
                            at: Timestamp::now().as_millis(),
                            message: Some(error),
                        });
                    }
                }
            }
        }
    }
}

/// Lazily started holder of the integration runtime.
///
/// The runtime needs an open storage handle. Storage is opened on first use, so
/// the service starts the polling thread the first time it can and never blocks
/// the window from appearing when the data directory is temporarily broken.
pub struct IntegrationService {
    runtime: Mutex<Option<IntegrationRuntime>>,
}

impl IntegrationService {
    /// Creates an unstarted service.
    pub fn new() -> Self {
        Self {
            runtime: Mutex::new(None),
        }
    }

    /// Returns the running runtime, starting it when necessary.
    pub fn runtime(&self, storage: Storage, app: &AppHandle) -> Result<IntegrationRuntime, String> {
        let mut slot = self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(runtime) = slot.as_ref() {
            return Ok(runtime.clone());
        }
        let runtime = IntegrationRuntime::new(storage);
        let handle = app.clone();
        runtime.set_notifier(Arc::new(move |event| {
            // The live screen receives the same push with a stable dedup key,
            // and the integration screen keeps its existing event name.
            crate::live::on_integration_event(&handle, &event);
            let _ = handle.emit(EVENT_INTEGRATION, event);
        }));
        runtime.start();
        *slot = Some(runtime.clone());
        Ok(runtime)
    }

    /// Stops polling if it was running.
    pub fn shutdown(&self) {
        let runtime = {
            let mut slot = self
                .runtime
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            slot.take()
        };
        if let Some(runtime) = runtime {
            runtime.stop();
        }
    }
}

impl Default for IntegrationService {
    fn default() -> Self {
        Self::new()
    }
}

/// Starts the integration runtime during application setup when storage is ready.
///
/// A failure here is not fatal: the integration screen calls the same path and
/// reports the error, and every other part of AgentUndo keeps working.
pub fn initialise(app: &AppHandle) {
    let storage = {
        let state = app.state::<AppState>();
        let Ok(storage) = state.storage() else {
            return;
        };
        storage.clone()
    };
    let _ = app.state::<IntegrationService>().runtime(storage, app);
}

/// Returns the management view of every bundled adapter.
#[tauri::command]
pub fn integration_status(
    app: AppHandle,
    service: State<'_, IntegrationService>,
) -> Result<Vec<IntegrationAdapterDto>, String> {
    let storage = app.state::<AppState>().storage()?.clone();
    Ok(service.runtime(storage, &app)?.statuses())
}

/// Enables or disables one adapter without touching any other.
#[tauri::command]
pub async fn integration_set_enabled(
    app: AppHandle,
    tool: String,
    enabled: bool,
) -> Result<Vec<IntegrationAdapterDto>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let storage = app.state::<AppState>().storage()?.clone();
        let service = app.state::<IntegrationService>();
        let runtime = service.runtime(storage, &app)?;
        runtime.set_enabled(&tool, enabled)?;
        Ok(runtime.statuses())
    })
    .await
    .map_err(|error| format!("the adapter switch did not complete: {error}"))?
}

fn live_event(
    project: ProjectId,
    tool: &str,
    event: &AdapterEvent,
    kind: &str,
    message: Option<String>,
) -> IntegrationLiveEvent {
    let mut live = IntegrationLiveEvent {
        kind: kind.to_string(),
        tool: tool.to_string(),
        project_id: project.get(),
        session: Some(event.session.as_str().to_owned()),
        agent: None,
        router: None,
        provider: None,
        model: None,
        at: event.at.as_millis(),
        message,
    };
    match &event.kind {
        AdapterEventKind::SessionStarted { agent, .. } => {
            live.kind = "session.started".to_string();
            live.agent = agent.as_ref().map(|agent| agent.name().to_owned());
        }
        AdapterEventKind::SessionEnded => live.kind = "session.ended".to_string(),
        AdapterEventKind::ChangesObserved { operation, .. } => {
            live.kind = "file.changed".to_string();
            live.router = operation.model.router().map(str::to_owned);
            live.provider = operation.model.provider().map(str::to_owned);
            live.model = operation.model.model().map(str::to_owned);
        }
        AdapterEventKind::ModelChanged(model) => {
            live.kind = "model.changed".to_string();
            live.router = model.router().map(str::to_owned);
            live.provider = model.provider().map(str::to_owned);
            live.model = model.model().map(str::to_owned);
        }
        AdapterEventKind::AgentChanged(agent) => {
            live.kind = "agent.started".to_string();
            live.agent = Some(agent.name().to_owned());
        }
        AdapterEventKind::RunStateChanged(state) => {
            live.kind = match state {
                agentundo_core::integration::RunState::Working => "task.started",
                agentundo_core::integration::RunState::Completed => "task.completed",
                agentundo_core::integration::RunState::Error => "task.failed",
                _ => "run.state.changed",
            }
            .to_string();
        }
        AdapterEventKind::UsageReported(_) => live.kind = "usage.reported".to_string(),
        AdapterEventKind::OperationRecorded(_) => live.kind = "operation.applied".to_string(),
    }
    live
}

// Every handle to the runtime is a clone sharing one inner state, and the polling
// thread itself holds a clone. Stopping belongs to the explicit shutdown paths
// (application exit) only: a `Drop` here would run on every temporary clone and
// kill the shared polling thread the moment a command returned.
fn enabled_map(storage: &Storage) -> Vec<(String, bool)> {
    bundled_adapters()
        .iter()
        .map(|adapter| {
            let key = adapter.key();
            let enabled = storage
                .settings()
                .get_bool(&format!("{SETTING_PREFIX}{key}"))
                .ok()
                .flatten()
                .unwrap_or(true);
            (key.to_owned(), enabled)
        })
        .collect()
}

fn enabled_for(inner: &Inner, key: &str) -> bool {
    inner
        .enabled
        .iter()
        .find(|(tool, _)| tool == key)
        .map(|(_, enabled)| *enabled)
        .unwrap_or(true)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn adapter_dto(adapter: &ProjectAdapter) -> IntegrationAdapterDto {
    let detection = adapter.runtime.detection();
    IntegrationAdapterDto {
        tool: adapter.runtime.key().to_owned(),
        display_name: adapter.runtime.descriptor().display_name().to_owned(),
        installed: detection.installed,
        version: detection.version.clone(),
        enabled: adapter.runtime.enabled(),
        last_error: adapter.runtime.last_error().map(str::to_owned),
        last_event_at: adapter.runtime.last_event_at().map(|at| at.as_millis()),
        capabilities: capability_rows_for(&adapter.runtime.descriptor(), adapter.runtime.key()),
        note: detection.note.clone(),
        setup_steps: setup_steps(adapter.runtime.key()),
    }
}

fn capability_rows(adapter: &dyn ToolAdapter) -> Vec<IntegrationCapabilityRowDto> {
    capability_rows_for(&adapter.descriptor(), adapter.key())
}

fn capability_rows_for(
    descriptor: &agentundo_core::integration::ToolDescriptor,
    tool: &str,
) -> Vec<IntegrationCapabilityRowDto> {
    let supports = descriptor.capabilities().supports_list();
    AdapterCapability::ALL
        .iter()
        .map(|capability| {
            let supported = supports
                .iter()
                .find(|support| support.capability == *capability);
            let status = match supported {
                None => SupportLevel::Unsupported,
                Some(_) if is_partial(tool, *capability) => SupportLevel::Partial,
                Some(_) => SupportLevel::Supported,
            };
            IntegrationCapabilityRowDto {
                capability: capability.as_str().to_owned(),
                status: status.as_str().to_owned(),
                mechanism: supported.map(|support| support.mechanism.as_str().to_owned()),
            }
        })
        .collect()
}

/// Capabilities the adapter reports only partially.
///
/// This is presentation of a known limitation, never a substitute for data: a
/// partial row still needs a real event to carry the fact.
fn is_partial(tool: &str, capability: AdapterCapability) -> bool {
    match tool {
        "cursor" => matches!(
            capability,
            AdapterCapability::AgentDetection
                | AdapterCapability::SubagentDetection
                | AdapterCapability::ModelDetection
        ),
        "claude-code" => matches!(capability, AdapterCapability::SubagentDetection),
        _ => false,
    }
}

fn setup_steps(tool: &str) -> Vec<String> {
    match tool {
        "opencode" => vec![
            "Open the project once in OpenCode so it creates its local database.".to_string(),
            "Keep AgentUndo running; the adapter reads the database in read-only mode.".to_string(),
        ],
        "codex" => vec![
            "Run codex in this project so it writes a rollout file under ~/.codex/sessions."
                .to_string(),
            "No plugin or configuration change is required.".to_string(),
        ],
        "claude-code" => vec![
            "Run claude in this project so it writes a session file under ~/.claude/projects."
                .to_string(),
            "No hook or configuration change is required.".to_string(),
        ],
        "cursor" => vec![
            "Use Cursor's agent in this project so it writes an agent transcript.".to_string(),
            "Cursor reports file-level evidence only; agent and model details may be partial."
                .to_string(),
        ],
        "antigravity" => vec![
            "Install and open Google Antigravity once so AgentUndo can detect it.".to_string(),
            "Antigravity has no documented machine-readable event source yet, so no events are recorded."
                .to_string(),
        ],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentundo_storage::{DataPaths, Storage};

    fn fixture() -> (tempfile::TempDir, Storage) {
        let temp = tempfile::tempdir().expect("temp");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("paths");
        let storage = Storage::open(paths).expect("opens");
        (temp, storage)
    }

    #[test]
    fn every_capability_has_a_row_and_unknown_tools_are_unsupported() {
        let rows = capability_rows_for(
            &agentundo_integrations::poller::bundled_adapters()[4].descriptor(),
            "antigravity",
        );
        assert_eq!(rows.len(), AdapterCapability::ALL.len());
        assert_eq!(
            rows.iter().filter(|row| row.status == "supported").count(),
            1
        );
    }

    #[test]
    fn disabling_one_adapter_does_not_disable_the_others() {
        let (_temp, storage) = fixture();
        let runtime = IntegrationRuntime::new(storage);
        runtime.set_enabled("opencode", false).expect("persists");
        let statuses = runtime.statuses();
        assert!(
            !statuses
                .iter()
                .find(|status| status.tool == "opencode")
                .expect("opencode")
                .enabled
        );
        assert!(
            statuses
                .iter()
                .find(|status| status.tool == "codex")
                .expect("codex")
                .enabled
        );
    }

    /// The runtime is handed out as clones, so a clone being dropped must not
    /// stop the shared polling thread. Without this guarantee background
    /// tracking stops a moment after the application starts.
    #[test]
    fn dropping_a_clone_keeps_the_polling_thread_running() {
        let (_temp, storage) = fixture();
        let runtime = IntegrationRuntime::new(storage);
        runtime.start();
        assert!(runtime.is_running(), "the thread starts with the runtime");

        let clone = runtime.clone();
        drop(clone);
        assert!(
            runtime.is_running(),
            "dropping a clone must not stop the shared polling thread"
        );

        runtime.stop();
        assert!(!runtime.is_running(), "an explicit stop still works");
    }
}
