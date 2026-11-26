// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: poller.rs
// Author: Ahmet Kiremitci
// Description: Independent adapter runtime, registration and incremental polling

//! Adapter runtime.
//!
//! Every bundled adapter is created and polled independently. Enabling or
//! disabling one adapter never affects another, and an adapter whose tool is
//! missing reports that fact instead of stopping the runtime. The runtime keeps
//! the per-adapter read cursor and the last visible status in memory; the
//! desktop shell persists the enabled switch through the settings repository.

use std::path::Path;

use agentundo_core::integration::AdapterEvent;
use agentundo_core::Timestamp;

use crate::antigravity::AntigravityAdapter;
use crate::claude_code::ClaudeCodeAdapter;
use crate::codex::CodexAdapter;
use crate::cursor_ai::CursorAdapter;
use crate::opencode::OpenCodeAdapter;
use crate::{AdapterError, PollContext, PollCursor, ToolAdapter, ToolDetection};

/// Every adapter AgentUndo ships.
///
/// Order is presentation order only. Each entry is independent: nothing here
/// requires another adapter to succeed.
pub fn bundled_adapters() -> Vec<Box<dyn ToolAdapter>> {
    vec![
        Box::new(OpenCodeAdapter),
        Box::new(CodexAdapter),
        Box::new(ClaudeCodeAdapter),
        Box::new(CursorAdapter),
        Box::new(AntigravityAdapter),
    ]
}

/// Runtime state of one adapter.
pub struct AdapterRuntime {
    adapter: Box<dyn ToolAdapter>,
    home: std::path::PathBuf,
    cursor: PollCursor,
    enabled: bool,
    detection: ToolDetection,
    last_error: Option<String>,
    last_event_at: Option<Timestamp>,
}

impl AdapterRuntime {
    /// Creates a runtime for one adapter and a home directory.
    pub fn new(
        adapter: Box<dyn ToolAdapter>,
        home: impl Into<std::path::PathBuf>,
        enabled: bool,
    ) -> Self {
        let home = home.into();
        let detection = adapter.detect(&home);
        Self {
            adapter,
            home,
            cursor: PollCursor::default(),
            enabled,
            detection,
            last_error: None,
            last_event_at: None,
        }
    }

    /// Stable tool key.
    pub fn key(&self) -> &'static str {
        self.adapter.key()
    }

    /// Whether the adapter is enabled.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Enables or disables this adapter without touching any other.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Last detection result.
    pub fn detection(&self) -> &ToolDetection {
        &self.detection
    }

    /// Last adapter error, cleared after a successful poll.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Time of the last event this adapter produced.
    pub fn last_event_at(&self) -> Option<Timestamp> {
        self.last_event_at
    }

    /// Runs one incremental poll.
    ///
    /// A disabled adapter returns no events and does not call its tool. A
    /// missing tool produces an error the caller displays; it never stops the
    /// other adapters.
    pub fn poll(&mut self, context: &PollContext<'_>) -> Result<Vec<AdapterEvent>, AdapterError> {
        if !self.enabled {
            return Ok(Vec::new());
        }
        self.detection = self.adapter.detect(&self.home);
        match self.adapter.poll(context, &mut self.cursor) {
            Ok(events) => {
                self.last_error = None;
                if let Some(event) = events.last() {
                    self.last_event_at = Some(event.at);
                }
                Ok(events)
            }
            Err(error) => {
                self.last_error = Some(error.to_string());
                Err(error)
            }
        }
    }

    /// Serializes the read cursor so it can survive a process restart.
    ///
    /// Without persistence a restart would replay old records: Codex and Claude
    /// offsets would reset, and OpenCode token totals would be counted twice.
    pub fn cursor_json(&self) -> String {
        serde_json::to_string(&self.cursor).unwrap_or_else(|_| "{}".to_string())
    }

    /// Restores a previously saved cursor. A malformed value is ignored so a
    /// damaged setting cannot stop the adapter from starting.
    pub fn load_cursor_json(&mut self, serialized: Option<&str>) {
        if let Some(serialized) = serialized {
            if let Ok(cursor) = serde_json::from_str::<PollCursor>(serialized) {
                self.cursor = cursor;
            }
        }
    }

    /// The adapter descriptor, for registration and capability reporting.
    pub fn descriptor(&self) -> agentundo_core::integration::ToolDescriptor {
        self.adapter.descriptor()
    }
}

/// Probes an adapter without enabling or polling it.
pub fn probe(adapter: &dyn ToolAdapter, home: &Path) -> ToolDetection {
    adapter.detect(home)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentundo_core::ProjectId;

    #[test]
    fn every_bundled_adapter_has_a_distinct_key() {
        let adapters = bundled_adapters();
        let mut keys: Vec<&str> = adapters.iter().map(|adapter| adapter.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), adapters.len());
        assert!(keys.contains(&"opencode"));
        assert!(keys.contains(&"codex"));
        assert!(keys.contains(&"claude-code"));
        assert!(keys.contains(&"cursor"));
        assert!(keys.contains(&"antigravity"));
    }

    #[test]
    fn a_failing_adapter_does_not_prevent_another_adapter_from_polling() {
        let temp = tempfile::tempdir().expect("temp");
        let mut codex = AdapterRuntime::new(Box::new(CodexAdapter), temp.path(), true);
        let mut antigravity = AdapterRuntime::new(Box::new(AntigravityAdapter), temp.path(), true);
        let context = PollContext {
            project: ProjectId::new(1).expect("project"),
            root: temp.path(),
            home: temp.path(),
            now: Timestamp::from_millis(1_000).expect("timestamp"),
        };
        // Both tools are absent in the empty home; each reports its own error.
        assert!(codex.poll(&context).is_err());
        assert!(antigravity.poll(&context).is_err());
        assert!(codex.last_error().is_some());
        assert!(antigravity.last_error().is_some());
        // Disabling the failing adapter makes it quiet without touching the other.
        codex.set_enabled(false);
        assert!(codex.poll(&context).expect("disabled is quiet").is_empty());
    }

    #[test]
    fn a_disabled_adapter_never_runs() {
        let temp = tempfile::tempdir().expect("temp");
        let mut runtime = AdapterRuntime::new(Box::new(AntigravityAdapter), temp.path(), false);
        let context = PollContext {
            project: ProjectId::new(1).expect("project"),
            root: temp.path(),
            home: temp.path(),
            now: Timestamp::from_millis(1_000).expect("timestamp"),
        };
        assert!(runtime
            .poll(&context)
            .expect("disabled is quiet")
            .is_empty());
    }
}
