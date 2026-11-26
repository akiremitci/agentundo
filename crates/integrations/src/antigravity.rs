// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: antigravity.rs
// Author: Ahmet Kiremitci
// Description: Antigravity detection-only adapter with no invented data

//! Antigravity adapter.
//!
//! Antigravity exposes no documented machine-readable session log that this
//! project has verified. The adapter therefore detects the installation and
//! claims only that: it does not read an undocumented database, does not infer
//! agents from open windows and does not simulate events.
//!
//! When a documented mechanism becomes available, this module is the only place
//! that changes; the shared ingest and capability contracts already support it.

use std::path::Path;

use agentundo_core::integration::{
    AdapterCapability, AdapterEvent, IntegrationMechanism, ToolDescriptor,
};

use crate::{
    descriptor, AdapterError, CapabilityPairs, PollContext, PollCursor, ToolAdapter, ToolDetection,
    ANTIGRAVITY_KEY,
};

/// Antigravity adapter implementation.
pub struct AntigravityAdapter;

impl ToolAdapter for AntigravityAdapter {
    fn key(&self) -> &'static str {
        ANTIGRAVITY_KEY
    }

    fn descriptor(&self) -> ToolDescriptor {
        const CAPABILITIES: CapabilityPairs = &[(
            AdapterCapability::ToolDetection,
            IntegrationMechanism::StateFile,
        )];
        descriptor(ANTIGRAVITY_KEY, "Google Antigravity", CAPABILITIES)
    }

    fn detect(&self, home: &Path) -> ToolDetection {
        crate::discovery::detect_antigravity(home)
    }

    fn poll(
        &self,
        _context: &PollContext<'_>,
        _cursor: &mut PollCursor,
    ) -> Result<Vec<AdapterEvent>, AdapterError> {
        Err(AdapterError::unavailable(
            "Antigravity has no documented machine-readable event source; only installation is detected",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentundo_core::Timestamp;

    #[test]
    fn only_tool_detection_is_claimed() {
        let descriptor = AntigravityAdapter.descriptor();
        let supports = descriptor.capabilities().supports_list();
        assert_eq!(supports.len(), 1);
        assert_eq!(supports[0].capability, AdapterCapability::ToolDetection);
    }

    #[test]
    fn polling_reports_the_limitation_instead_of_events() {
        let temp = tempfile::tempdir().expect("temp");
        let mut cursor = PollCursor::default();
        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: temp.path(),
            home: temp.path(),
            now: Timestamp::from_millis(1_000).expect("timestamp"),
        };
        let error = AntigravityAdapter
            .poll(&context, &mut cursor)
            .expect_err("must not fabricate events");
        assert!(error.to_string().contains("no documented"));
    }
}
