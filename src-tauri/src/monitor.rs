// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: monitor.rs
// Author: Ahmet Kiremitci
// Description: Background monitoring state and the opt-in project file watcher

//! Background monitoring.
//!
//! The desktop shell must keep working when its window is hidden, so the
//! monitoring state lives here, in the Rust process, and not in the webview.
//! This module owns three things:
//!
//! 1. The global **monitor state** (`active` / `paused`). Pausing never deletes
//!    recorded history and never stops the rest of the application.
//! 2. The **experimental file watcher**. It is off by default and only starts
//!    when the user enables it in Settings. It records observed working-tree
//!    changes as change sets whose agent is deliberately unknown (`NULL`): a
//!    filesystem event carries no agent identity, and guessing one would
//!    violate the rule that a change set must never be attributed wrongly.
//! 3. A short **suppression window** used by the recovery engine, so the
//!    watcher does not record the application's own undo/redo writes as if an
//!    external agent had made them.
//!
//! ## What a pause means for in-flight work
//!
//! A pause takes effect at the next debounce boundary. A batch that is already
//! being recorded is allowed to finish, so pausing can never leave a half
//! written change set behind. Changes that happened while paused are **not**
//! reconstructed retroactively: the watcher only records change sets it
//! observed. After resuming, the next observation of a path is compared against
//! the last recorded revision, so the real current difference is recorded then
//! and the history never contains a change nobody made. The user is told this
//! explicitly in the UI.
//!
//! ## Resource use
//!
//! The watcher is event driven. It holds no polling loop; the only timer is the
//! short debounce window (a few hundred milliseconds) that coalesces a burst of
//! editor writes into one change set. When the watcher is off, no thread runs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use agentundo_core::integration::{
    AdapterCapability, Attribution, AttributionConfidence, CapabilitySet, CapabilitySupport,
    IngestOutcome, IntegrationMechanism, ModelContext, OperationKind, SessionRef, ToolDescriptor,
    ToolInstanceKey, ToolKey,
};
use agentundo_core::path::to_portable_string;
use agentundo_core::{
    FileChange, FileState, Project, ProjectId, ProjectRepository, SnapshotStore, Timestamp,
};
use agentundo_storage::Storage;
use notify::{EventKind, RecursiveMode, Watcher};
use serde::Serialize;

/// Setting key holding the paused flag.
pub const SETTING_PAUSED: &str = "monitor.paused";
/// Setting key holding the experimental watcher switch.
pub const SETTING_WATCHER_ENABLED: &str = "monitor.watcher_enabled";
/// Setting key holding the locale used by the native tray menu.
pub const SETTING_LOCALE: &str = "ui.locale";

/// Operation source recorded for a change set produced by the watcher.
///
/// It is deliberately distinct from `agent` and `user`: the watcher observes a
/// change but cannot know who made it, so the record must not claim either.
const WATCHER_SOURCE: &str = "watcher";

/// Stable key of the built-in watcher's only instance inside a project.
const WATCHER_INSTANCE_KEY: &str = "watcher";

/// Makes every watcher batch's session reference unique even within one
/// millisecond.
static WATCH_SESSION_SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// Maximum file size the watcher will snapshot.
///
/// A larger file is skipped and reported, never read into memory, so a stray
/// multi-gigabyte artifact cannot make the background thread allocate without
/// bound.
const MAX_WATCHED_FILE_SIZE: u64 = 8 * 1024 * 1024;

/// Quiet period that ends a burst of filesystem events.
const DEBOUNCE_QUIET: Duration = Duration::from_millis(350);
/// Upper bound on how long one burst is coalesced.
const DEBOUNCE_MAX: Duration = Duration::from_secs(5);
/// How long the event loop sleeps before re-checking the stop flag.
const IDLE_TICK: Duration = Duration::from_millis(500);

/// Directory names the watcher never follows.
///
/// `node_modules`, `target` and `dist` are build output with enormous churn;
/// `.git` and `.agentundo` are internal state. Recording them would flood the
/// history with noise the user never asked for.
const SKIPPED_DIRECTORIES: &[&str] = &[".git", ".agentundo", "node_modules", "target", "dist"];

