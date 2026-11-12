// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Tauri application builder and IPC command registration

//! Desktop shell of AgentUndo.
//!
//! This crate owns the window, the IPC surface and the glue that calls the
//! public APIs of `agentundo-core` and `agentundo-storage`. It contains no
//! business rules and no SQL: persistence stays in the storage crate.

mod commands;
mod state;

pub use commands::{app_version, list_projects, AppVersionInfo, ProjectSummary};
pub use state::AppState;

/// Starts the desktop application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::app_version,
            commands::list_projects
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the AgentUndo desktop shell");
}
