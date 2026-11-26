// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: Tool-agnostic integration contracts shared by every adapter

//! Tool-agnostic integration contracts.
//!
//! AgentUndo is independent of any single AI development tool. An **adapter**
//! translates one tool's supported hooks, events, logs or local state into the
//! neutral types in this module, and the ingest layer records them through the
//! same path the built-in filesystem watcher uses.
//!
//! The module is deliberately free of product names and of I/O. A concrete
//! adapter lives outside the core and registers a [`ToolDescriptor`] stating
//! exactly which facts it can report and how. A fact that is not listed is
//! unsupported: there is no \"best effort\" capability, because a guessed
//! attribution would scope an undo to the wrong work.
//!
//! ## Layers
//!
//! - [`tool`] — tool keys, capability claims and the descriptor an adapter
//!   registers.
//! - [`identity`] — agent, router, provider, model and attribution confidence.
//! - [`event`] — the event an adapter submits, with a durable deduplication key.
//! - [`EventSink`] — the single ingest entry point. An adapter never writes to
//!   storage directly; it submits events and the sink decides what to record.
//!
//! ## Identity isolation
//!
//! Every identity is scoped by project, tool and tool instance. Two tools that
//! both call their agent \"main\" never share an identity, and two agents that
//! both use the same model never share an execution segment. A router is a
//! third field and is never stored as a provider or as a model.

pub mod event;
pub mod identity;
pub mod tool;

pub use event::{
    AdapterEvent, AdapterEventKind, ObservedFile, OperationKind, OperationObservation, RunState,
    SessionRef, ToolEventContext, UsageReport, MAX_EVENT_FILES,
};
pub use identity::{AgentIdentity, AgentKind, Attribution, AttributionConfidence, ModelContext};
pub use tool::{
    AdapterCapability, CapabilitySet, CapabilitySupport, IntegrationMechanism, ToolDescriptor,
    ToolInstanceKey, ToolKey,
};

use std::sync::Arc;

use crate::error::CoreResult;
use crate::id::{ChangeSetId, ProjectId};
use crate::project::Project;

/// Result of submitting one event to an [`EventSink`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IngestOutcome {
    /// The event produced a new change set.
    Recorded {
        /// Identifier assigned to the new change set.
        change_set: ChangeSetId,
    },
    /// The event carried a deduplication key that was already recorded.
    Duplicate {
        /// Change set recorded for the first delivery, when it is complete.
        change_set: Option<ChangeSetId>,
    },
    /// The event changed tracking state without producing a change set.
    Applied,
}

/// The only write path an integration has.
///
/// A sink validates the event, resolves the tool, agent, session and execution
/// segment identities, and records the change set atomically with its
/// deduplication key. Implementations are shared, so an adapter thread may
/// submit events while the user interface reads history.
pub trait EventSink: Send + Sync {
    /// Submits one event for recording.
    ///
    /// The call returns after the event is durable. A duplicate delivery that
    /// carries an already used deduplication key is reported as
    /// [`IngestOutcome::Duplicate`] instead of being recorded twice.
    fn submit(&self, event: AdapterEvent) -> CoreResult<IngestOutcome>;
}

/// What an adapter found when it looked for its tool in a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterProbe {
    /// Whether the tool is installed or its workspace is present.
    pub detected: bool,
    /// Instances the adapter can address, when it reports any.
    pub instances: Vec<ToolInstanceKey>,
    /// Human readable note about a limitation, shown in diagnostics.
    ///
    /// It never substitutes for an unsupported capability: a missing capability
    /// is communicated by its absence from the descriptor.
    pub note: Option<String>,
}

impl AdapterProbe {
    /// Creates a probe result.
    pub fn new(detected: bool, instances: Vec<ToolInstanceKey>) -> Self {
        Self {
            detected,
            instances,
            note: None,
        }
    }

    /// Adds a human readable limitation note.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        let note = note.into();
        let trimmed = note.trim();
        if !trimmed.is_empty() {
            self.note = Some(trimmed.to_owned());
        }
        self
    }
}

/// One tool integration.
///
/// An adapter is enabled and disabled as a unit. It must use only documented,
/// supported mechanisms; the descriptor states which, so the product never
/// presents a guess as an observation and never requires a tool it cannot
/// support.
///
/// Implementation note: `start` receives an [`EventSink`] and a project. A
/// push-based adapter forwards its native events; a pull-based adapter reads its
/// log or state file and submits the resulting events. Either way the adapter
/// owns no SQL and cannot write history directly.
pub trait IntegrationAdapter: Send + Sync {
    /// The tool this adapter integrates and the facts it can report.
    fn descriptor(&self) -> &ToolDescriptor;

    /// Looks for the tool in one project without recording anything.
    fn probe(&self, project: &Project) -> CoreResult<AdapterProbe>;

    /// Begins reporting events for one project.
    ///
    /// The full project is passed because a tool adapter needs the workspace
    /// root, not only its identifier. Calling it twice for the same project must
    /// be idempotent: an adapter must not create a second listener or duplicate
    /// every event.
    fn start(&self, project: &Project, sink: Arc<dyn EventSink>) -> CoreResult<()>;

    /// Stops reporting for one project and releases its native resources.
    ///
    /// After it returns, no further event for that project may be submitted by
    /// this adapter. Stopping an already stopped project succeeds.
    fn stop(&self, project: ProjectId) -> CoreResult<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_probe_note_is_optional_and_trimmed() {
        let probe = AdapterProbe::new(true, Vec::new());
        assert_eq!(probe.note, None);

        let probe = probe.with_note("  only the project root is exposed  ");
        assert_eq!(
            probe.note.as_deref(),
            Some("only the project root is exposed")
        );

        assert_eq!(
            AdapterProbe::new(false, Vec::new()).with_note("   ").note,
            None
        );
    }

    #[test]
    fn ingest_outcomes_keep_duplicates_distinct_from_new_records() {
        let recorded = IngestOutcome::Recorded {
            change_set: ChangeSetId::new(3).expect("valid"),
        };
        let duplicate = IngestOutcome::Duplicate {
            change_set: Some(ChangeSetId::new(3).expect("valid")),
        };
        assert_ne!(recorded, duplicate);
        assert_eq!(IngestOutcome::Applied, IngestOutcome::Applied);
    }
}
