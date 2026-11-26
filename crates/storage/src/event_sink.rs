// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: event_sink.rs
// Author: Ahmet Kiremitci
// Description: Bridge from neutral adapter events to the shared ingest path

//! Event sink that turns neutral adapter events into recorded history.
//!
//! An adapter never touches SQL. It submits an [`AdapterEvent`], and this sink
//! maps it onto the shared ingest path:
//!
//! - `ChangesObserved` reads the reported project-relative paths through
//!   [`crate::observe`] and records one deduplicated change set.
//! - session, agent, model, run state and usage events update identity and
//!   segment state without inventing any fact the adapter did not report.
//!
//! The sink is bound to one project and one adapter descriptor, so it can only
//! record work for the tool it was created for. A capability an adapter does not
//! claim is never synthesized here: a tool that cannot report token usage never
//! sends [`AdapterEventKind::UsageReported`], and this sink does not estimate it.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;

use agentundo_core::integration::{
    AdapterEvent, AdapterEventKind, AgentIdentity, EventSink, IngestOutcome, ModelContext,
    SessionRef, ToolDescriptor,
};
use agentundo_core::{CoreError, CoreResult, Project, ProjectId};

use crate::integration_repository::IngestRequest;
use crate::observe::observe_changes;
use crate::storage::Storage;

/// Sink that records adapter events for one project and one tool.
pub struct StorageEventSink {
    storage: Storage,
    project: ProjectId,
    root: PathBuf,
    descriptor: ToolDescriptor,
    /// Agent last reported per session reference.
    ///
    /// This is a cache, not a source of truth: when it is empty the sink reads
    /// the newest recorded segment instead, so a restarted process does not
    /// lose a known identity.
    agents: Mutex<HashMap<String, AgentIdentity>>,
}

impl StorageEventSink {
    /// Creates a sink for one registered project and one adapter descriptor.
    pub fn new(storage: Storage, project: &Project, descriptor: ToolDescriptor) -> Self {
        Self {
            storage,
            project: project.id,
            root: project.root.clone(),
            descriptor,
            agents: Mutex::new(HashMap::new()),
        }
    }

    fn remember_agent(&self, session: &SessionRef, identity: &AgentIdentity) {
        if let Ok(mut agents) = self.agents.lock() {
            agents.insert(session.as_str().to_owned(), identity.clone());
        }
    }

    fn known_agent(&self, session: &SessionRef, scope: &str) -> CoreResult<Option<AgentIdentity>> {
        if let Ok(agents) = self.agents.lock() {
            if let Some(identity) = agents.get(session.as_str()) {
                return Ok(Some(identity.clone()));
            }
        }

        // A restarted process has no cache. The recorded segment is trusted
        // evidence, so the identity is reconstructed from it instead of guessed.
        let integrations = self.storage.integrations();
        let tool = self.registered_tool()?;
        let Some(session_id) = integrations.session_by_ref(self.project, tool, scope, session)?
        else {
            return Ok(None);
        };
        let Some(segment) = integrations.latest_segment(session_id)? else {
            return Ok(None);
        };
        let Some(agent) = integrations.agent_by_id(segment.agent)? else {
            return Ok(None);
        };
        let mut identity = AgentIdentity::new(&agent.name, agent.kind)?;
        if let Some(parent) = agent.parent {
            if let Some(parent) = integrations.agent_by_id(parent)? {
                identity = identity.with_parent(&parent.name)?;
            }
        }
        Ok(Some(identity))
    }

    fn registered_tool(&self) -> CoreResult<agentundo_core::ToolId> {
        let key = self.descriptor.key();
        self.storage
            .integrations()
            .tool(key)?
            .map(|record| record.id)
            .ok_or_else(|| CoreError::not_found("tool", key.as_str().to_owned()))
    }

    fn scope_of(event: &AdapterEvent) -> &str {
        event
            .context
            .instance
            .as_ref()
            .map_or("", |instance| instance.as_str())
    }

    fn ensure_tool(&self, event: &AdapterEvent) -> CoreResult<()> {
        if event.context.tool != *self.descriptor.key() {
            return Err(CoreError::invalid_input(
                "an event for another tool was submitted to this sink",
            ));
        }
        self.storage
            .integrations()
            .ensure_tool(&self.descriptor, event.at)?;
        Ok(())
    }

    fn session_id(&self, event: &AdapterEvent) -> CoreResult<Option<agentundo_core::SessionId>> {
        let tool = self.registered_tool()?;
        Ok(self.storage.integrations().session_by_ref(
            self.project,
            tool,
            Self::scope_of(event),
            &event.session,
        )?)
    }

