// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: state.rs
// Author: Ahmet Kiremitci
// Description: Lazily initialised storage handle shared by the IPC commands

use std::sync::OnceLock;

use agentundo_storage::{DataPaths, Storage};

/// State managed by the Tauri runtime and handed to every IPC command.
///
/// Storage is opened on first use rather than at startup: a failed or slow disk
/// must not prevent the window from appearing, and the recovery screens of later
/// phases must be able to show a meaningful error instead of a blank window.
pub struct AppState {
    storage: OnceLock<Result<Storage, String>>,
}

impl AppState {
    /// Creates an uninitialised state.
    pub fn new() -> Self {
        Self {
            storage: OnceLock::new(),
        }
    }

    /// Returns the shared storage handle, opening it on first access.
    ///
    /// The error is cached as well, so a broken data directory is reported once
    /// instead of retrying (and failing) on every command.
    pub fn storage(&self) -> Result<&Storage, String> {
        self.storage
            .get_or_init(|| {
                let paths = DataPaths::resolve().map_err(|error| {
                    format!("cannot resolve the AgentUndo data directory: {error}")
                })?;
                Storage::open(paths)
                    .map_err(|error| format!("cannot open the AgentUndo database: {error}"))
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}
