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

use crate::integration_repository::{IngestRequest, OperationAttributionRequest};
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

        // A restarted process has no cache, and every poll builds a fresh sink.
        // The session row is reported evidence: it keeps the agent name the
        // adapter saw when the session started, so a change that arrives in a
        // later poll is still attributed to the agent that made it.
        let integrations = self.storage.integrations();
        let tool = self.registered_tool()?;
        let Some(session_id) = integrations.session_by_ref(self.project, tool, scope, session)?
        else {
            return Ok(None);
        };
        if let Some(name) = integrations.session_agent_name(session_id)? {
            if let Some(agent) = integrations.agent(self.project, tool, scope, &name)? {
                let mut identity = AgentIdentity::new(&agent.name, agent.kind)?;
                if let Some(parent) = agent.parent {
                    if let Some(parent) = integrations.agent_by_id(parent)? {
                        identity = identity.with_parent(&parent.name)?;
                    }
                }
                return Ok(Some(identity));
            }
        }
        // Without a recorded name, the newest segment is the next best evidence.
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
            return self.annotate_existing(event, operation, &relatives);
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

    /// Attributes the changes the watcher recorded inside one reported window.
    ///
    /// A shell command reports when it ran and what it ran, never which files it
    /// wrote; its file changes therefore reach the history through the built-in
    /// watcher, with no identity. This handler turns that honest "unknown" into
    /// an attribution only when the evidence supports it, and leaves it unknown
    /// otherwise:
    ///
    /// - no window: the legacy "an operation happened" event, recorded nowhere;
    /// - no stored session: nothing to attribute to;
    /// - a second adapter session active during the window: ambiguous;
    /// - no unattributed change set inside the window: nothing to attribute.
    ///
    /// Every check runs inside the repository's single transaction, so a failed
    /// or ambiguous delivery claims no deduplication key and writes nothing. The
    /// handler never records a change set: the watcher already did.
    fn record_operation(
        &self,
        event: &AdapterEvent,
        operation: &agentundo_core::integration::OperationObservation,
    ) -> CoreResult<IngestOutcome> {
        let Some(window) = operation.window else {
            // Without a reported window the event carries no correlation
            // evidence. It is accepted so a push adapter need not filter it.
            return Ok(IngestOutcome::Applied);
        };
        let Some(session) = self.session_id(event)? else {
            return Ok(IngestOutcome::Applied);
        };
        let tool = self.registered_tool()?;
        let scope = Self::scope_of(event);
        // The agent comes only from stored evidence: the session row or an
        // existing segment. A session that never reported one keeps a NULL
        // agent, because a window proves the work ran while the session was open,
        // not who was driving it.
        let agent = self.known_agent(&event.session, scope)?;
        self.storage
            .integrations()
            .attribute_operation_window(OperationAttributionRequest {
                project: self.project,
                session,
                window,
                tool,
                scope,
                instance: event.context.instance.as_ref(),
                agent: agent.as_ref(),
                model: &operation.model,
                external_ref: operation.external_ref.as_deref(),
                dedup_key: operation.dedup_key.as_deref(),
                attribution: &event.context.attribution,
                at: event.at,
            })
            .map_err(CoreError::from)
    }

    /// Links trusted adapter metadata to a change set the watcher recorded first.
    ///
    /// Annotation happens only when every reported path belongs to the *same*
    /// newest recorded change set. A partial or ambiguous match is left alone:
    /// guessing which historical record a late event describes would misattribute
    /// history, which is worse than showing no link.
    ///
    /// The annotation may also be the first attributed signal of a session: a
    /// constant agent never emits `AgentChanged`, so nothing else would ever open
    /// the first segment. The agent is therefore resolved from reported evidence
    /// (the session row, the agent cache, or an existing segment) exactly as the
    /// recording path resolves it, and when no segment exists yet a new one is
    /// opened before the annotation, so the fact it produces carries its agent
    /// and segment. Without such evidence nothing is invented: the annotation
    /// stays provider/model only.
    fn annotate_existing(
        &self,
        event: &AdapterEvent,
        operation: &agentundo_core::integration::OperationObservation,
        relatives: &BTreeSet<PathBuf>,
    ) -> CoreResult<IngestOutcome> {
        if relatives.is_empty() {
            return Ok(IngestOutcome::Applied);
        }
        let changes = self.storage.changes();
        let mut common: Option<agentundo_core::ChangeSetId> = None;
        for relative in relatives {
            let sets = changes.change_sets_for_file(self.project, relative, 1)?;
            let Some(first) = sets.first() else {
                return Ok(IngestOutcome::Applied);
            };
            let Some(id) = first.id() else {
                return Ok(IngestOutcome::Applied);
            };
            match common {
                None => common = Some(id),
                Some(existing) if existing != id => return Ok(IngestOutcome::Applied),
                Some(_) => {}
            }
        }
        // Without a recorded change set there is nothing to annotate, so the
        // delivery is not claimed: it may still be annotatable on a retry.
        let Some(change_set) = common else {
            return Ok(IngestOutcome::Applied);
        };

        let integrations = self.storage.integrations();
        let tool = self.registered_tool()?;
        let scope = Self::scope_of(event);
        let instance = integrations.ensure_instance(
            self.project,
            tool,
            event.context.instance.as_ref(),
            event.at,
        )?;
        let session = self.session_id(event)?;
        let latest = match session {
            Some(session) => integrations.latest_segment(session)?,
            None => None,
        };
        let (agent, segment) = match latest {
            // A segment already in use identifies the work; its agent is the one
            // that was actually running when the revision was recorded.
            Some(segment) => {
                let agent = integrations
                    .agent_by_id(segment.agent)?
                    .map(|agent| agent.id);
                (agent, Some(segment.id))
            }
            // No segment exists yet, so this annotation opens the first one from
            // the agent the session reported. Without a reported agent the work
            // stays honestly unknown.
            None => match (session, self.known_agent(&event.session, scope)?) {
                (Some(session), Some(identity)) => {
                    let agent = integrations.ensure_agent(
                        self.project,
                        tool,
                        instance,
                        scope,
                        &identity,
                        event.at,
                    )?;
                    let segment = integrations.ensure_segment(
                        self.project,
                        session,
                        agent,
                        &operation.model,
                        event.at,
                    )?;
                    (Some(agent), Some(segment))
                }
                _ => (None, None),
            },
        };

        integrations
            .annotate_change_set_with_claim(
                self.project,
                change_set,
                tool,
                scope,
                instance,
                agent,
                segment,
                &operation.model,
                operation.external_ref.as_deref(),
                operation.dedup_key.as_deref(),
                &event.context.attribution,
                event.at,
            )
            .map_err(CoreError::from)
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
                    let integrations = self.storage.integrations();
                    if integrations.latest_segment(session)?.is_some() {
                        // A reported model change splits the segment that is
                        // already running.
                        integrations.ensure_segment_for_session(
                            self.project,
                            session,
                            model,
                            event.at,
                        )?;
                    } else if let Some(identity) =
                        self.known_agent(&event.session, Self::scope_of(&event))?
                    {
                        // The first model report of a session with no segment is
                        // the first attributed signal: it opens the first
                        // segment. The agent comes only from reported evidence;
                        // a session without one keeps no segment instead of
                        // inventing an identity.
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
                            &identity,
                            event.at,
                        )?;
                        integrations.ensure_segment(
                            self.project,
                            session,
                            agent,
                            model,
                            event.at,
                        )?;
                    }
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
            AdapterEventKind::OperationRecorded(operation) => {
                self.record_operation(&event, operation)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentundo_core::integration::event::TimeWindow;
    use agentundo_core::integration::{
        AdapterCapability, AgentIdentity, AgentKind, Attribution, AttributionConfidence,
        CapabilitySet, CapabilitySupport, IntegrationMechanism, ObservedFile, OperationKind,
        OperationObservation, RunState, ToolEventContext, ToolKey, UsageReport,
    };
    use agentundo_core::{
        AgentId, ChangeSet, ChangeSetId, FileChange, FileState, ProjectRepository, SessionId,
        SnapshotStore, Timestamp,
    };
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
                        window: None,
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

        // Re-delivery finds the completed claim. It is a duplicate: neither
        // another annotation nor another change set is written.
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
                        window: None,
                    },
                    files: vec![ObservedFile::new("src/a.rs").expect("file")],
                },
                at(2_200),
            ))
            .expect("submits");
        assert_eq!(
            again,
            IngestOutcome::Duplicate {
                change_set: Some(change_set)
            }
        );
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
                    window: None,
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
                        window: None,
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

    /// Every poll builds a fresh sink, so the in-memory agent cache is empty by
    /// the time a change is reported. The agent of the change must still come
    /// from reported evidence, otherwise the operation, its segment and the whole
    /// tree above the change set lose their identity.
    #[test]
    fn a_change_in_a_later_poll_keeps_the_agent_the_session_reported() {
        let (temp, storage, project, descriptor) = project_fixture();
        std::fs::write(project.root.join("src/a.rs"), b"fn main() {}\n").expect("writes");
        let agent = AgentIdentity::new("build", AgentKind::Unknown).expect("agent");
        let descriptor_for_first = descriptor.clone();

        // First poll: the session is announced and remembered, then the sink goes
        // away exactly as it does when a poll ends.
        {
            let sink = StorageEventSink::new(storage.clone(), &project, descriptor_for_first);
            sink.submit(event(
                project.id,
                "ses-1",
                AdapterEventKind::SessionStarted {
                    agent: Some(agent.clone()),
                    task_ref: None,
                    parent: None,
                },
                at(1_000),
            ))
            .expect("session");
        }

        // Second poll: a new sink, a real change, and a model.
        std::fs::write(project.root.join("src/a.rs"), b"fn main() {\n}\n").expect("writes");
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        let model = ModelContext::unknown()
            .with_provider("evren")
            .expect("provider")
            .with_model("glm-5.3")
            .expect("model");
        let outcome = sink
            .submit(event(
                project.id,
                "ses-1",
                AdapterEventKind::ChangesObserved {
                    operation: OperationObservation {
                        kind: OperationKind::Agent,
                        instruction: None,
                        external_ref: Some("call_1".to_string()),
                        dedup_key: Some("opencode:ses-1:msg_1:0".to_string()),
                        model: model.clone(),
                        window: None,
                    },
                    files: vec![ObservedFile::new("src/a.rs").expect("file")],
                },
                at(2_000),
            ))
            .expect("submits");
        let IngestOutcome::Recorded { change_set } = outcome else {
            panic!("a new revision must be recorded");
        };

        let integrations = storage.integrations();
        let tool = integrations
            .tool(&ToolKey::new("opencode").expect("key"))
            .expect("tool")
            .expect("registered");
        let session = integrations
            .session_by_ref(
                project.id,
                tool.id,
                "",
                &SessionRef::new("ses-1").expect("session"),
            )
            .expect("lookup")
            .expect("session");
        let segment = integrations
            .latest_segment(session)
            .expect("segment lookup")
            .expect("a change with an agent creates a segment");
        assert!(segment.agent.get() > 0);
        assert_eq!(segment.provider.as_deref(), Some("evren"));
        assert_eq!(segment.model.as_deref(), Some("glm-5.3"));
        assert_eq!(segment.session, session);

        // The change set is attributed to that agent and segment.
        let attribution = integrations
            .change_set_attribution(change_set)
            .expect("attribution")
            .expect("recorded");
        assert_eq!(attribution.agent.as_deref(), Some("build"));
        assert_eq!(attribution.execution_segment, Some(segment.id));
        assert_eq!(attribution.provider.as_deref(), Some("evren"));
        assert_eq!(attribution.model.as_deref(), Some("glm-5.3"));

        let stored = integrations
            .agent_by_id(segment.agent)
            .expect("agent lookup")
            .expect("agent exists");
        assert_eq!(stored.name, "build");
        let _ = temp;
    }

    /// Resolves the local session an adapter reference maps to.
    fn session_of(storage: &Storage, project: ProjectId, reference: &str) -> SessionId {
        let integrations = storage.integrations();
        let tool = integrations
            .tool(&ToolKey::new("opencode").expect("key"))
            .expect("tool")
            .expect("registered");
        integrations
            .session_by_ref(
                project,
                tool.id,
                "",
                &SessionRef::new(reference).expect("reference"),
            )
            .expect("lookup")
            .expect("session")
    }

    /// Records one revision exactly as the built-in watcher does: no agent, no
    /// segment and no deduplication key.
    fn watcher_records(
        storage: &Storage,
        project: &Project,
        path: &str,
        at: Timestamp,
    ) -> ChangeSetId {
        let relatives = BTreeSet::from([PathBuf::from(path)]);
        let files =
            observe_changes(storage, project.id, &project.root, &relatives).expect("observes");
        assert!(!files.is_empty(), "the watcher must see a new revision");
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
        let outcome = storage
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
                at,
                kind: OperationKind::Agent,
                instruction: None,
                external_ref: None,
                dedup_key: None,
                model: ModelContext::unknown(),
                files,
            })
            .expect("records");
        match outcome {
            IngestOutcome::Recorded { change_set } => change_set,
            other => panic!("the watcher record must be new: {other:?}"),
        }
    }

    fn changes_event(
        project: ProjectId,
        session: &str,
        path: &str,
        dedup_key: Option<&str>,
        external_ref: Option<&str>,
        model: ModelContext,
        at: Timestamp,
    ) -> AdapterEvent {
        event(
            project,
            session,
            AdapterEventKind::ChangesObserved {
                operation: OperationObservation {
                    kind: OperationKind::Agent,
                    instruction: None,
                    external_ref: external_ref.map(ToString::to_string),
                    dedup_key: dedup_key.map(ToString::to_string),
                    model,
                    window: None,
                },
                files: vec![ObservedFile::new(path).expect("file")],
            },
            at,
        )
    }

    /// Effective attribution of one change set, as the tracking tree reads it:
    /// the annotation overrides the operation per field.
    fn fact(
        storage: &Storage,
        change_set: ChangeSetId,
    ) -> (Option<i64>, Option<i64>, Option<String>, Option<String>) {
        storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT agent_id, segment_id, provider, model
                     FROM change_set_facts WHERE change_set_id = ?1",
                    [change_set.get()],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )?)
            })
            .expect("reads the fact")
    }

    fn annotation_count(storage: &Storage, change_set: ChangeSetId) -> i64 {
        storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT COUNT(*) FROM change_set_annotations WHERE change_set_id = ?1",
                    [change_set.get()],
                    |row| row.get(0),
                )?)
            })
            .expect("counts annotations")
    }

    /// Every recorded ledger row for one deduplication key; the change set is
    /// `None` only while the delivery is still inside its transaction.
    fn ledger_change_sets(storage: &Storage, key: &str) -> Vec<Option<i64>> {
        storage
            .database()
            .with_connection(|connection| {
                let mut statement = connection
                    .prepare("SELECT change_set_id FROM integration_events WHERE dedup_key = ?1")?;
                let rows = statement
                    .query_map([key], |row| row.get::<_, Option<i64>>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .expect("reads the ledger")
    }

    fn segment_rows(storage: &Storage, session: SessionId) -> i64 {
        storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT COUNT(*) FROM execution_segments WHERE session_id = ?1",
                    [session.get()],
                    |row| row.get(0),
                )?)
            })
            .expect("counts segments")
    }

    fn agent_rows(storage: &Storage) -> i64 {
        storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row("SELECT COUNT(*) FROM agents", [], |row| row.get(0))?)
            })
            .expect("counts agents")
    }

    /// The live sequence: the session and its agent start, the adapter reports
    /// a model while no segment exists yet, the watcher records the revision
    /// first, and only then does the adapter report the same revision with its
    /// deduplication key. The model report must open the first segment and the
    /// later annotation must carry that identity.
    #[test]
    fn the_first_model_change_opens_the_first_segment_from_the_reported_agent() {
        let (temp, storage, project, descriptor) = project_fixture();
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");

        let model = ModelContext::unknown()
            .with_provider("evren")
            .expect("provider")
            .with_model("glm-5.3")
            .expect("model");
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::ModelChanged(model.clone()),
            at(1_100),
        ))
        .expect("model");

        let integrations = storage.integrations();
        let session = session_of(&storage, project.id, "ses-1");
        let segment = integrations
            .latest_segment(session)
            .expect("lookup")
            .expect("the first model report opens the first segment");
        assert_eq!(segment.provider.as_deref(), Some("evren"));
        assert_eq!(segment.model.as_deref(), Some("glm-5.3"));
        let stored = integrations
            .agent_by_id(segment.agent)
            .expect("lookup")
            .expect("agent");
        assert_eq!(stored.name, "build");

        // The watcher records the revision first, with no identity at all.
        std::fs::write(project.root.join("src/live.rs"), b"fn live() {}\n").expect("writes");
        let change_set = watcher_records(&storage, &project, "src/live.rs", at(1_200));

        let outcome = sink
            .submit(changes_event(
                project.id,
                "ses-1",
                "src/live.rs",
                Some("opencode:ses-1:part-live"),
                Some("part-live"),
                model,
                at(2_000),
            ))
            .expect("annotates");
        assert_eq!(outcome, IngestOutcome::Applied);
        assert_eq!(
            storage
                .changes()
                .change_sets_for_file(project.id, Path::new("src/live.rs"), 10)
                .expect("reads")
                .len(),
            1,
            "the watcher record is annotated, never duplicated"
        );
        assert_eq!(
            fact(&storage, change_set),
            (
                Some(segment.agent.get()),
                Some(segment.id.get()),
                Some("evren".to_string()),
                Some("glm-5.3".to_string())
            ),
            "the fact carries the identity the annotation reported"
        );
        // The original watcher operation is not rewritten.
        let attribution = integrations
            .change_set_attribution(change_set)
            .expect("reads")
            .expect("attribution");
        assert_eq!(attribution.tool.as_deref(), Some("watcher"));
        assert_eq!(attribution.agent, None);
        let _ = temp;
    }

    /// The first attributed signal of a session may be the annotation itself: a
    /// constant agent never emits `AgentChanged`. The annotation must therefore
    /// open the segment from reported evidence, link the fact to it, and claim
    /// its delivery in the ledger.
    #[test]
    fn a_watcher_first_annotation_opens_the_segment_and_claims_the_ledger() {
        let (temp, storage, project, descriptor) = project_fixture();
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");
        std::fs::write(project.root.join("src/live.rs"), b"fn live() {}\n").expect("writes");
        let change_set = watcher_records(&storage, &project, "src/live.rs", at(1_100));

        let model = ModelContext::unknown()
            .with_provider("evren")
            .expect("provider")
            .with_model("glm-5.3")
            .expect("model");
        let outcome = sink
            .submit(changes_event(
                project.id,
                "ses-1",
                "src/live.rs",
                Some("opencode:ses-1:part-1"),
                Some("part-1"),
                model,
                at(2_000),
            ))
            .expect("annotates");
        assert_eq!(outcome, IngestOutcome::Applied);

        let session = session_of(&storage, project.id, "ses-1");
        let segment = storage
            .integrations()
            .latest_segment(session)
            .expect("lookup")
            .expect("the annotation opens the first segment");
        assert_eq!(
            fact(&storage, change_set),
            (
                Some(segment.agent.get()),
                Some(segment.id.get()),
                Some("evren".to_string()),
                Some("glm-5.3".to_string())
            )
        );
        assert_eq!(
            storage
                .changes()
                .change_sets_for_file(project.id, Path::new("src/live.rs"), 10)
                .expect("reads")
                .len(),
            1,
            "the annotate path never inserts a change set"
        );
        assert_eq!(
            ledger_change_sets(&storage, "opencode:ses-1:part-1"),
            vec![Some(change_set.get())],
            "the delivered event is claimed and completed with its change set"
        );
        assert_eq!(annotation_count(&storage, change_set), 1);
        let _ = temp;
    }

    #[test]
    fn the_same_annotated_delivery_twice_is_a_duplicate() {
        let (temp, storage, project, descriptor) = project_fixture();
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");
        std::fs::write(project.root.join("src/live.rs"), b"fn live() {}\n").expect("writes");
        let change_set = watcher_records(&storage, &project, "src/live.rs", at(1_100));

        let model = ModelContext::unknown()
            .with_model("glm-5.3")
            .expect("model");
        let delivery = |at: Timestamp| {
            changes_event(
                project.id,
                "ses-1",
                "src/live.rs",
                Some("opencode:ses-1:part-1"),
                Some("part-1"),
                model.clone(),
                at,
            )
        };
        assert_eq!(
            sink.submit(delivery(at(2_000))).expect("annotates"),
            IngestOutcome::Applied
        );
        assert_eq!(
            sink.submit(delivery(at(2_100))).expect("submits again"),
            IngestOutcome::Duplicate {
                change_set: Some(change_set)
            }
        );

        assert_eq!(
            ledger_change_sets(&storage, "opencode:ses-1:part-1"),
            vec![Some(change_set.get())],
            "one delivery, one ledger row"
        );
        assert_eq!(
            annotation_count(&storage, change_set),
            1,
            "a duplicate never annotates twice"
        );
        assert_eq!(
            storage
                .changes()
                .change_sets_for_file(project.id, Path::new("src/live.rs"), 10)
                .expect("reads")
                .len(),
            1
        );
        let _ = temp;
    }

    /// Honest unknown: without a reported agent neither the model report nor the
    /// annotation may invent one, and the fact keeps a NULL agent and segment.
    #[test]
    fn without_a_reported_agent_no_segment_opens_and_the_fact_stays_unknown() {
        let (temp, storage, project, descriptor) = project_fixture();
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: None,
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");

        let model = ModelContext::unknown()
            .with_provider("evren")
            .expect("provider")
            .with_model("glm-5.3")
            .expect("model");
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::ModelChanged(model.clone()),
            at(1_100),
        ))
        .expect("model");

        let session = session_of(&storage, project.id, "ses-1");
        assert_eq!(segment_rows(&storage, session), 0);
        assert_eq!(agent_rows(&storage), 0, "no identity is fabricated");

        std::fs::write(project.root.join("src/live.rs"), b"fn live() {}\n").expect("writes");
        let change_set = watcher_records(&storage, &project, "src/live.rs", at(1_200));
        let outcome = sink
            .submit(changes_event(
                project.id,
                "ses-1",
                "src/live.rs",
                Some("opencode:ses-1:part-unknown"),
                None,
                model,
                at(2_000),
            ))
            .expect("annotates");
        assert_eq!(outcome, IngestOutcome::Applied);

        assert_eq!(segment_rows(&storage, session), 0);
        assert_eq!(agent_rows(&storage), 0);
        assert_eq!(
            fact(&storage, change_set),
            (
                None,
                None,
                Some("evren".to_string()),
                Some("glm-5.3".to_string())
            ),
            "provider and model are reported; identity stays unknown"
        );
        assert_eq!(
            ledger_change_sets(&storage, "opencode:ses-1:part-unknown"),
            vec![Some(change_set.get())]
        );
        let _ = temp;
    }

    /// Usage and run state are segment facts, so they land only after the
    /// segment exists. The segment that a model report opens is that target.
    #[test]
    fn usage_and_run_state_follow_the_segment_the_model_change_opened() {
        let (temp, storage, project, descriptor) = project_fixture();
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::ModelChanged(
                ModelContext::unknown()
                    .with_model("glm-5.3")
                    .expect("model"),
            ),
            at(1_100),
        ))
        .expect("model");
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::UsageReported(UsageReport::new(120, 30)),
            at(1_200),
        ))
        .expect("usage");
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::RunStateChanged(RunState::Working),
            at(1_300),
        ))
        .expect("state");

        let session = session_of(&storage, project.id, "ses-1");
        let segment = storage
            .integrations()
            .latest_segment(session)
            .expect("lookup")
            .expect("segment");
        let tokens: (i64, i64) = storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT tokens_input, tokens_output FROM execution_segments WHERE id = ?1",
                    [segment.id.get()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })
            .expect("reads usage");
        assert_eq!(tokens, (120, 30));
        assert_eq!(
            storage
                .integrations()
                .segment(segment.id)
                .expect("lookup")
                .expect("segment")
                .run_state,
            Some(RunState::Working)
        );
        let _ = temp;
    }

    // --- Shell operation windows ------------------------------------------------
    //
    // A shell call reports when it ran but never which files it wrote. These
    // tests cover the only safe use of that window: attributing changes the
    // watcher already recorded, and only when nothing else could explain them.

    /// Builds one `OperationRecorded` event, optionally carrying a window.
    fn operation_event(
        project: ProjectId,
        session: &str,
        window: Option<TimeWindow>,
        dedup_key: &str,
        external_ref: Option<&str>,
        model: ModelContext,
        at: Timestamp,
    ) -> AdapterEvent {
        let mut built = event(
            project,
            session,
            AdapterEventKind::OperationRecorded(OperationObservation {
                kind: OperationKind::Agent,
                instruction: None,
                external_ref: external_ref.map(ToString::to_string),
                dedup_key: Some(dedup_key.to_string()),
                model,
                window,
            }),
            at,
        );
        built.context.attribution =
            Attribution::new("opencode.shell-window", AttributionConfidence::Observed)
                .expect("attribution");
        built
    }

    fn window(start: i64, end: i64) -> TimeWindow {
        TimeWindow::new(at(start), at(end)).expect("a valid window")
    }

    /// Effective tool of a change set, as the tracking tree resolves it.
    fn effective_tool(storage: &Storage, change_set: ChangeSetId) -> Option<String> {
        storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT t.key FROM change_set_facts f
                     LEFT JOIN tools t ON t.id = f.tool_id
                     WHERE f.change_set_id = ?1",
                    [change_set.get()],
                    |row| row.get::<_, Option<String>>(0),
                )?)
            })
            .expect("reads the tool")
    }

    /// Records the session and returns a model context the shell event carries.
    fn reported_model() -> ModelContext {
        ModelContext::unknown()
            .with_provider("evren")
            .expect("provider")
            .with_model("glm-5.3")
            .expect("model")
    }

    /// The happy path: one session, one watcher-recorded revision inside the
    /// window. The change set the watcher recorded gains the session's agent, a
    /// segment and the reported model, and the delivery is recorded once in the
    /// ledger.
    #[test]
    fn a_shell_window_attributes_the_watcher_change_to_the_session_agent() {
        let (temp, storage, project, descriptor) = project_fixture();
        std::fs::write(project.root.join("src/a.rs"), b"fn main() {}\n").expect("writes");
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");

        let change_set = watcher_records(&storage, &project, "src/a.rs", at(3_000));

        let outcome = sink
            .submit(operation_event(
                project.id,
                "ses-1",
                Some(window(2_000, 4_000)),
                "opencode:ses-1:call_shell:shell",
                Some("call_shell"),
                reported_model(),
                at(4_000),
            ))
            .expect("submits");
        assert_eq!(outcome, IngestOutcome::Applied);

        let (agent_id, segment_id, provider, model) = fact(&storage, change_set);
        assert!(agent_id.is_some(), "the session agent is attributed");
        assert!(segment_id.is_some(), "the attribution opens a segment");
        assert_eq!(provider.as_deref(), Some("evren"));
        assert_eq!(model.as_deref(), Some("glm-5.3"));
        assert_eq!(annotation_count(&storage, change_set), 1);
        assert_eq!(
            effective_tool(&storage, change_set).as_deref(),
            Some("opencode"),
            "the tool that ran the command now owns the change"
        );
        let attributed = storage
            .integrations()
            .agent_by_id(AgentId::new(agent_id.expect("agent")).expect("agent id"))
            .expect("lookup")
            .expect("stored");
        assert_eq!(attributed.name, "build");
        assert_eq!(
            ledger_change_sets(&storage, "opencode:ses-1:call_shell:shell"),
            vec![Some(change_set.get())],
            "the delivery points at the change set it attributed"
        );
        let _ = temp;
    }

    /// A second adapter session active during the same window makes the work
    /// ambiguous. Nothing may be attributed, because either agent could have
    /// produced the revision.
    #[test]
    fn a_second_active_agent_session_blocks_attribution() {
        let (temp, storage, project, descriptor) = project_fixture();
        std::fs::write(project.root.join("src/a.rs"), b"fn main() {}\n").expect("writes");
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        for (session, name, at_ms) in [("ses-1", "build", 1_000), ("ses-2", "review", 1_500)] {
            sink.submit(event(
                project.id,
                session,
                AdapterEventKind::SessionStarted {
                    agent: Some(AgentIdentity::new(name, AgentKind::Main).expect("agent")),
                    task_ref: None,
                    parent: None,
                },
                at(at_ms),
            ))
            .expect("session");
        }
        let change_set = watcher_records(&storage, &project, "src/a.rs", at(3_000));

        let outcome = sink
            .submit(operation_event(
                project.id,
                "ses-1",
                Some(window(2_000, 4_000)),
                "opencode:ses-1:call_shell:shell",
                Some("call_shell"),
                reported_model(),
                at(4_000),
            ))
            .expect("submits");
        assert_eq!(outcome, IngestOutcome::Applied);

        assert_eq!(annotation_count(&storage, change_set), 0);
        assert_eq!(fact(&storage, change_set).0, None);
        assert!(
            ledger_change_sets(&storage, "opencode:ses-1:call_shell:shell").is_empty(),
            "an ambiguous window consumes no deduplication key"
        );
        let _ = temp;
    }

    /// Only unattributed revisions recorded inside the window qualify. A revision
    /// another delivery already attributed, and a revision recorded long after
    /// the window closed, must be left alone.
    #[test]
    fn only_unattributed_changes_inside_the_window_are_attributed() {
        let (temp, storage, project, descriptor) = project_fixture();
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");

        // Inside the window, still unattributed: the one real candidate.
        std::fs::write(project.root.join("src/a.rs"), b"fn a() {}\n").expect("writes");
        let inside = watcher_records(&storage, &project, "src/a.rs", at(3_000));
        // Inside the window, but already attributed by its own delivery.
        std::fs::write(project.root.join("src/c.rs"), b"fn c() {}\n").expect("writes");
        let attributed = match sink
            .submit(changes_event(
                project.id,
                "ses-1",
                "src/c.rs",
                Some("opencode:ses-1:call_edit"),
                Some("call_edit"),
                reported_model(),
                at(3_500),
            ))
            .expect("records")
        {
            IngestOutcome::Recorded { change_set } => change_set,
            other => panic!("a new revision must be recorded: {other:?}"),
        };
        // Well after the window (and its observation grace) closed.
        std::fs::write(project.root.join("src/b.rs"), b"fn b() {}\n").expect("writes");
        let outside = watcher_records(&storage, &project, "src/b.rs", at(60_000));

        let outcome = sink
            .submit(operation_event(
                project.id,
                "ses-1",
                Some(window(2_000, 4_000)),
                "opencode:ses-1:call_shell:shell",
                Some("call_shell"),
                reported_model(),
                at(4_000),
            ))
            .expect("submits");
        assert_eq!(outcome, IngestOutcome::Applied);

        assert_eq!(
            annotation_count(&storage, inside),
            1,
            "the candidate is attributed"
        );
        assert!(fact(&storage, inside).0.is_some());
        assert_eq!(
            annotation_count(&storage, attributed),
            0,
            "a change set with its own attribution is never stolen"
        );
        assert_eq!(
            annotation_count(&storage, outside),
            0,
            "a revision recorded after the window is not this command's work"
        );
        assert_eq!(fact(&storage, outside).0, None);
        let _ = temp;
    }

    /// A session that never reported an agent keeps the agent unknown. The window
    /// still proves the tool ran, so the tool is recorded, but no identity is
    /// invented.
    #[test]
    fn a_session_without_an_agent_keeps_the_agent_unknown() {
        let (temp, storage, project, descriptor) = project_fixture();
        std::fs::write(project.root.join("src/a.rs"), b"fn main() {}\n").expect("writes");
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: None,
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");
        let change_set = watcher_records(&storage, &project, "src/a.rs", at(3_000));

        let outcome = sink
            .submit(operation_event(
                project.id,
                "ses-1",
                Some(window(2_000, 4_000)),
                "opencode:ses-1:call_shell:shell",
                Some("call_shell"),
                ModelContext::unknown(),
                at(4_000),
            ))
            .expect("submits");
        assert_eq!(outcome, IngestOutcome::Applied);

        assert_eq!(
            fact(&storage, change_set),
            (None, None, None, None),
            "no identity and no model were ever reported"
        );
        assert_eq!(agent_rows(&storage), 0, "no agent is fabricated");
        assert_eq!(
            effective_tool(&storage, change_set).as_deref(),
            Some("opencode")
        );
        let _ = temp;
    }

    /// A repeated delivery of the same shell call reports `Duplicate` and leaves
    /// exactly one ledger row and one annotation behind.
    #[test]
    fn a_repeated_shell_delivery_is_recorded_once() {
        let (temp, storage, project, descriptor) = project_fixture();
        std::fs::write(project.root.join("src/a.rs"), b"fn main() {}\n").expect("writes");
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");
        let change_set = watcher_records(&storage, &project, "src/a.rs", at(3_000));

        let build = || {
            operation_event(
                project.id,
                "ses-1",
                Some(window(2_000, 4_000)),
                "opencode:ses-1:call_shell:shell",
                Some("call_shell"),
                reported_model(),
                at(4_000),
            )
        };
        assert_eq!(
            sink.submit(build()).expect("submits"),
            IngestOutcome::Applied
        );
        assert_eq!(
            sink.submit(build()).expect("submits"),
            IngestOutcome::Duplicate {
                change_set: Some(change_set)
            }
        );

        assert_eq!(annotation_count(&storage, change_set), 1);
        assert_eq!(
            ledger_change_sets(&storage, "opencode:ses-1:call_shell:shell"),
            vec![Some(change_set.get())],
            "the ledger still carries one row"
        );
        let _ = temp;
    }

    /// A window with nothing to attribute writes nothing at all, and in
    /// particular consumes no deduplication key, so a later delivery can still
    /// attribute a revision that the watcher had not recorded yet.
    #[test]
    fn a_shell_window_with_nothing_to_attribute_writes_nothing() {
        let (temp, storage, project, descriptor) = project_fixture();
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");

        let outcome = sink
            .submit(operation_event(
                project.id,
                "ses-1",
                Some(window(2_000, 4_000)),
                "opencode:ses-1:call_shell:shell",
                Some("call_shell"),
                reported_model(),
                at(4_000),
            ))
            .expect("submits");
        assert_eq!(outcome, IngestOutcome::Applied);
        assert!(
            ledger_change_sets(&storage, "opencode:ses-1:call_shell:shell").is_empty(),
            "nothing was attributed, so no key may be claimed"
        );
        assert_eq!(agent_rows(&storage), 1, "only the session agent exists");
        let _ = temp;
    }

    /// The legacy "an operation happened" event carries no window, so it has no
    /// correlation evidence. It must stay an exact no-op even when an
    /// unattributed revision is sitting inside a plausible time range.
    #[test]
    fn a_legacy_operation_without_a_window_is_ignored() {
        let (temp, storage, project, descriptor) = project_fixture();
        std::fs::write(project.root.join("src/a.rs"), b"fn main() {}\n").expect("writes");
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");
        let change_set = watcher_records(&storage, &project, "src/a.rs", at(3_000));

        let outcome = sink
            .submit(operation_event(
                project.id,
                "ses-1",
                None,
                "opencode:ses-1:legacy:shell",
                Some("legacy"),
                reported_model(),
                at(4_000),
            ))
            .expect("submits");
        assert_eq!(outcome, IngestOutcome::Applied);
        assert_eq!(annotation_count(&storage, change_set), 0);
        assert_eq!(fact(&storage, change_set).0, None);
        assert!(ledger_change_sets(&storage, "opencode:ses-1:legacy:shell").is_empty());
        let _ = temp;
    }

    /// Manual tracking (the CLI) records a change set with no tool and no
    /// identity. It is somebody's work, but it is not observation evidence, so a
    /// shell window must not claim it even when it lands inside the range.
    #[test]
    fn a_manual_change_set_inside_the_window_is_not_attributed() {
        let (temp, storage, project, descriptor) = project_fixture();
        let sink = StorageEventSink::new(storage.clone(), &project, descriptor);
        sink.submit(event(
            project.id,
            "ses-1",
            AdapterEventKind::SessionStarted {
                agent: Some(AgentIdentity::new("build", AgentKind::Main).expect("agent")),
                task_ref: None,
                parent: None,
            },
            at(1_000),
        ))
        .expect("session");

        let snapshot = storage
            .snapshots()
            .expect("snapshots")
            .store_bytes(b"fn manual() {}\n")
            .expect("stores");
        let change = FileChange::created(
            "src/manual.rs",
            FileState::new(snapshot.hash, snapshot.size, false),
        )
        .expect("change");
        let changes = storage.changes();
        let manual_session = changes
            .record_session_with_tracking(project.id, Some("manual"), None, None, None, at(3_000))
            .expect("session");
        let manual_operation = changes
            .record_operation_with_model(manual_session, "cli", "cli", None, None, None, at(3_000))
            .expect("operation");
        let manual_set = ChangeSet::new(
            project.id,
            manual_session,
            manual_operation,
            at(3_000),
            vec![change],
        )
        .expect("change set");
        let manual = changes.record_change_set(&manual_set).expect("records");

        let outcome = sink
            .submit(operation_event(
                project.id,
                "ses-1",
                Some(window(2_000, 4_000)),
                "opencode:ses-1:call_shell:shell",
                Some("call_shell"),
                reported_model(),
                at(4_000),
            ))
            .expect("submits");
        assert_eq!(outcome, IngestOutcome::Applied);
        assert_eq!(
            annotation_count(&storage, manual),
            0,
            "a manual record is not the shell's work"
        );
        assert_eq!(fact(&storage, manual).0, None);
        let _ = temp;
    }
}