    /// Records one changes event and returns its outcome.
    fn record_changes(
        &self,
        event: &AdapterEvent,
        operation: &agentundo_core::integration::OperationObservation,
        files: &[agentundo_core::integration::ObservedFile],
    ) -> CoreResult<IngestOutcome> {
        let relatives: BTreeSet<PathBuf> =
            files.iter().map(|file| file.path().to_path_buf()).collect();
        let changes = observe_changes(&self.storage, self.project, &self.root, &relatives)?;
        if changes.is_empty() {
            // The working tree already matches history: nothing changed, or the
            // built-in watcher recorded this revision first. The new, more
            // trustworthy metadata is attached as an annotation instead of a
            // second change set; the original record keeps its attribution.
            self.annotate_existing(event, operation, &relatives)?;
            return Ok(IngestOutcome::Applied);
        }

        let agent = self.known_agent(&event.session, Self::scope_of(event))?;
        let instance = event.context.instance.clone();
        let outcome = self
            .storage
            .integrations()
            .ingest_change_set(IngestRequest {
                project: self.project,
                tool: self.descriptor.clone(),
                instance,
                attribution: event.context.attribution.clone(),
                agent,
                session: event.session.clone(),
                parent_session: None,
                task_ref: None,
                at: event.at,
                kind: operation.kind,
                instruction: operation.instruction.clone(),
                external_ref: operation.external_ref.clone(),
                dedup_key: operation.dedup_key.clone(),
                model: operation.model.clone(),
                files: changes,
            })?;
        Ok(outcome)
    }

    /// Links trusted adapter metadata to a change set the watcher recorded first.
    ///
    /// Annotation happens only when every reported path belongs to the *same*
    /// newest recorded change set. A partial or ambiguous match is left alone:
    /// guessing which historical record a late event describes would misattribute
    /// history, which is worse than showing no link.
    fn annotate_existing(
        &self,
        event: &AdapterEvent,
        operation: &agentundo_core::integration::OperationObservation,
        relatives: &BTreeSet<PathBuf>,
    ) -> CoreResult<()> {
        if relatives.is_empty() {
            return Ok(());
        }
        let changes = self.storage.changes();
        let mut common: Option<agentundo_core::ChangeSetId> = None;
        for relative in relatives {
            let sets = changes.change_sets_for_file(self.project, relative, 1)?;
            let Some(first) = sets.first() else {
                return Ok(());
            };
            let Some(id) = first.id() else {
                return Ok(());
            };
            match common {
                None => common = Some(id),
                Some(existing) if existing != id => return Ok(()),
                Some(_) => {}
            }
        }
        let Some(change_set) = common else {
            return Ok(());
        };

        let integrations = self.storage.integrations();
        let tool = self.registered_tool()?;
        let instance = integrations.ensure_instance(
            self.project,
            tool,
            event.context.instance.as_ref(),
            event.at,
        )?;
        let session = self.session_id(event)?;
        let segment = match session {
            Some(session) => integrations.latest_segment(session)?,
            None => None,
        };
        let agent = match segment.as_ref() {
            Some(segment) => integrations
                .agent_by_id(segment.agent)?
                .map(|agent| agent.id),
            None => None,
        };
        integrations.annotate_change_set(
            self.project,
            change_set,
            tool,
            instance,
            agent,
            segment.map(|segment| segment.id),
            &operation.model,
            operation.external_ref.as_deref(),
            &event.context.attribution,
            event.at,
        )?;
        Ok(())
    }
}

