// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: desktop.rs
// Author: Ahmet Kiremitci
// Description: Desktop lifecycle, monitoring commands and safe exit

//! Desktop lifecycle glue.
//!
//! This module owns everything that must work with the window hidden: the
//! persisted monitor settings, the auto-start preference, the safe exit path
//! and the small helpers the tray and the window event handler share.
//!
//! ## Safe exit
//!
//! Closing the window only hides it. Quitting is an explicit action (tray menu,
//! `Cmd+Q` or the operating system) and runs the same sequence every time: stop
//! the watcher, wait for its thread, mark the process as quitting and only then
//! let the process exit. A recovery apply that is already running is not killed:
//! the recovery command owns the project lock and completes before the exit
//! handler runs, exactly as it did before this phase.
//!
//! ## Auto-start
//!
//! The operating system is the source of truth. Every read persists what the OS
//! reports, so a user who removes the login item by hand cannot leave the app
//! believing auto-start is still on. Enabling passes `--background`, so a login
//! start stays in the tray instead of opening a window.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt as AutostartExt;

use crate::monitor::{self, Monitor, MonitorStatus};
use crate::state::AppState;
use crate::tray;

/// Setting key holding the last known auto-start state.
pub const SETTING_AUTOSTART: &str = "startup.autostart";
/// Event emitted whenever the monitor status changes.
pub const EVENT_MONITOR: &str = "agentundo://monitor";
/// Event asking the webview to navigate to a page.
pub const EVENT_NAVIGATE: &str = "agentundo://navigate";

/// Process-wide desktop state that is not part of the monitor.
pub struct DesktopState {
    quitting: AtomicBool,
    recovery_in_progress: AtomicUsize,
    exit_pending: AtomicBool,
}

impl DesktopState {
    /// Creates the state of a freshly started process.
    pub fn new() -> Self {
        Self {
            quitting: AtomicBool::new(false),
            recovery_in_progress: AtomicUsize::new(0),
            exit_pending: AtomicBool::new(false),
        }
    }

    /// Returns whether the application is on its safe-exit path.
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// Marks the process as quitting so the window may really close.
    pub fn begin_quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
    }

    /// Marks the start of a recovery apply.
    pub fn begin_recovery(&self) {
        self.recovery_in_progress.fetch_add(1, Ordering::SeqCst);
    }

    /// Marks the end of a recovery apply and finishes a deferred exit.
    ///
    /// An undo/redo must never be cut in half by a quit, so a quit requested
    /// while one is running is deferred until the last apply finished.
    pub fn finish_recovery(&self, app: &AppHandle) {
        if self.end_recovery() {
            self.begin_quit();
            app.state::<Monitor>().shutdown();
            app.exit(0);
        }
    }

    /// Marks one apply as finished and reports whether a deferred exit is due.
    pub fn end_recovery(&self) -> bool {
        let remaining = self.decrement_in_progress();
        remaining == 0 && self.exit_pending.swap(false, Ordering::SeqCst)
    }

    /// Decrements the running-apply counter without ever wrapping below zero.
    fn decrement_in_progress(&self) -> usize {
        let mut current = self.recovery_in_progress.load(Ordering::SeqCst);
        loop {
            if current == 0 {
                return 0;
            }
            match self.recovery_in_progress.compare_exchange(
                current,
                current - 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return current - 1,
                Err(actual) => current = actual,
            }
        }
    }

    /// Defers a quit while a recovery apply is running.
    ///
    /// Returns `true` when the caller must not exit yet.
    pub fn defer_exit_if_recovery_running(&self) -> bool {
        if self.recovery_in_progress.load(Ordering::SeqCst) > 0 {
            self.exit_pending.store(true, Ordering::SeqCst);
            // Re-check after storing so an apply that finished in between is
            // not missed: either the apply observes the flag or this read sees
            // the zero counter.
            if self.recovery_in_progress.load(Ordering::SeqCst) > 0 {
                return true;
            }
            self.exit_pending.store(false, Ordering::SeqCst);
        }
        false
    }
}

impl Default for DesktopState {
    fn default() -> Self {
        Self::new()
    }
}

/// Auto-start state as reported by the operating system.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupStatusDto {
    /// Whether the OS currently starts AgentUndo at login.
    pub autostart_enabled: bool,
    /// Whether the current platform supports the auto-start API.
    pub autostart_supported: bool,
    /// Diagnostic message when the OS check itself failed.
    pub message: Option<String>,
}