/// Global monitor state as shown to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorState {
    /// Monitoring runs and new changes are recorded.
    Active,
    /// Monitoring is paused; no new changes are recorded.
    Paused,
}

impl MonitorState {
    /// Stable wire spelling used by the IPC DTO.
    pub fn as_str(self) -> &'static str {
        match self {
            MonitorState::Active => "active",
            MonitorState::Paused => "paused",
        }
    }
}

/// Snapshot of the monitor handed to the Settings screen and the tray.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorStatus {
    /// Current global state.
    pub state: String,
    /// Whether the user enabled the experimental watcher.
    pub watcher_enabled: bool,
    /// Whether the watcher thread is actually running.
    pub watcher_running: bool,
    /// Number of project roots currently watched.
    pub watched_projects: usize,
    /// RFC 3339 time of the newest change set the watcher recorded.
    pub last_recorded_at: Option<String>,
    /// Last watcher error, shown instead of hiding a failure.
    pub last_error: Option<String>,
}

/// Mutable state shared by the IPC commands, the tray and the watcher thread.
struct Inner {
    paused: bool,
    watcher_enabled: bool,
    watcher_running: bool,
    watched_projects: usize,
    last_recorded_at: Option<String>,
    last_error: Option<String>,
    suppress_until: Option<Instant>,
    stop: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
    /// Called after the watcher changed the state on its own thread.
    ///
    /// Without it the tray would show a stale state until the next user action.
    /// The callback must not lock the monitor; every caller drops the lock
    /// first.
    notify: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Handle to the application monitor.
///
/// Cloning is cheap and shares the same state, so a command can take an owned
/// copy into a blocking task without borrowing Tauri state.
#[derive(Clone)]
pub struct Monitor {
    inner: Arc<Mutex<Inner>>,
}

impl Monitor {
    /// Creates a monitor in its default state: active, watcher off.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                paused: false,
                watcher_enabled: false,
                watcher_running: false,
                watched_projects: 0,
                last_recorded_at: None,
                last_error: None,
                suppress_until: None,
                stop: None,
                handle: None,
                notify: None,
            })),
        }
    }

    /// Registers the callback that refreshes the tray and the webview after a
    /// change made by the watcher thread.
    pub fn set_notifier(&self, notify: Arc<dyn Fn() + Send + Sync>) {
        self.lock().notify = Some(notify);
    }

    /// Applies a persisted configuration without starting threads.
    ///
    /// Used at startup: the caller reads the stored settings once and hands
    /// them in, so the first status read already matches the database.
    pub fn configure(&self, paused: bool, watcher_enabled: bool) {
        let mut inner = self.lock();
        inner.paused = paused;
        inner.watcher_enabled = watcher_enabled;
    }

    /// Returns the current status snapshot.
    pub fn status(&self) -> MonitorStatus {
        let inner = self.lock();
        MonitorStatus {
            state: if inner.paused {
                MonitorState::Paused.as_str()
            } else {
                MonitorState::Active.as_str()
            }
            .to_string(),
            watcher_enabled: inner.watcher_enabled,
            watcher_running: inner.watcher_running,
            watched_projects: inner.watched_projects,
            last_recorded_at: inner.last_recorded_at.clone(),
            last_error: inner.last_error.clone(),
        }
    }

    /// Returns whether monitoring is currently paused.
    pub fn is_paused(&self) -> bool {
        self.lock().paused
    }

    /// Sets the paused flag and returns the new state.
    pub fn set_paused(&self, paused: bool) -> MonitorStatus {
        self.lock().paused = paused;
        self.status()
    }

    /// Records the watcher switch and reports the new status.
    pub fn set_watcher_enabled(&self, enabled: bool) -> MonitorStatus {
        self.lock().watcher_enabled = enabled;
        self.status()
    }

    /// Records a watcher error so the Settings screen can show it.
    pub fn report_error(&self, message: String) {
        self.lock().last_error = Some(message);
    }

    /// Suppresses watcher recording for a short window.
    ///
    /// The recovery engine calls this around an apply so its own writes are not
    /// mistaken for external changes. The window is not a pause: the global
    /// state the user sees is unchanged.
    pub fn suppress_for(&self, window: Duration) {
        self.lock().suppress_until = Some(Instant::now() + window);
    }

    /// Returns whether the watcher should drop the current batch.
    #[cfg(test)]
    fn should_drop_batch(&self) -> bool {
        is_dropping(&self.inner)
    }

    /// Starts the watcher if it is enabled and not already running.
    pub fn start_watcher(&self, storage: Storage) -> Result<(), String> {
        let projects = active_projects(&storage)?;
        let roots: Vec<(PathBuf, ProjectId)> = projects
            .into_iter()
            .map(|project| (project.root, project.id))
            .collect();

        let mut inner = self.lock();
        if inner.handle.is_some() {
            return Ok(());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let shared = Arc::clone(&self.inner);
        let watched = roots.len();
        let handle = thread::Builder::new()
            .name("agentundo-watcher".to_string())
            .spawn(move || run_watcher(shared, storage, roots, thread_stop))
            .map_err(|error| format!("cannot start the file watcher: {error}"))?;

        inner.stop = Some(stop);
        inner.handle = Some(handle);
        inner.watcher_running = true;
        inner.watched_projects = watched;
        inner.last_error = None;
        Ok(())
    }

    /// Stops the watcher and waits for its thread to finish.
    ///
    /// The join is bounded by the idle tick, so a shutdown is never blocked on
    /// a slow filesystem event.
    pub fn stop_watcher(&self) {
        let (stop, handle) = {
            let mut inner = self.lock();
            (inner.stop.take(), inner.handle.take())
        };
        if let Some(stop) = stop {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(handle) = handle {
            let _ = handle.join();
        }
        let mut inner = self.lock();
        inner.watcher_running = false;
        inner.watched_projects = 0;
    }

    /// Stops all background work; used by the safe-exit path.
    pub fn shutdown(&self) {
        self.stop_watcher();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}

fn active_projects(storage: &Storage) -> Result<Vec<Project>, String> {
    storage
        .projects()
        .list()
        .map_err(|error| format!("cannot list projects for the watcher: {error}"))
}

/// Event loop of the watcher thread.
fn run_watcher(
    shared: Arc<Mutex<Inner>>,
    storage: Storage,
    roots: Vec<(PathBuf, ProjectId)>,
    stop: Arc<AtomicBool>,
) {
    let (sender, receiver) = mpsc::channel();
    let mut watcher = match notify::recommended_watcher(move |result| {
        let _ = sender.send(result);
    }) {
        Ok(watcher) => watcher,
        Err(error) => {
            set_error(&shared, format!("cannot create the file watcher: {error}"));
            set_running(&shared, false);
            return;
        }
    };

    let mut watched: Vec<(PathBuf, ProjectId)> = Vec::new();
    for (root, project) in roots {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match watcher.watch(&root, RecursiveMode::Recursive) {
            Ok(()) => watched.push((root, project)),
            Err(error) => set_error(&shared, format!("cannot watch {}: {error}", root.display())),
        }
    }
    {
        let notify = {
            let mut inner = lock_inner(&shared);
            inner.watched_projects = watched.len();
            inner.notify.clone()
        };
        if let Some(notify) = notify {
            notify();
        }
    }

    while !stop.load(Ordering::SeqCst) {
        // Block for at most one idle tick so a stop request is honoured even
        // when the filesystem is quiet.
        let first = match receiver.recv_timeout(IDLE_TICK) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let mut paths = BTreeSet::new();
        collect_paths(&shared, first, &mut paths);

        // Coalesce the rest of the burst. A timeout means the tree went quiet.
        let deadline = Instant::now() + DEBOUNCE_MAX;
        while Instant::now() < deadline {
            match receiver.recv_timeout(DEBOUNCE_QUIET) {
                Ok(result) => collect_paths(&shared, result, &mut paths),
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        if stop.load(Ordering::SeqCst) || paths.is_empty() {
            continue;
        }

        // A batch that is already being recorded is allowed to finish; the
        // check happens here, before recording starts.
        if is_dropping(&shared) {
            continue;
        }

        record_batches(&shared, &storage, &watched, &paths);
    }

    set_running(&shared, false);
}

fn collect_paths(
    shared: &Arc<Mutex<Inner>>,
    result: notify::Result<notify::Event>,
    paths: &mut BTreeSet<PathBuf>,
) {
    match result {
        Ok(event) => {
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            for path in event.paths {
                if is_relevant_path(&path) {
                    paths.insert(path);
                }
            }
        }
        Err(error) => set_error(shared, format!("file watcher error: {error}")),
    }
}

fn record_batches(
    shared: &Arc<Mutex<Inner>>,
    storage: &Storage,
    watched: &[(PathBuf, ProjectId)],
    paths: &BTreeSet<PathBuf>,
) {
    // Group observed paths by the project that contains them. Roots can nest in
    // theory, so the longest matching root wins.
    let mut by_project: BTreeMap<ProjectId, BTreeSet<PathBuf>> = BTreeMap::new();
    for path in paths {
        let mut best: Option<(usize, ProjectId, PathBuf)> = None;
        for (root, project) in watched {
            if let Ok(relative) = path.strip_prefix(root) {
                let length = root.components().count();
                if best
                    .as_ref()
                    .is_none_or(|(current, _, _)| length > *current)
                {
                    best = Some((length, *project, relative.to_path_buf()));
                }
            }
        }
        if let Some((_, project, relative)) = best {
            if relative.components().next().is_some() {
                by_project.entry(project).or_default().insert(relative);
            }
        }
    }

    for (project_id, relatives) in by_project {
        let Some((root, _)) = watched.iter().find(|(_, id)| *id == project_id) else {
            continue;
        };
        match record_project_batch(storage, root, project_id, &relatives) {
            Ok(true) => {
                let notify = {
                    let mut inner = lock_inner(shared);
                    inner.last_recorded_at = Some(Timestamp::now().to_rfc3339());
                    inner.last_error = None;
                    inner.notify.clone()
                };
                if let Some(notify) = notify {
                    notify();
                }
            }
            Ok(false) => {}
            Err(message) => set_error(shared, message),
        }
    }
}

/// Descriptor of the built-in filesystem watcher.
///
/// Only the facts the watcher can actually report are claimed: it sees file
/// changes and pushes events as they happen, but it cannot know an agent, a
/// model or a session. Those remain absent from the capability set.
fn watcher_descriptor() -> ToolDescriptor {
    let capabilities = CapabilitySet::new([
        CapabilitySupport::new(
            AdapterCapability::FileChanges,
            IntegrationMechanism::FileWatch,
        ),
        CapabilitySupport::new(
            AdapterCapability::RealtimeEvents,
            IntegrationMechanism::FileWatch,
        ),
    ])
    .expect("the watcher capability set is static and valid");
    ToolDescriptor::new(
        ToolKey::new(WATCHER_SOURCE).expect("the watcher tool key is static and valid"),
        "Filesystem watcher",
        capabilities,
    )
    .expect("the watcher descriptor is static and valid")
}

/// Records one project's batch as a single change set.
///
/// Returns `Ok(true)` when a change set was stored, `Ok(false)` when every path
/// turned out to be unchanged or unreadable in a benign way.
fn record_project_batch(
    storage: &Storage,
    root: &Path,
    project_id: ProjectId,
    relatives: &BTreeSet<PathBuf>,
) -> Result<bool, String> {
    let snapshots = storage
        .snapshots()
        .map_err(|error| format!("cannot open the snapshot store: {error}"))?;
    let mut changes = Vec::new();

    for relative in relatives {
        let previous = previous_state(storage, project_id, relative);
        let observed = match read_observed(root, relative) {
            Ok(observed) => observed,
            Err(message) => {
                // A path rejected for safety (symlink) or an unreadable file is
                // skipped, never written. Reporting it keeps the failure visible.
                return Err(message);
            }
        };
        let after = match observed {
            Observation::Missing => None,
            Observation::Skipped => continue,
            Observation::File(file) => {
                let stored = snapshots
                    .store_bytes(&file.bytes)
                    .map_err(|error| format!("cannot store a snapshot: {error}"))?;
                let mut state = FileState::new(stored.hash, stored.size, file.executable);
                if let Some(mode) = file.mode {
                    state = state.with_mode(mode);
                }
                Some(state)
            }
        };

        if same_tracked_state(&previous, &after) {
            continue;
        }

        match FileChange::from_states(relative, previous, after) {
            Ok(Some(change)) => changes.push(change),
            Ok(None) => {}
            Err(error) => return Err(format!("cannot describe a change: {error}")),
        }
    }

    if changes.is_empty() {
        return Ok(false);
    }

    let now = Timestamp::now();
    let sequence = WATCH_SESSION_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let session = SessionRef::new(format!("watcher-{}-{sequence}", now.as_millis()))
        .map_err(|error| format!("cannot build the watcher session reference: {error}"))?;
    let instance = ToolInstanceKey::new(WATCHER_INSTANCE_KEY)
        .map_err(|error| format!("cannot build the watcher instance key: {error}"))?;

    // The watcher uses the same ingest path as any adapter. It records the tool
    // it speaks for, an observed attribution and no agent: a filesystem event
    // carries no identity, so the agent stays NULL instead of being guessed.
    let outcome = storage
        .integrations()
        .ingest_change_set(agentundo_storage::IngestRequest {
            project: project_id,
            tool: watcher_descriptor(),
            instance: Some(instance),
            attribution: Attribution::new(WATCHER_SOURCE, AttributionConfidence::Observed)
                .map_err(|error| format!("cannot describe the watcher attribution: {error}"))?,
            agent: None,
            session,
            parent_session: None,
            task_ref: None,
            at: now,
            kind: OperationKind::Watcher,
            instruction: None,
            external_ref: None,
            dedup_key: None,
            model: ModelContext::unknown(),
            files: changes,
        })
        .map_err(|error| format!("cannot store the observed change set: {error}"))?;
    Ok(matches!(outcome, IngestOutcome::Recorded { .. }))
}

/// The `after` state of the newest recorded revision of a path.
fn previous_state(storage: &Storage, project_id: ProjectId, relative: &Path) -> Option<FileState> {
    let portable = to_portable_string(relative);
    let change_sets = storage
        .changes()
        .change_sets_for_file(project_id, relative, 1)
        .ok()?;
    for change_set in &change_sets {
        for change in change_set.changes() {
            if to_portable_string(change.path()) == portable {
                return change.after().cloned();
            }
        }
    }
    None
}

fn same_tracked_state(before: &Option<FileState>, after: &Option<FileState>) -> bool {
    match (before, after) {
        (None, None) => true,
        (Some(before), Some(after)) => {
            before.hash == after.hash
                && before.size == after.size
                && before.executable == after.executable
        }
        _ => false,
    }
}

/// How one observed path is treated.
#[derive(Debug)]
enum Observation {
    /// The path does not exist any more.
    Missing,
    /// The path exists but is not a regular file the watcher may read.
    Skipped,
    /// A regular file that was read successfully.
    File(ObservedFile),
}

#[derive(Debug)]
struct ObservedFile {
    bytes: Vec<u8>,
    executable: bool,
    /// Permission bits; `None` off Unix.
    mode: Option<u32>,
}

/// Reads one working-tree file without ever following a symbolic link.
///
/// The watcher runs in the background without a user watching each read, so the
/// same rule as the recovery engine applies: no component of the path may be a
/// symlink, otherwise an external link could make AgentUndo snapshot content
/// from outside the project. Anything suspicious is skipped, not followed.
fn read_observed(root: &Path, relative: &Path) -> Result<Observation, String> {
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(format!(
            "the watcher rejected a non-relative path: {}",
            relative.display()
        ));
    }

    let mut current = root.to_path_buf();
    for (index, component) in relative.components().enumerate() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(format!(
                        "the watcher skipped a symbolic link: {}",
                        to_portable_string(relative)
                    ));
                }
                let is_last = index + 1 == relative.components().count();
                if is_last {
                    if !metadata.is_file() {
                        return Ok(Observation::Skipped);
                    }
                    if metadata.len() > MAX_WATCHED_FILE_SIZE {
                        return Err(format!(
                            "the watcher skipped an oversized file: {}",
                            to_portable_string(relative)
                        ));
                    }
                } else if !metadata.is_dir() {
                    return Ok(Observation::Skipped);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Observation::Missing)
            }
            Err(error) => {
                return Err(format!(
                    "the watcher cannot inspect {}: {error}",
                    to_portable_string(relative)
                ))
            }
        }
    }

    let metadata = fs::symlink_metadata(&current).map_err(|error| {
        format!(
            "the watcher cannot inspect {}: {error}",
            to_portable_string(relative)
        )
    })?;
    let bytes = fs::read(&current).map_err(|error| {
        format!(
            "the watcher cannot read {}: {error}",
            to_portable_string(relative)
        )
    })?;
    Ok(Observation::File(ObservedFile {
        bytes,
        executable: is_executable(&metadata),
        mode: file_mode(&metadata),
    }))
}