impl EventSink for StorageEventSink {
    fn submit(&self, event: AdapterEvent) -> CoreResult<IngestOutcome> {
        event.validate()?;
        self.ensure_tool(&event)?;

        match &event.kind {
            AdapterEventKind::ChangesObserved { operation, files } => {
                self.record_changes(&event, operation, files)
            }
            AdapterEventKind::SessionStarted {
                agent,
                task_ref,
                parent,
            } => {
                let integrations = self.storage.integrations();
                let tool = self.registered_tool()?;
                let instance = self.storage.integrations().ensure_instance(
                    self.project,
                    tool,
                    event.context.instance.as_ref(),
                    event.at,
                )?;
                if let Some(agent) = agent {
                    integrations.ensure_agent(
                        self.project,
                        tool,
                        instance,
                        Self::scope_of(&event),
                        agent,
                        event.at,
                    )?;
                    self.remember_agent(&event.session, agent);
                }
                integrations.ensure_session(
                    self.project,
                    tool,
                    Self::scope_of(&event),
                    &event.session,
                    agent.as_ref(),
                    parent.as_ref(),
                    task_ref.as_deref(),
                    event.at,
                )?;
                Ok(IngestOutcome::Applied)
            }
            AdapterEventKind::SessionEnded => {
                let tool = self.registered_tool()?;
                self.storage.integrations().end_session_by_ref(
                    self.project,
                    tool,
                    Self::scope_of(&event),
                    &event.session,
                    event.at,
                )?;
                Ok(IngestOutcome::Applied)
            }
            AdapterEventKind::ModelChanged(model) => {
                if let Some(session) = self.session_id(&event)? {
                    // A model change before any segment exists has nothing to
                    // split; the first change event will open the segment.
                    let _ = self.storage.integrations().ensure_segment_for_session(
                        self.project,
                        session,
                        model,
                        event.at,
                    );
                }
                Ok(IngestOutcome::Applied)
            }
            AdapterEventKind::AgentChanged(identity) => {
                let integrations = self.storage.integrations();
                let tool = self.registered_tool()?;
                let instance = integrations.ensure_instance(
                    self.project,
                    tool,
                    event.context.instance.as_ref(),
                    event.at,
                )?;
                let agent = integrations.ensure_agent(
                    self.project,
                    tool,
                    instance,
                    Self::scope_of(&event),
                    identity,
                    event.at,
                )?;
                let session = integrations.ensure_session(
                    self.project,
                    tool,
                    Self::scope_of(&event),
                    &event.session,
                    Some(identity),
                    None,
                    None,
                    event.at,
                )?;
                integrations.switch_agent(
                    self.project,
                    session,
                    agent,
                    &ModelContext::unknown(),
                    event.at,
                )?;
                self.remember_agent(&event.session, identity);
                Ok(IngestOutcome::Applied)
            }
            AdapterEventKind::RunStateChanged(state) => {
                if let Some(session) = self.session_id(&event)? {
                    if let Some(segment) = self.storage.integrations().latest_segment(session)? {
                        self.storage
                            .integrations()
                            .set_run_state(segment.id, *state)?;
                    }
                }
                Ok(IngestOutcome::Applied)
            }
            AdapterEventKind::UsageReported(usage) => {
                if let Some(session) = self.session_id(&event)? {
                    if let Some(segment) = self.storage.integrations().latest_segment(session)? {
                        self.storage.integrations().add_usage(segment.id, *usage)?;
                    }
                }
                Ok(IngestOutcome::Applied)
            }
            AdapterEventKind::OperationRecorded(_) => {
                // An operation without a change set carries no recoverable work.
                // It is accepted so a push adapter does not have to filter it.
                Ok(IngestOutcome::Applied)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentundo_core::integration::{
        AdapterCapability, AgentIdentity, AgentKind, Attribution, AttributionConfidence,
        CapabilitySet, CapabilitySupport, IntegrationMechanism, ObservedFile, OperationKind,
        OperationObservation, ToolEventContext, ToolKey,
    };
    use agentundo_core::{ProjectRepository, Timestamp};
    use std::path::Path;

    use crate::data_dir::DataPaths;

    fn project_fixture() -> (tempfile::TempDir, Storage, Project, ToolDescriptor) {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        std::fs::create_dir_all(root.join("src")).expect("project dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("paths");
        let storage = Storage::open(paths).expect("opens");
        let project = storage.projects().register(&root, None).expect("registers");
        let capabilities = CapabilitySet::new([
            CapabilitySupport::new(
                AdapterCapability::FileChanges,
                IntegrationMechanism::StateFile,
            ),
            CapabilitySupport::new(
                AdapterCapability::SessionDetection,
                IntegrationMechanism::StateFile,
            ),
            CapabilitySupport::new(
                AdapterCapability::AgentDetection,
                IntegrationMechanism::StateFile,
            ),
        ])
        .expect("capabilities");
        let descriptor = ToolDescriptor::new(
            ToolKey::new("opencode").expect("key"),
            "OpenCode",
            capabilities,
        )
        .expect("descriptor");
        (temp, storage, project, descriptor)
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_millis(millis).expect("timestamp")
    }

    fn event(
        project: ProjectId,
        session: &str,
        kind: AdapterEventKind,
        at: Timestamp,
    ) -> AdapterEvent {
        AdapterEvent::new(
            ToolEventContext {
                tool: ToolKey::new("opencode").expect("key"),
                instance: None,
                attribution: Attribution::new("opencode.database", AttributionConfidence::Reported)
                    .expect("attribution"),
            },
            project,
            SessionRef::new(session).expect("session"),
            at,
            kind,
        )
    }

    #[test]
    fn a_change_the_watcher_recorded_first_is_annotated_not_duplicated() {
        let (temp, storage, project, descriptor) = project_fixture();
        std::fs::write(project.root.join("src/a.rs"), b"fn main() {}").expect("writes");

        // The watcher records the revision first, with no agent identity.
        let files = {
            let mut relatives = BTreeSet::new();
            relatives.insert(PathBuf::from("src/a.rs"));
            observe_changes(&storage, project.id, &project.root, &relatives).expect("observes")
        };
        assert!(!files.is_empty());
        let watcher = ToolDescriptor::new(
            ToolKey::new("watcher").expect("key"),
            "Watcher",
            CapabilitySet::new([CapabilitySupport::new(
                AdapterCapability::FileChanges,
                IntegrationMechanism::FileWatch,
            )])
            .expect("capabilities"),
        )
        .expect("descriptor");
        let first = storage
            .integrations()
            .ingest_change_set(IngestRequest {
                project: project.id,
                tool: watcher,
                instance: None,
                attribution: Attribution::new(
                    "watcher.filesystem",
                    AttributionConfidence::Observed,
                )
                .expect("attribution"),
                agent: None,
                session: SessionRef::new("watch-1").expect("session"),
                parent_session: None,
                task_ref: None,
                at: at(1_000),
                kind: OperationKind::Agent,
                instruction: None,
                external_ref: None,
                dedup_key: None,
                model: ModelContext::unknown(),
                files,
            })
            .expect("records");
        let IngestOutcome::Recorded { change_set } = first else {
            panic!("the watcher record must be new");
        };

        // The adapter now learns the same revision together with a trusted
        // agent. It must not record a second change set.
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("main", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(2_000),
        ))
        .expect("session");
        let outcome = sink
            .submit(event(
                project.id,
                "ses-1",
                AdapterEventKind::ChangesObserved {
                    operation: OperationObservation {
                        kind: OperationKind::Agent,
                        instruction: None,
                        external_ref: Some("part-1".to_string()),
                        dedup_key: Some("opencode:ses-1:part-1".to_string()),
                        model: ModelContext::unknown()
                            .with_model("deepseek")
                            .expect("model"),
                    },
                    files: vec![ObservedFile::new("src/a.rs").expect("file")],
                },
                at(2_100),
            ))
            .expect("submits");
        assert_eq!(outcome, IngestOutcome::Applied);

        let sets = storage
            .changes()
            .change_sets_for_file(project.id, Path::new("src/a.rs"), 10)
            .expect("reads");
        assert_eq!(sets.len(), 1, "the same revision is recorded once");

        // The original attribution is untouched.
        let attribution = storage
            .integrations()
            .change_set_attribution(change_set)
            .expect("reads")
            .expect("attribution");
        assert_eq!(attribution.tool.as_deref(), Some("watcher"));
        assert_eq!(attribution.agent, None);

        // The trusted metadata is linked explicitly, without rewriting history.
        let annotations: i64 = storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT COUNT(*) FROM change_set_annotations WHERE change_set_id = ?1",
                    [change_set.get()],
                    |row| row.get(0),
                )?)
            })
            .expect("reads");
        assert_eq!(annotations, 1);