/// Applies persisted settings at startup and starts the watcher when enabled.
pub fn initialise(app: &AppHandle) {
    let monitor = app.state::<Monitor>().inner().clone();

    // The watcher thread changes the state on its own, so it asks the desktop
    // to redraw the tray and tell the webview. The redraw is posted to the main
    // thread: tray menus are not safe to touch from a background thread.
    let handle = app.clone();
    monitor.set_notifier(std::sync::Arc::new(move || {
        let app = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            tray::refresh(&app);
            let status = app.state::<Monitor>().status();
            let _ = app.emit(EVENT_MONITOR, status);
        });
    }));

    if let Ok(storage) = app.state::<AppState>().storage() {
        let settings = storage.settings();
        let paused = settings
            .get_bool(monitor::SETTING_PAUSED)
            .ok()
            .flatten()
            .unwrap_or(false);
        let watcher = settings
            .get_bool(monitor::SETTING_WATCHER_ENABLED)
            .ok()
            .flatten()
            .unwrap_or(false);
        monitor.configure(paused, watcher);
        if watcher {
            if let Err(error) = monitor.start_watcher(storage.clone()) {
                monitor.report_error(error);
            }
        }
        // Keep the stored value in step with the real login item.
        let _ = sync_autostart(app, storage);
    }

    tray::refresh(app);

    if launched_in_background() {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.hide();
        }
    }
}

/// Returns whether this process was started by the login item.
fn launched_in_background() -> bool {
    std::env::args().any(|argument| argument == "--background" || argument == "--minimized")
}

/// Shows, unminimises and focuses the main window.
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Shows the window and asks the webview to open Settings.
pub fn open_settings(app: &AppHandle) {
    show_main_window(app);
    let _ = app.emit(EVENT_NAVIGATE, "settings");
}

/// Pauses or resumes monitoring from the tray, reporting failures on the tray.
pub fn apply_pause(app: &AppHandle, paused: bool) {
    if let Err(error) = set_paused(app, paused) {
        app.state::<Monitor>().report_error(error);
        tray::refresh(app);
    }
}

/// Stops all background work and exits the process.
pub fn request_quit(app: &AppHandle) {
    let state = app.state::<DesktopState>();
    if state.defer_exit_if_recovery_running() {
        // The running apply completes first and then runs the deferred exit.
        // Showing the window makes the delay visible instead of looking stuck.
        show_main_window(app);
        return;
    }
    state.begin_quit();
    app.state::<Monitor>().shutdown();
    app.exit(0);
}

/// Persists and applies the paused flag.
fn set_paused(app: &AppHandle, paused: bool) -> Result<MonitorStatus, String> {
    let storage = app.state::<AppState>().storage()?.clone();
    storage
        .settings()
        .set_bool(monitor::SETTING_PAUSED, paused)
        .map_err(|error| format!("cannot store the monitoring state: {error}"))?;
    let status = app.state::<Monitor>().set_paused(paused);
    after_status_change(app, &status);
    Ok(status)
}

/// Persists and applies the watcher switch.
fn set_watcher(app: &AppHandle, enabled: bool) -> Result<MonitorStatus, String> {
    let storage = app.state::<AppState>().storage()?.clone();
    let monitor = app.state::<Monitor>().inner().clone();

    if enabled {
        // Start first: if the platform refuses the watch, the stored value must
        // not claim the watcher is on.
        monitor.start_watcher(storage.clone())?;
        storage
            .settings()
            .set_bool(monitor::SETTING_WATCHER_ENABLED, true)
            .map_err(|error| format!("cannot store the watcher setting: {error}"))?;
        let status = monitor.set_watcher_enabled(true);
        after_status_change(app, &status);
        Ok(status)
    } else {
        monitor.stop_watcher();
        storage
            .settings()
            .set_bool(monitor::SETTING_WATCHER_ENABLED, false)
            .map_err(|error| format!("cannot store the watcher setting: {error}"))?;
        let status = monitor.set_watcher_enabled(false);
        after_status_change(app, &status);
        Ok(status)
    }
}

/// Refreshes the tray and notifies the webview after a state change.
fn after_status_change(app: &AppHandle, status: &MonitorStatus) {
    tray::refresh(app);
    let _ = app.emit(EVENT_MONITOR, status.clone());
}

/// Returns the locale stored for the native tray menu.
pub fn stored_locale(app: &AppHandle) -> String {
    app.state::<AppState>()
        .storage()
        .ok()
        .and_then(|storage| {
            storage
                .settings()
                .get(monitor::SETTING_LOCALE)
                .ok()
                .flatten()
        })
        .unwrap_or_else(|| "en".to_string())
}