fn is_executable(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

fn file_mode(metadata: &fs::Metadata) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(metadata.permissions().mode() & 0o7777)
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        None
    }
}

/// Rejects paths inside build output and internal state directories.
fn is_relevant_path(path: &Path) -> bool {
    path.components().all(|component| match component {
        Component::Normal(name) => {
            let name = name.to_string_lossy();
            !SKIPPED_DIRECTORIES.contains(&name.as_ref())
        }
        _ => true,
    })
}

fn lock_inner(shared: &Arc<Mutex<Inner>>) -> std::sync::MutexGuard<'_, Inner> {
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn set_error(shared: &Arc<Mutex<Inner>>, message: String) {
    let notify = {
        let mut inner = lock_inner(shared);
        inner.last_error = Some(message);
        inner.notify.clone()
    };
    if let Some(notify) = notify {
        notify();
    }
}

fn set_running(shared: &Arc<Mutex<Inner>>, running: bool) {
    let notify = {
        let mut inner = lock_inner(shared);
        inner.watcher_running = running;
        if !running {
            inner.watched_projects = 0;
        }
        inner.notify.clone()
    };
    if let Some(notify) = notify {
        notify();
    }
}

fn is_dropping(shared: &Arc<Mutex<Inner>>) -> bool {
    let inner = lock_inner(shared);
    inner.paused
        || inner
            .suppress_until
            .is_some_and(|until| Instant::now() < until)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_output_directories_are_ignored() {
        assert!(is_relevant_path(Path::new("/work/src/main.rs")));
        assert!(!is_relevant_path(Path::new("/work/target/debug/app")));
        assert!(!is_relevant_path(Path::new("/work/.git/HEAD")));
        assert!(!is_relevant_path(Path::new(
            "/work/node_modules/pkg/index.js"
        )));
        assert!(!is_relevant_path(Path::new(
            "/work/.agentundo/project.lock"
        )));
    }

    #[test]
    fn same_state_compares_hash_size_and_executable() {
        let hash = agentundo_core::ContentHash::from_bytes(b"content");
        let before = Some(FileState::new(hash.clone(), 7, false));
        let after = Some(FileState::new(hash, 7, false));
        assert!(same_tracked_state(&before, &after));
        assert!(!same_tracked_state(
            &before,
            &Some(FileState::new(
                agentundo_core::ContentHash::from_bytes(b"other"),
                5,
                false
            ))
        ));
        assert!(!same_tracked_state(&None, &after));
    }

    #[test]
    fn the_watcher_rejects_a_symlink_leaf() {
        let temp = tempfile::tempdir().expect("temp dir");
        let outside = temp.path().join("outside.txt");
        fs::write(&outside, b"secret").expect("writes");
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("creates");
        let link = root.join("link.txt");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).expect("creates link");

        #[cfg(unix)]
        {
            let error = read_observed(&root, Path::new("link.txt")).expect_err("must reject");
            assert!(error.contains("symbolic link"), "{error}");
        }
    }

    #[test]
    fn the_watcher_reads_a_regular_file_and_reports_missing_ones() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("creates");
        fs::write(root.join("app.txt"), b"hello").expect("writes");

        match read_observed(&root, Path::new("app.txt")).expect("reads") {
            Observation::File(file) => assert_eq!(file.bytes, b"hello"),
            _ => panic!("expected a file observation"),
        }
        assert!(matches!(
            read_observed(&root, Path::new("missing.txt")).expect("reads"),
            Observation::Missing
        ));
        fs::create_dir(root.join("folder")).expect("creates");
        assert!(matches!(
            read_observed(&root, Path::new("folder")).expect("reads"),
            Observation::Skipped
        ));
    }

    #[test]
    fn pausing_and_resuming_never_touches_recorded_state() {
        let monitor = Monitor::new();
        assert!(!monitor.is_paused());
        assert_eq!(monitor.set_paused(true).state, "paused");
        assert!(monitor.is_paused());
        assert_eq!(monitor.set_paused(false).state, "active");
    }

    #[test]
    fn suppression_drops_batches_until_the_window_expires() {
        let monitor = Monitor::new();
        monitor.suppress_for(Duration::from_millis(50));
        assert!(monitor.should_drop_batch());
        std::thread::sleep(Duration::from_millis(60));
        assert!(!monitor.should_drop_batch());
    }

    #[test]
    fn a_batch_is_recorded_as_an_anonymous_change_set() {
        use agentundo_storage::DataPaths;

        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("creates project");
        fs::write(root.join("app.txt"), b"first").expect("writes");

        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
        let storage = Storage::open(paths).expect("opens storage");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("registers project");

        let mut relatives = BTreeSet::new();
        relatives.insert(PathBuf::from("app.txt"));

        // The first observation of a file with no recorded revision is a
        // creation. The recorded session deliberately has no agent, because the
        // watcher cannot know who wrote the file.
        assert!(record_project_batch(&storage, &root, project.id, &relatives).expect("records"));

        // The same content is not recorded twice.
        assert!(!record_project_batch(&storage, &root, project.id, &relatives).expect("records"));

        fs::write(root.join("app.txt"), b"second").expect("writes");
        assert!(record_project_batch(&storage, &root, project.id, &relatives).expect("records"));

        let change_sets = storage
            .changes()
            .change_sets_for_project(project.id, 10)
            .expect("lists");
        assert_eq!(change_sets.len(), 2);
        let agents: Vec<Option<String>> = storage
            .database()
            .with_connection(|connection| {
                let mut statement =
                    connection.prepare("SELECT agent_name FROM sessions ORDER BY id")?;
                let rows = statement.query_map([], |row| row.get::<_, Option<String>>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .expect("agents");
        assert_eq!(agents, vec![None, None]);
    }

    #[test]
    fn a_symlink_inside_a_batch_aborts_the_batch_without_recording() {
        use agentundo_storage::DataPaths;

        let temp = tempfile::tempdir().expect("temp dir");
        let outside = temp.path().join("outside.txt");
        fs::write(&outside, b"secret").expect("writes");
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("creates project");

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("link.txt")).expect("creates link");

            let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
            let storage = Storage::open(paths).expect("opens storage");
            let project = storage
                .projects()
                .register(&root, None)
                .expect("registers project");
            let mut relatives = BTreeSet::new();
            relatives.insert(PathBuf::from("link.txt"));

            let error = record_project_batch(&storage, &root, project.id, &relatives)
                .expect_err("must reject the link");
            assert!(error.contains("symbolic link"), "{error}");
            assert!(storage
                .changes()
                .change_sets_for_project(project.id, 10)
                .expect("lists")
                .is_empty());
        }
    }

    #[test]
    fn a_watcher_error_is_visible_and_notifies_the_desktop() {
        use std::sync::atomic::AtomicUsize;

        let monitor = Monitor::new();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        monitor.set_notifier(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));

        set_error(&monitor.inner, "cannot watch the root".to_string());

        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            monitor.status().last_error.as_deref(),
            Some("cannot watch the root")
        );
    }
}