        // Re-delivery does not add another annotation or change set.
        let again = sink
            .submit(event(
                project.id,
                "ses-1",
                AdapterEventKind::ChangesObserved {
                    operation: OperationObservation {
                        kind: OperationKind::Agent,
                        instruction: None,
                        external_ref: Some("part-1".to_string()),
                        dedup_key: Some("opencode:ses-1:part-1".to_string()),
                        model: ModelContext::unknown(),
                    },
                    files: vec![ObservedFile::new("src/a.rs").expect("file")],
                },
                at(2_200),
            ))
            .expect("submits");
        assert_eq!(again, IngestOutcome::Applied);
        let annotations: i64 = storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT COUNT(*) FROM change_set_annotations WHERE change_set_id = ?1",
                    [change_set.get()],
                    |row| row.get(0),
                )?)
            })
            .expect("reads");
        assert_eq!(annotations, 1);
        let _ = temp;
    }

    #[test]
    fn an_unrelated_delivery_never_annotates_an_old_change() {
        let (_temp, storage, project, descriptor) = project_fixture();
        std::fs::write(project.root.join("src/a.rs"), b"one").expect("writes");
        std::fs::write(project.root.join("src/b.rs"), b"two").expect("writes");
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("main", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");
        let _ = sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::ChangesObserved {
                operation: OperationObservation {
                    kind: OperationKind::Agent,
                    instruction: None,
                    external_ref: None,
                    dedup_key: Some("first".to_string()),
                    model: ModelContext::unknown(),
                },
                files: vec![ObservedFile::new("src/a.rs").expect("file")],
            },
            at(1_100),
        ));
        // A file nobody recorded has no change set to annotate.
        let outcome = sink
            .submit(event(
                project.id,
                "ses-1",
                AdapterEventKind::ChangesObserved {
                    operation: OperationObservation {
                        kind: OperationKind::Agent,
                        instruction: None,
                        external_ref: None,
                        dedup_key: Some("second".to_string()),
                        model: ModelContext::unknown(),
                    },
                    files: vec![ObservedFile::new("src/b.rs").expect("file")],
                },
                at(1_200),
            ))
            .expect("submits");
        let IngestOutcome::Recorded { .. } = outcome else {
            panic!("the first sight of b.rs must be recorded");
        };
    }
}