/// Reads the real auto-start state and stores it.
fn sync_autostart(app: &AppHandle, storage: &agentundo_storage::Storage) -> StartupStatusDto {
    let status = read_autostart(app);
    let _ = storage
        .settings()
        .set_bool(SETTING_AUTOSTART, status.autostart_enabled);
    status
}

fn read_autostart(app: &AppHandle) -> StartupStatusDto {
    match app.autolaunch().is_enabled() {
        Ok(enabled) => StartupStatusDto {
            autostart_enabled: enabled,
            autostart_supported: true,
            message: None,
        },
        Err(error) => StartupStatusDto {
            autostart_enabled: false,
            autostart_supported: false,
            message: Some(error.to_string()),
        },
    }
}

// ---------------------------------------------------------------------------
// IPC commands
// ---------------------------------------------------------------------------

/// Returns the current monitoring status.
#[tauri::command]
pub fn monitor_status(monitor: tauri::State<'_, Monitor>) -> MonitorStatus {
    monitor.status()
}

/// Pauses or resumes monitoring and returns the new status.
#[tauri::command]
pub fn monitor_set_paused(app: AppHandle, paused: bool) -> Result<MonitorStatus, String> {
    set_paused(&app, paused)
}

/// Enables or disables the experimental watcher and returns the new status.
///
/// Stopping the watcher joins its thread, so the work runs on the blocking pool
/// instead of the UI thread; the window must never freeze while a watch ends.
#[tauri::command]
pub async fn monitor_set_watcher(app: AppHandle, enabled: bool) -> Result<MonitorStatus, String> {
    tauri::async_runtime::spawn_blocking(move || set_watcher(&app, enabled))
        .await
        .map_err(|error| format!("the watcher switch did not complete: {error}"))?
}

/// Reads the auto-start state from the operating system.
#[tauri::command]
pub fn startup_status(app: AppHandle) -> StartupStatusDto {
    let status = read_autostart(&app);
    if let Ok(storage) = app.state::<AppState>().storage() {
        let _ = storage
            .settings()
            .set_bool(SETTING_AUTOSTART, status.autostart_enabled);
    }
    status
}

/// Enables or disables auto-start and returns what the OS reports afterwards.
#[tauri::command]
pub fn startup_set_autostart(app: AppHandle, enabled: bool) -> Result<StartupStatusDto, String> {
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|error| format!("cannot change the auto-start setting: {error}"))?;

    let status = read_autostart(&app);
    if let Ok(storage) = app.state::<AppState>().storage() {
        let _ = storage
            .settings()
            .set_bool(SETTING_AUTOSTART, status.autostart_enabled);
    }
    Ok(status)
}

/// Stores the locale used by the native tray menu.
#[tauri::command]
pub fn desktop_set_locale(app: AppHandle, locale: String) -> Result<(), String> {
    let storage = app.state::<AppState>().storage()?.clone();
    storage
        .settings()
        .set(monitor::SETTING_LOCALE, &locale)
        .map_err(|error| format!("cannot store the locale: {error}"))?;
    tray::refresh(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::DesktopState;

    #[test]
    fn a_quit_without_a_running_apply_is_not_deferred() {
        let state = DesktopState::new();
        assert!(!state.defer_exit_if_recovery_running());
        assert!(!state.is_quitting());
    }

    #[test]
    fn a_quit_during_an_apply_waits_for_the_last_apply_to_finish() {
        let state = DesktopState::new();
        state.begin_recovery();
        assert!(state.defer_exit_if_recovery_running());
        assert!(!state.is_quitting());

        // A second apply is still running, so the exit stays deferred.
        state.begin_recovery();
        assert!(!state.end_recovery());
        assert!(!state.is_quitting());

        // The last apply finished; the deferred exit is now due exactly once.
        assert!(state.end_recovery());
        assert!(!state.end_recovery());
    }

    #[test]
    fn finishing_an_apply_without_a_pending_quit_does_not_ask_to_exit() {
        let state = DesktopState::new();
        state.begin_recovery();
        assert!(!state.end_recovery());
        assert!(!state.is_quitting());
    }

    #[test]
    fn an_unbalanced_end_recovery_never_wraps_the_counter() {
        let state = DesktopState::new();
        assert!(!state.end_recovery());
        assert!(!state.end_recovery());
    }
}
