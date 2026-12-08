// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: integration_repository.rs
// Author: Ahmet Kiremitci
// Description: Identity resolution, execution segments and deduplicated ingest

//! Persistence for the tool-agnostic integration layer.
//!
//! This repository is the one shared record path for every integration. The
//! built-in filesystem watcher and any future adapter submit an
//! [`IngestRequest`]; the repository resolves the tool, instance, agent, session
//! and execution segment, records the operation with its full attribution, and
//! writes the change set. An adapter never touches SQL and cannot write history
//! around this path.
//!
//! ## Identity isolation
//!
//! Every lookup is scoped, never global:
//!
//! - a tool instance belongs to one project,
//! - an agent belongs to one project, tool and instance scope,
//! - an adapter session reference belongs to one tool and instance scope,
//! - a deduplication key belongs to one project, tool and instance scope.
//!
//! Two tools that both name an agent `main`, or two agents that both use one
//! model, therefore keep separate rows and separate segments.
//!
//! ## Segments and model changes
//!
//! [`SqliteIntegrationRepository::ensure_segment`] returns the open segment when
//! the agent and every reported model field still match, and closes it to open a
//! new one when they differ. A field the event does not report (`None`) never
//! forces a split, so a log reader that only knows the model does not create a
//! second segment just because it cannot see the router.
//!
//! ## Duplicate deliveries
//!
//! An event with a `dedup_key` is claimed before anything is written. A retry
//! finds the claim and returns [`IngestOutcome::Duplicate`] with the original
//! change set instead of recording the work twice. Claims are scoped to the
//! project, tool and instance, so two adapters may both use `"1"`.

use agentundo_core::integration::event::TimeWindow;
use agentundo_core::integration::{
    AdapterCapability, AgentIdentity, AgentKind, Attribution, AttributionConfidence,
    CapabilitySupport, IngestOutcome, IntegrationMechanism, ModelContext, OperationKind, RunState,
    SessionRef, ToolDescriptor, ToolInstanceKey, ToolKey, UsageReport, MAX_EVENT_FILES,
};
use agentundo_core::{
    AgentId, ChangeSet, ChangeSetId, ExecutionSegmentId, FileChange, ProjectId, SessionId,
    Timestamp, ToolId, ToolInstanceId,
};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use crate::change_repository::{insert_change_set_in_tx, insert_operation, OperationAttribution};
use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// A registered tool and its display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolRecord {
    /// Stored identifier.
    pub id: ToolId,
    /// Stable tool key.
    pub key: String,
    /// Current display name.
    pub display_name: String,
}

/// A tool instance inside one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceRecord {
    /// Stored identifier.
    pub id: ToolInstanceId,
    /// Project the instance belongs to.
    pub project: ProjectId,
    /// Tool the instance belongs to.
    pub tool: ToolId,
    /// Adapter-provided instance key.
    pub instance_key: String,
}

/// A stored agent identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRecord {
    /// Stored identifier.
    pub id: AgentId,
    /// Project the agent belongs to.
    pub project: ProjectId,
    /// Tool the agent belongs to.
    pub tool: ToolId,
    /// Instance key scope; empty when no instance was reported.
    pub instance_key: String,
    /// Agent name.
    pub name: String,
    /// Reported role.
    pub kind: AgentKind,
    /// Parent agent inside the same scope.
    pub parent: Option<AgentId>,
}

/// A stored execution segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentRecord {
    /// Stored identifier.
    pub id: ExecutionSegmentId,
    /// Session the segment belongs to.
    pub session: SessionId,
    /// Agent working in the segment.
    pub agent: AgentId,
    /// One-based order inside the session.
    pub ordinal: u32,
    /// Router in use, when reported.
    pub router: Option<String>,
    /// Provider in use, when reported.
    pub provider: Option<String>,
    /// Model in use, when reported.
    pub model: Option<String>,
    /// Last reported run state.
    pub run_state: Option<RunState>,
    /// Segment start time.
    pub started_at: Timestamp,
    /// Segment end time, when closed.
    pub ended_at: Option<Timestamp>,
}

/// Runtime status of one adapter inside one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterStatusRecord {
    /// Stable tool key.
    pub tool: String,
    /// Instance scope; empty when the adapter reports no instance.
    pub instance_scope: String,
    /// Whether the adapter last reported itself connected.
    pub connected: bool,
    /// Time of the last event the adapter submitted.
    pub last_event_at: Option<Timestamp>,
    /// Last adapter error, when one was reported.
    pub last_error: Option<String>,
    /// When the status was last updated.
    pub updated_at: Timestamp,
}

/// One identity-attributed change to ingest.
///
/// The caller has already read the working tree under its own safety rules and
/// stored the referenced snapshots; `files` therefore carries validated
/// [`FileChange`] values. Content is never supplied here, so an adapter cannot
/// inject bytes that were not read by a safety-checked observer.
#[derive(Clone, Debug)]
pub struct IngestRequest {
    /// Project the work happened in.
    pub project: ProjectId,
    /// Tool that produced the work.
    pub tool: ToolDescriptor,
    /// Tool instance, when the adapter reports one.
    pub instance: Option<ToolInstanceKey>,
    /// Where the attribution came from and how reliable it is.
    pub attribution: Attribution,
    /// Agent that performed the work, when known.
    pub agent: Option<AgentIdentity>,
    /// The adapter's session reference.
    pub session: SessionRef,
    /// Parent session reference for a sub-agent run.
    pub parent_session: Option<SessionRef>,
    /// Task or ticket the session works on.
    pub task_ref: Option<String>,
    /// When the tool observed the work.
    pub at: Timestamp,
    /// How the operation came to be.
    pub kind: OperationKind,
    /// User instruction that triggered it.
    pub instruction: Option<String>,
    /// The adapter's own operation identifier.
    pub external_ref: Option<String>,
    /// Idempotency key for this delivery.
    pub dedup_key: Option<String>,
    /// Router, provider and model in use.
    pub model: ModelContext,
    /// Validated file changes to record.
    pub files: Vec<FileChange>,
}

impl IngestRequest {
    /// Instance scope string used by every uniqueness rule.
    ///
    /// An unreported instance uses an empty string instead of `NULL`, so two
    /// events without an instance collide as intended while a database that
    /// treats `NULL` values as distinct cannot let them duplicate.
    fn instance_scope(&self) -> &str {
        self.instance.as_ref().map_or("", |key| key.as_str())
    }
}

/// One adapter operation offered for correlation with observed file changes.
///
/// A tool that reports *when* one of its operations ran, but not which files it
/// touched, can still be attributed: the changes the watcher recorded inside
/// that window are candidates. The repository applies the whole policy, so a
/// caller cannot skip a safety check; see
/// [`SqliteIntegrationRepository::attribute_operation_window`].
pub struct OperationAttributionRequest<'a> {
    /// Project the operation ran in.
    pub project: ProjectId,
    /// Local session the operation belongs to.
    pub session: SessionId,
    /// Time range the tool reported for the operation.
    pub window: TimeWindow,
    /// Tool that reported the operation.
    pub tool: ToolId,
    /// Instance scope string used by every uniqueness rule.
    pub scope: &'a str,
    /// Tool instance the adapter reported, when it reports one.
    pub instance: Option<&'a ToolInstanceKey>,
    /// Agent the session reported, when it reported one.
    ///
    /// `None` keeps the agent unknown: a window proves the work ran while the
    /// session was open, not who was driving it.
    pub agent: Option<&'a AgentIdentity>,
    /// Router, provider and model reported for the operation.
    pub model: &'a ModelContext,
    /// The adapter's own identifier for the operation.
    pub external_ref: Option<&'a str>,
    /// Idempotency key of the delivering event.
    pub dedup_key: Option<&'a str>,
    /// Where the correlation came from and how reliable it is.
    pub attribution: &'a Attribution,
    /// When the tool observed the operation.
    pub at: Timestamp,
}

/// Attribution read back from one recorded change set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSetAttribution {
    /// Tool key, when recorded.
    pub tool: Option<String>,
    /// Tool instance key, when recorded.
    pub instance: Option<String>,
    /// Agent name, when recorded.
    pub agent: Option<String>,
    /// Execution segment, when recorded.
    pub execution_segment: Option<ExecutionSegmentId>,
    /// API router, when recorded.
    pub router: Option<String>,
    /// Real provider, when recorded.
    pub provider: Option<String>,
    /// Model, when recorded.
    pub model: Option<String>,
    /// Reporting path identifier.
    pub attribution_source: Option<String>,
    /// Attribution reliability.
    pub attribution_confidence: Option<AttributionConfidence>,
}

/// Raw columns of the newest execution segment of a session.
type LatestSegmentRow = (
    i64,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
    Option<i64>,
);

/// SQLite-backed integration identity and ingest repository.
#[derive(Clone)]
pub struct SqliteIntegrationRepository {
    database: Database,
}

impl SqliteIntegrationRepository {
    /// Creates a repository over the given database.
    pub fn new(database: &Database) -> Self {
        Self {
            database: database.clone(),
        }
    }

    /// Registers a tool or refreshes its display name.
    pub fn ensure_tool(&self, descriptor: &ToolDescriptor, at: Timestamp) -> StorageResult<ToolId> {
        self.in_transaction(|transaction| ensure_tool_tx(transaction, descriptor, at))
    }

    /// Loads the capabilities a registered tool currently claims.
    ///
    /// The result follows [`AdapterCapability::ALL`], so two adapters that claim
    /// the same facts produce the same order. An unsupported fact is simply
    /// absent.
    pub fn capabilities(&self, tool: ToolId) -> StorageResult<Vec<CapabilitySupport>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT capability, mechanism FROM tool_capabilities WHERE tool_id = ?1",
            )?;
            let rows = statement
                .query_map([tool.get()], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let mut capabilities = rows
                .into_iter()
                .map(|(capability, mechanism)| {
                    Ok(CapabilitySupport::new(
                        AdapterCapability::parse(&capability)?,
                        IntegrationMechanism::parse(&mechanism)?,
                    ))
                })
                .collect::<Result<Vec<_>, agentundo_core::CoreError>>()?;
            capabilities.sort_by_key(|support| {
                AdapterCapability::ALL
                    .iter()
                    .position(|capability| *capability == support.capability)
                    .unwrap_or(usize::MAX)
            });
            Ok(capabilities)
        })
    }

    /// Loads a tool by its stable key.
    pub fn tool(&self, key: &ToolKey) -> StorageResult<Option<ToolRecord>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, key, display_name FROM tools WHERE key = ?1",
                    [key.as_str()],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
                .map(|(id, key, display_name)| {
                    Ok(ToolRecord {
                        id: ToolId::new(id)?,
                        key,
                        display_name,
                    })
                })
                .transpose()
        })
    }

    /// Resolves one tool instance, creating it on first sight.
    ///
    /// A missing instance key returns `None`: the adapter did not report an
    /// instance, and inventing one would merge processes that may be separate.
    pub fn ensure_instance(
        &self,
        project: ProjectId,
        tool: ToolId,
        instance: Option<&ToolInstanceKey>,
        at: Timestamp,
    ) -> StorageResult<Option<ToolInstanceId>> {
        self.in_transaction(|transaction| {
            ensure_instance_tx(transaction, project, tool, instance, at)
        })
    }

    /// Resolves an agent inside one project, tool and instance scope.
    ///
    /// A parent name must already resolve inside the same scope. The repository
    /// never creates a placeholder parent: its role would be unknown, and a
    /// guessed role would make the session tree lie about who spawned whom.
    pub fn ensure_agent(
        &self,
        project: ProjectId,
        tool: ToolId,
        instance: Option<ToolInstanceId>,
        scope: &str,
        identity: &AgentIdentity,
        at: Timestamp,
    ) -> StorageResult<AgentId> {
        self.in_transaction(|transaction| {
            ensure_agent_tx(transaction, project, tool, instance, scope, identity, at)
        })
    }

    /// Loads an agent by its stored identifier.
    pub fn agent_by_id(&self, id: AgentId) -> StorageResult<Option<AgentRecord>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, project_id, tool_id, instance_key, name, kind, parent_agent_id
                     FROM agents WHERE id = ?1",
                    [id.get()],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, Option<i64>>(6)?,
                        ))
                    },
                )
                .optional()?
                .map(
                    |(id, project_id, tool_id, instance_key, name, kind, parent)| {
                        Ok(AgentRecord {
                            id: AgentId::new(id)?,
                            project: ProjectId::new(project_id)?,
                            tool: ToolId::new(tool_id)?,
                            instance_key,
                            name,
                            kind: AgentKind::parse(&kind)?,
                            parent: parent.map(AgentId::new).transpose()?,
                        })
                    },
                )
                .transpose()
        })
    }

    /// Agent name recorded on a session when it was first seen.
    ///
    /// This is reported evidence from the adapter, not a guess: it is what the
    /// session itself carried. A later poll has no in-memory cache, so it is the
    /// only way to attribute a change that arrives after the session event.
    pub fn session_agent_name(&self, session: SessionId) -> StorageResult<Option<String>> {
        self.database.with_connection(|connection| {
            Ok(connection
                .query_row(
                    "SELECT agent_name FROM sessions WHERE id = ?1",
                    [session.get()],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten())
        })
    }

    /// Loads an agent by name inside a scope.
    pub fn agent(
        &self,
        project: ProjectId,
        tool: ToolId,
        scope: &str,
        name: &str,
    ) -> StorageResult<Option<AgentRecord>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, project_id, tool_id, instance_key, name, kind, parent_agent_id
                     FROM agents
                     WHERE project_id = ?1 AND tool_id = ?2 AND instance_key = ?3 AND name = ?4",
                    params![project.get(), tool.get(), scope, name],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, Option<i64>>(6)?,
                        ))
                    },
                )
                .optional()?
                .map(
                    |(id, project_id, tool_id, instance_key, name, kind, parent)| {
                        Ok(AgentRecord {
                            id: AgentId::new(id)?,
                            project: ProjectId::new(project_id)?,
                            tool: ToolId::new(tool_id)?,
                            instance_key,
                            name,
                            kind: AgentKind::parse(&kind)?,
                            parent: parent.map(AgentId::new).transpose()?,
                        })
                    },
                )
                .transpose()
        })
    }

    /// Resolves the local session for an adapter session reference.
    ///
    /// The first event for a reference creates the session together with its
    /// parent link and task reference; later events reuse the same row. A parent
    /// reference must already exist inside the same scope, because a missing one
    /// would otherwise be silently dropped.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_session(
        &self,
        project: ProjectId,
        tool: ToolId,
        scope: &str,
        session_ref: &SessionRef,
        agent: Option<&AgentIdentity>,
        parent_ref: Option<&SessionRef>,
        task_ref: Option<&str>,
        at: Timestamp,
    ) -> StorageResult<SessionId> {
        self.in_transaction(|transaction| {
            ensure_session_tx(
                transaction,
                project,
                tool,
                scope,
                session_ref,
                agent,
                parent_ref,
                task_ref,
                at,
            )
        })
    }

    /// Returns the open execution segment, or closes it and opens the next one.
    ///
    /// A new segment is created when the agent changed or when any field the
    /// event does report differs from the open segment. Unreported fields never
    /// force a split, and the new segment stores only what this event reported.
    pub fn ensure_segment(
        &self,
        project: ProjectId,
        session: SessionId,
        agent: AgentId,
        model: &ModelContext,
        at: Timestamp,
    ) -> StorageResult<ExecutionSegmentId> {
        self.in_transaction(|transaction| {
            ensure_segment_tx(transaction, project, session, agent, model, at)
        })
    }

    /// Loads one execution segment.
    pub fn segment(&self, id: ExecutionSegmentId) -> StorageResult<Option<SegmentRecord>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, session_id, agent_id, ordinal, router, provider, model,
                            run_state, started_at, ended_at
                     FROM execution_segments WHERE id = ?1",
                    [id.get()],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, Option<String>>(4)?,
                            row.get::<_, Option<String>>(5)?,
                            row.get::<_, Option<String>>(6)?,
                            row.get::<_, Option<String>>(7)?,
                            row.get::<_, i64>(8)?,
                            row.get::<_, Option<i64>>(9)?,
                        ))
                    },
                )
                .optional()?
                .map(|row| {
                    Ok(SegmentRecord {
                        id: ExecutionSegmentId::new(row.0)?,
                        session: SessionId::new(row.1)?,
                        agent: AgentId::new(row.2)?,
                        ordinal: u32::try_from(row.3).map_err(|_| StorageError::Corrupted {
                            message: format!("segment ordinal {} is out of range", row.3),
                        })?,
                        router: row.4,
                        provider: row.5,
                        model: row.6,
                        run_state: row.7.as_deref().map(RunState::parse).transpose()?,
                        started_at: Timestamp::from_millis(row.8)?,
                        ended_at: row.9.map(Timestamp::from_millis).transpose()?,
                    })
                })
                .transpose()
        })
    }

    /// Records the last reported run state of a segment.
    pub fn set_run_state(&self, id: ExecutionSegmentId, state: RunState) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            let updated = connection.execute(
                "UPDATE execution_segments SET run_state = ?1 WHERE id = ?2",
                params![state.as_str(), id.get()],
            )?;
            if updated == 0 {
                return Err(StorageError::NotFound {
                    entity: "execution segment",
                    id: id.to_string(),
                });
            }
            Ok(())
        })
    }

    /// Ends every open segment of a session and closes the session itself.
    ///
    /// This is called when an adapter reports that a session ended. It never
    /// rewrites history: only the open segments and an absent end time change.
    pub fn end_session(&self, id: SessionId, at: Timestamp) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            transaction.execute(
                "UPDATE execution_segments SET ended_at = ?1
                 WHERE session_id = ?2 AND ended_at IS NULL",
                params![at.as_millis(), id.get()],
            )?;
            transaction.execute(
                "UPDATE sessions SET ended_at = ?1 WHERE id = ?2 AND ended_at IS NULL",
                params![at.as_millis(), id.get()],
            )?;
            transaction.commit()?;
            Ok(())
        })
    }

    /// Looks up the local session recorded for an adapter reference.
    pub fn session_by_ref(
        &self,
        project: ProjectId,
        tool: ToolId,
        scope: &str,
        session_ref: &SessionRef,
    ) -> StorageResult<Option<SessionId>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT session_id FROM adapter_sessions
                     WHERE project_id = ?1 AND tool_id = ?2
                       AND instance_scope = ?3 AND session_ref = ?4",
                    params![project.get(), tool.get(), scope, session_ref.as_str()],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?
                .map(|id| SessionId::new(id).map_err(StorageError::from))
                .transpose()
        })
    }

    /// Loads the newest execution segment of a session, open or closed.
    pub fn latest_segment(&self, session: SessionId) -> StorageResult<Option<SegmentRecord>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, session_id, agent_id, ordinal, router, provider, model,
                            run_state, started_at, ended_at
                     FROM execution_segments WHERE session_id = ?1
                     ORDER BY ordinal DESC LIMIT 1",
                    [session.get()],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, Option<String>>(4)?,
                            row.get::<_, Option<String>>(5)?,
                            row.get::<_, Option<String>>(6)?,
                            row.get::<_, Option<String>>(7)?,
                            row.get::<_, i64>(8)?,
                            row.get::<_, Option<i64>>(9)?,
                        ))
                    },
                )
                .optional()?
                .map(|row| {
                    Ok(SegmentRecord {
                        id: ExecutionSegmentId::new(row.0)?,
                        session: SessionId::new(row.1)?,
                        agent: AgentId::new(row.2)?,
                        ordinal: u32::try_from(row.3).map_err(|_| StorageError::Corrupted {
                            message: format!("segment ordinal {} is out of range", row.3),
                        })?,
                        router: row.4,
                        provider: row.5,
                        model: row.6,
                        run_state: row.7.as_deref().map(RunState::parse).transpose()?,
                        started_at: Timestamp::from_millis(row.8)?,
                        ended_at: row.9.map(Timestamp::from_millis).transpose()?,
                    })
                })
                .transpose()
        })
    }

    /// Adds reported token usage to one execution segment.
    ///
    /// Usage is accumulated, never averaged or estimated. A tool that cannot
    /// report usage never calls this method.
    pub fn add_usage(&self, segment: ExecutionSegmentId, usage: UsageReport) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            let updated = connection.execute(
                "UPDATE execution_segments
                 SET tokens_input = tokens_input + ?1, tokens_output = tokens_output + ?2
                 WHERE id = ?3",
                params![
                    usage.input_tokens as i64,
                    usage.output_tokens as i64,
                    segment.get()
                ],
            )?;
            if updated == 0 {
                return Err(StorageError::NotFound {
                    entity: "execution segment",
                    id: segment.to_string(),
                });
            }
            Ok(())
        })
    }

    /// Opens a segment for a new model context using the newest agent.
    pub fn ensure_segment_for_session(
        &self,
        project: ProjectId,
        session: SessionId,
        model: &ModelContext,
        at: Timestamp,
    ) -> StorageResult<ExecutionSegmentId> {
        let latest = self.latest_segment(session)?;
        let agent = latest.ok_or_else(|| StorageError::Conflict {
            message: "a model change needs an execution segment to change from".to_string(),
        })?;
        self.ensure_segment(project, session, agent.agent, model, at)
    }

    /// Closes the open segment and opens one for a newly reported agent.
    pub fn switch_agent(
        &self,
        project: ProjectId,
        session: SessionId,
        agent: AgentId,
        model: &ModelContext,
        at: Timestamp,
    ) -> StorageResult<ExecutionSegmentId> {
        self.ensure_segment(project, session, agent, model, at)
    }

    /// Ends a session addressed by an adapter reference.
    pub fn end_session_by_ref(
        &self,
        project: ProjectId,
        tool: ToolId,
        scope: &str,
        session_ref: &SessionRef,
        at: Timestamp,
    ) -> StorageResult<()> {
        match self.session_by_ref(project, tool, scope, session_ref)? {
            Some(session) => self.end_session(session, at),
            None => Ok(()),
        }
    }

    /// Records the runtime state of one adapter inside one project.
    ///
    /// The row is presentation and diagnostics only; capabilities are never
    /// derived from it.
    #[allow(clippy::too_many_arguments)]
    pub fn record_adapter_status(
        &self,
        project: ProjectId,
        tool: ToolId,
        scope: &str,
        connected: bool,
        last_event_at: Option<Timestamp>,
        last_error: Option<&str>,
        at: Timestamp,
    ) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            connection.execute(
                "INSERT INTO adapter_status
                    (project_id, tool_id, instance_scope, connected, last_event_at,
                     last_error, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (project_id, tool_id, instance_scope) DO UPDATE SET
                    connected = excluded.connected,
                    last_event_at = COALESCE(excluded.last_event_at, adapter_status.last_event_at),
                    last_error = excluded.last_error,
                    updated_at = excluded.updated_at",
                params![
                    project.get(),
                    tool.get(),
                    scope,
                    i64::from(connected),
                    last_event_at.map(Timestamp::as_millis),
                    last_error,
                    at.as_millis()
                ],
            )?;
            Ok(())
        })
    }

    /// Loads the runtime state of every adapter known for one project.
    pub fn adapter_statuses(&self, project: ProjectId) -> StorageResult<Vec<AdapterStatusRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT t.key, s.instance_scope, s.connected, s.last_event_at, s.last_error,
                        s.updated_at
                 FROM adapter_status s
                 JOIN tools t ON t.id = s.tool_id
                 WHERE s.project_id = ?1
                 ORDER BY t.key, s.instance_scope",
            )?;
            let rows = statement
                .query_map([project.get()], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            rows.into_iter()
                .map(|row| {
                    Ok(AdapterStatusRecord {
                        tool: row.0,
                        instance_scope: row.1,
                        connected: row.2 != 0,
                        last_event_at: row.3.map(Timestamp::from_millis).transpose()?,
                        last_error: row.4,
                        updated_at: Timestamp::from_millis(row.5)?,
                    })
                })
                .collect()
        })
    }

    /// Records one attributed change through the shared ingest path.
    ///
    /// The claim, identity resolution, operation and change set are written in
    /// one immediate transaction. A crash therefore rolls the whole delivery
    /// back: no delivery can be left "in progress" forever, a retry records the
    /// work exactly once and a successful delivery is never applied twice.
    pub fn ingest_change_set(&self, request: IngestRequest) -> StorageResult<IngestOutcome> {
        if request.files.is_empty() {
            return Err(StorageError::InvalidInput {
                message: "an ingest request must contain at least one file change".to_string(),
            });
        }
        if request.files.len() > MAX_EVENT_FILES {
            return Err(StorageError::InvalidInput {
                message: format!(
                    "an ingest request may contain at most {MAX_EVENT_FILES} files, got {}",
                    request.files.len()
                ),
            });
        }
        validate_reference(request.dedup_key.as_deref(), "deduplication key")?;
        validate_reference(request.external_ref.as_deref(), "external reference")?;
        validate_reference(request.task_ref.as_deref(), "task reference")?;
        validate_bounded_text(request.instruction.as_deref(), "instruction", 4096)?;
        // The instance scope is read again after `files` is moved into the
        // change set, so keep an owned copy for the final claim completion.
        let scope = request.instance_scope().to_owned();

        self.in_transaction(|transaction| {
            let tool = ensure_tool_tx(transaction, &request.tool, request.at)?;
            // The claim is taken inside the same transaction as the record. A
            // duplicate delivery finds the completed claim and returns the
            // original change set; a legacy in-progress row is reclaimed only
            // after it is old enough to be provably abandoned.
            if let Some(key) = request.dedup_key.as_deref() {
                match claim_event_tx(
                    transaction,
                    request.project,
                    tool,
                    request.instance_scope(),
                    key,
                    request.at,
                )? {
                    ClaimOutcome::Claimed => {}
                    ClaimOutcome::Duplicate(change_set) => {
                        return Ok(IngestOutcome::Duplicate {
                            change_set: Some(change_set),
                        });
                    }
                }
            }

            let instance = ensure_instance_tx(
                transaction,
                request.project,
                tool,
                request.instance.as_ref(),
                request.at,
            )?;
            let agent = match request.agent.as_ref() {
                Some(identity) => Some(ensure_agent_tx(
                    transaction,
                    request.project,
                    tool,
                    instance,
                    request.instance_scope(),
                    identity,
                    request.at,
                )?),
                None => None,
            };
            let session = ensure_session_tx(
                transaction,
                request.project,
                tool,
                request.instance_scope(),
                &request.session,
                request.agent.as_ref(),
                request.parent_session.as_ref(),
                request.task_ref.as_deref(),
                request.at,
            )?;
            let segment = match agent {
                Some(agent) => Some(ensure_segment_tx(
                    transaction,
                    request.project,
                    session,
                    agent,
                    &request.model,
                    request.at,
                )?),
                None => None,
            };

            let operation = insert_operation(
                transaction,
                session,
                &OperationAttribution {
                    kind: request.kind.as_str(),
                    source: request.kind.as_str(),
                    instruction: request.instruction.as_deref(),
                    provider: request.model.provider(),
                    model: request.model.model(),
                    router: request.model.router(),
                    tool_id: Some(tool),
                    tool_instance_id: instance,
                    agent_id: agent,
                    execution_segment_id: segment,
                    external_ref: request.external_ref.as_deref(),
                    attribution_source: Some(request.attribution.source()),
                    attribution_confidence: Some(request.attribution.confidence().as_str()),
                },
                request.at,
            )?;
            let change_set = ChangeSet::new(
                request.project,
                session,
                operation,
                request.at,
                request.files,
            )?;
            let change_set = insert_change_set_in_tx(transaction, &change_set)?;
            if let Some(key) = request.dedup_key.as_deref() {
                complete_event_tx(transaction, request.project, tool, &scope, key, change_set)?;
            }
            Ok(IngestOutcome::Recorded { change_set })
        })
    }

    /// Reads the saved incremental cursor of one adapter in one project.
    ///
    /// The value is adapter-owned JSON; storage stores and returns it verbatim.
    /// A missing row simply means the adapter has not polled yet.
    pub fn adapter_cursor(
        &self,
        project: ProjectId,
        tool: ToolId,
    ) -> StorageResult<Option<String>> {
        self.database.with_connection(|connection| {
            Ok(connection
                .query_row(
                    "SELECT cursor FROM adapter_cursors WHERE project_id = ?1 AND tool_id = ?2",
                    params![project.get(), tool.get()],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }

    /// Saves the incremental cursor of one adapter in one project.
    ///
    /// The size is bounded so a broken adapter cannot grow the database without
    /// limit; a cursor beyond the bound is refused instead of truncated.
    pub fn save_adapter_cursor(
        &self,
        project: ProjectId,
        tool: ToolId,
        cursor: &str,
        at: Timestamp,
    ) -> StorageResult<()> {
        const MAX_CURSOR_LENGTH: usize = 1024 * 1024;
        if cursor.len() > MAX_CURSOR_LENGTH {
            return Err(StorageError::InvalidInput {
                message: format!("an adapter cursor is longer than {MAX_CURSOR_LENGTH} bytes"),
            });
        }
        self.database.with_connection(|connection| {
            connection.execute(
                "INSERT INTO adapter_cursors (project_id, tool_id, cursor, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (project_id, tool_id) DO UPDATE SET
                    cursor = excluded.cursor,
                    updated_at = excluded.updated_at",
                params![project.get(), tool.get(), cursor, at.as_millis()],
            )?;
            Ok(())
        })
    }

    /// Attaches trusted adapter metadata to an already recorded change set.
    ///
    /// This is the late-metadata case: the built-in watcher can record a file
    /// revision first, and an adapter learns the agent, model or external
    /// reference afterwards. The original change set is **not** rewritten; a
    /// single explicit annotation row is added, and readers can show the link.
    /// An annotation that already exists is left untouched, so re-delivery never
    /// changes recorded history.
    #[allow(clippy::too_many_arguments)]
    pub fn annotate_change_set(
        &self,
        project: ProjectId,
        change_set: ChangeSetId,
        tool: ToolId,
        instance: Option<ToolInstanceId>,
        agent: Option<AgentId>,
        segment: Option<ExecutionSegmentId>,
        model: &ModelContext,
        external_ref: Option<&str>,
        attribution: &Attribution,
        at: Timestamp,
    ) -> StorageResult<bool> {
        validate_reference(external_ref, "external reference")?;
        self.in_transaction(|transaction| {
            annotate_change_set_tx(
                transaction,
                project,
                change_set,
                tool,
                instance,
                agent,
                segment,
                model,
                external_ref,
                attribution,
                at,
            )
        })
    }

    /// Attaches late metadata and consumes the delivering event's claim.
    ///
    /// This is the delivery form of [`Self::annotate_change_set`]: the adapter
    /// has learned the agent, model or external reference of a revision the
    /// watcher already recorded. When the delivery carries a deduplication key,
    /// the key is claimed and completed in the *same* transaction as the
    /// annotation, so a retry finds a completed claim and changes nothing
    /// ([`IngestOutcome::Duplicate`]) and a failed annotation rolls the claim
    /// back instead of stranding it. A claim row is never committed without the
    /// change set it delivered, and this path never inserts a change set.
    #[allow(clippy::too_many_arguments)]
    pub fn annotate_change_set_with_claim(
        &self,
        project: ProjectId,
        change_set: ChangeSetId,
        tool: ToolId,
        scope: &str,
        instance: Option<ToolInstanceId>,
        agent: Option<AgentId>,
        segment: Option<ExecutionSegmentId>,
        model: &ModelContext,
        external_ref: Option<&str>,
        dedup_key: Option<&str>,
        attribution: &Attribution,
        at: Timestamp,
    ) -> StorageResult<IngestOutcome> {
        validate_reference(external_ref, "external reference")?;
        validate_reference(dedup_key, "deduplication key")?;
        self.in_transaction(|transaction| {
            if let Some(key) = dedup_key {
                match claim_event_tx(transaction, project, tool, scope, key, at)? {
                    ClaimOutcome::Claimed => {}
                    ClaimOutcome::Duplicate(change_set) => {
                        return Ok(IngestOutcome::Duplicate {
                            change_set: Some(change_set),
                        });
                    }
                }
            }
            annotate_change_set_tx(
                transaction,
                project,
                change_set,
                tool,
                instance,
                agent,
                segment,
                model,
                external_ref,
                attribution,
                at,
            )?;
            if let Some(key) = dedup_key {
                complete_event_tx(transaction, project, tool, scope, key, change_set)?;
            }
            Ok(IngestOutcome::Applied)
        })
    }

    /// Attributes the changes the watcher recorded inside one operation window.
    ///
    /// A tool such as a shell reports *when* one of its operations ran and *what
    /// command* it ran, but not which files the command wrote. The only honest
    /// use of such a window is correlation, and correlation is an inference, so
    /// it is recorded only when every competing explanation has been ruled out:
    ///
    /// 1. the emitting session is recorded and is the **only** adapter session
    ///    active in the project during the window (a second agent would make the
    ///    work ambiguous),
    /// 2. at least one change set was recorded inside the window and is still
    ///    unattributed, and
    /// 3. every such change set was recorded by the built-in watcher, never by
    ///    another adapter's change delivery.
    ///
    /// All of it happens in one immediate transaction, so a failure leaves no
    /// ledger row, no annotation, no agent and no segment behind. This path only
    /// annotates existing change sets; it never inserts one, which is what keeps
    /// double-recording the watcher's work impossible.
    ///
    /// The delivery's deduplication key is claimed only after a window turns out
    /// to have candidates: a window with nothing to attribute is `Applied`
    /// without consuming the key, so a retry can still attribute it.
    pub fn attribute_operation_window(
        &self,
        request: OperationAttributionRequest<'_>,
    ) -> StorageResult<IngestOutcome> {
        validate_reference(request.external_ref, "external reference")?;
        validate_reference(request.dedup_key, "deduplication key")?;
        let start = request.window.start().as_millis();
        // The watcher debounces a burst of filesystem events before it reads the
        // tree, so it records a revision shortly *after* the write. This grace
        // covers exactly that observation lag. It is small on purpose: it must
        // never turn into permission to capture work that happened later.
        let end = request
            .window
            .end()
            .as_millis()
            .saturating_add(OBSERVATION_GRACE_MILLIS);

        self.in_transaction(|transaction| {
            // A recorded delivery is a duplicate even though its annotations make
            // the candidate query below find nothing left to do.
            if let Some(key) = request.dedup_key {
                if let Some(change_set) = completed_claim_change_set_tx(
                    transaction,
                    request.project,
                    request.tool,
                    request.scope,
                    key,
                )? {
                    return Ok(IngestOutcome::Duplicate {
                        change_set: Some(change_set),
                    });
                }
            }

            let sessions =
                overlapping_adapter_sessions_tx(transaction, request.project, start, end)?;
            if sessions.len() != 1 || sessions[0] != request.session {
                return Ok(IngestOutcome::Applied);
            }

            let change_sets =
                unattributed_change_sets_tx(transaction, request.project, start, end)?;
            if change_sets.is_empty() {
                return Ok(IngestOutcome::Applied);
            }

            if let Some(key) = request.dedup_key {
                match claim_event_tx(
                    transaction,
                    request.project,
                    request.tool,
                    request.scope,
                    key,
                    request.at,
                )? {
                    ClaimOutcome::Claimed => {}
                    ClaimOutcome::Duplicate(change_set) => {
                        return Ok(IngestOutcome::Duplicate {
                            change_set: Some(change_set),
                        });
                    }
                }
            }

            let instance = ensure_instance_tx(
                transaction,
                request.project,
                request.tool,
                request.instance,
                request.at,
            )?;
            let (agent, segment) = match request.agent {
                Some(identity) => {
                    let agent = ensure_agent_tx(
                        transaction,
                        request.project,
                        request.tool,
                        instance,
                        request.scope,
                        identity,
                        request.at,
                    )?;
                    let segment = ensure_segment_tx(
                        transaction,
                        request.project,
                        request.session,
                        agent,
                        request.model,
                        request.at,
                    )?;
                    (Some(agent), Some(segment))
                }
                None => (None, None),
            };

            // One shell command may create, edit, delete and rename several
            // files, so every candidate of the window is annotated, still inside
            // this one transaction.
            for change_set in &change_sets {
                annotate_change_set_tx(
                    transaction,
                    request.project,
                    *change_set,
                    request.tool,
                    instance,
                    agent,
                    segment,
                    request.model,
                    request.external_ref,
                    request.attribution,
                    request.at,
                )?;
            }
            if let Some(key) = request.dedup_key {
                // The ledger points at the first candidate as the representative
                // change set of the delivery; all of them were annotated above.
                complete_event_tx(
                    transaction,
                    request.project,
                    request.tool,
                    request.scope,
                    key,
                    change_sets[0],
                )?;
            }
            Ok(IngestOutcome::Applied)
        })
    }

    /// Reads the attribution of one recorded change set.
    pub fn change_set_attribution(
        &self,
        change_set: ChangeSetId,
    ) -> StorageResult<Option<ChangeSetAttribution>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT t.key, ti.instance_key, a.name, o.execution_segment_id,
                            o.router, o.provider, o.model, o.attribution_source,
                            o.attribution_confidence
                     FROM change_sets cs
                     JOIN operations o ON o.id = cs.operation_id
                     LEFT JOIN tools t ON t.id = o.tool_id
                     LEFT JOIN tool_instances ti ON ti.id = o.tool_instance_id
                     LEFT JOIN agents a ON a.id = o.agent_id
                     WHERE cs.id = ?1",
                    [change_set.get()],
                    |row| {
                        Ok((
                            row.get::<_, Option<String>>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            row.get::<_, Option<i64>>(3)?,
                            row.get::<_, Option<String>>(4)?,
                            row.get::<_, Option<String>>(5)?,
                            row.get::<_, Option<String>>(6)?,
                            row.get::<_, Option<String>>(7)?,
                            row.get::<_, Option<String>>(8)?,
                        ))
                    },
                )
                .optional()?
                .map(|row| {
                    Ok::<_, StorageError>(ChangeSetAttribution {
                        tool: row.0,
                        instance: row.1,
                        agent: row.2,
                        execution_segment: row.3.map(ExecutionSegmentId::new).transpose()?,
                        router: row.4,
                        provider: row.5,
                        model: row.6,
                        attribution_source: row.7,
                        attribution_confidence: row
                            .8
                            .as_deref()
                            .map(AttributionConfidence::parse)
                            .transpose()?,
                    })
                })
                .transpose()
        })
    }

    /// Lists change set identifiers recorded for one tool inside a project.
    pub fn change_sets_for_tool(
        &self,
        project: ProjectId,
        tool: &ToolKey,
    ) -> StorageResult<Vec<ChangeSetId>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT cs.id FROM change_sets cs
                 JOIN operations o ON o.id = cs.operation_id
                 JOIN tools t ON t.id = o.tool_id
                 WHERE cs.project_id = ?1 AND t.key = ?2
                 ORDER BY cs.id",
            )?;
            let rows = statement
                .query_map(params![project.get(), tool.as_str()], |row| {
                    row.get::<_, i64>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows.into_iter()
                .map(|id| ChangeSetId::new(id).map_err(StorageError::from))
                .collect()
        })
    }

    /// Lists change set identifiers recorded for one agent inside a project.
    pub fn change_sets_for_agent(
        &self,
        project: ProjectId,
        agent: AgentId,
    ) -> StorageResult<Vec<ChangeSetId>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT cs.id FROM change_sets cs
                 JOIN operations o ON o.id = cs.operation_id
                 WHERE cs.project_id = ?1 AND o.agent_id = ?2
                 ORDER BY cs.id",
            )?;
            let rows = statement
                .query_map(params![project.get(), agent.get()], |row| {
                    row.get::<_, i64>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows.into_iter()
                .map(|id| ChangeSetId::new(id).map_err(StorageError::from))
                .collect()
        })
    }

    /// Lists change set identifiers recorded in one execution segment.
    pub fn change_sets_for_segment(
        &self,
        segment: ExecutionSegmentId,
    ) -> StorageResult<Vec<ChangeSetId>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT cs.id FROM change_sets cs
                 JOIN operations o ON o.id = cs.operation_id
                 WHERE o.execution_segment_id = ?1
                 ORDER BY cs.id",
            )?;
            let rows = statement
                .query_map([segment.get()], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            rows.into_iter()
                .map(|id| ChangeSetId::new(id).map_err(StorageError::from))
                .collect()
        })
    }

    /// Resolves an adapter session reference to its local session.
    pub fn session_for(
        &self,
        project: ProjectId,
        tool: ToolId,
        scope: &str,
        session_ref: &SessionRef,
    ) -> StorageResult<Option<SessionId>> {
        self.database.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT session_id FROM adapter_sessions
                     WHERE project_id = ?1 AND tool_id = ?2
                       AND instance_scope = ?3 AND session_ref = ?4",
                    params![project.get(), tool.get(), scope, session_ref.as_str()],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?
                .map(SessionId::new)
                .transpose()
                .map_err(StorageError::from)
        })
    }

    fn in_transaction<T>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> StorageResult<T>,
    ) -> StorageResult<T> {
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let value = work(&transaction)?;
            transaction.commit()?;
            Ok(value)
        })
    }
}

/// Inserts one annotation for a change set inside the caller's transaction.
///
/// The annotation is scoped to the change set's own project; a mismatched
/// project is refused instead of linking across projects. An annotation that
/// already exists is left untouched, so re-delivery never changes recorded
/// history. Returns whether a new row was inserted.
#[allow(clippy::too_many_arguments)]
fn annotate_change_set_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    change_set: ChangeSetId,
    tool: ToolId,
    instance: Option<ToolInstanceId>,
    agent: Option<AgentId>,
    segment: Option<ExecutionSegmentId>,
    model: &ModelContext,
    external_ref: Option<&str>,
    attribution: &Attribution,
    at: Timestamp,
) -> StorageResult<bool> {
    let owner: Option<i64> = transaction
        .query_row(
            "SELECT project_id FROM change_sets WHERE id = ?1",
            [change_set.get()],
            |row| row.get(0),
        )
        .optional()?;
    if owner != Some(project.get()) {
        return Err(StorageError::NotFound {
            entity: "change set",
            id: change_set.get().to_string(),
        });
    }
    let inserted = transaction.execute(
        "INSERT INTO change_set_annotations
            (change_set_id, tool_id, tool_instance_id, agent_id,
             execution_segment_id, router, provider, model, external_ref,
             attribution_source, attribution_confidence, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT (change_set_id) DO NOTHING",
        params![
            change_set.get(),
            tool.get(),
            instance.map(ToolInstanceId::get),
            agent.map(AgentId::get),
            segment.map(ExecutionSegmentId::get),
            model.router(),
            model.provider(),
            model.model(),
            external_ref,
            attribution.source(),
            attribution.confidence().as_str(),
            at.as_millis()
        ],
    )?;
    Ok(inserted > 0)
}

/// Duration after which a legacy in-progress claim is considered abandoned.
///
/// The current ingest path writes the claim and the record in one transaction,
/// so it can never leave an in-progress row behind. Only rows written by the
/// previous two-step implementation can be stale; reclaiming them after this
/// bound lets an upgraded installation recover instead of blocking the key
/// forever.
const STALE_CLAIM_MILLIS: i64 = 5 * 60 * 1000;

fn ensure_tool_tx(
    transaction: &Transaction<'_>,
    descriptor: &ToolDescriptor,
    at: Timestamp,
) -> StorageResult<ToolId> {
    transaction.execute(
        "INSERT INTO tools (key, display_name, created_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (key) DO UPDATE SET display_name = excluded.display_name",
        params![
            descriptor.key().as_str(),
            descriptor.display_name(),
            at.as_millis()
        ],
    )?;
    let id: i64 = transaction.query_row(
        "SELECT id FROM tools WHERE key = ?1",
        [descriptor.key().as_str()],
        |row| row.get(0),
    )?;

    // The descriptor is authoritative: replacing the rows means a capability
    // the adapter no longer claims stops being advertised.
    transaction.execute("DELETE FROM tool_capabilities WHERE tool_id = ?1", [id])?;
    for support in descriptor.capabilities().supports_list() {
        transaction.execute(
            "INSERT INTO tool_capabilities (tool_id, capability, mechanism)
             VALUES (?1, ?2, ?3)",
            params![id, support.capability.as_str(), support.mechanism.as_str()],
        )?;
    }

    ToolId::new(id).map_err(StorageError::from)
}

fn ensure_instance_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    tool: ToolId,
    instance: Option<&ToolInstanceKey>,
    at: Timestamp,
) -> StorageResult<Option<ToolInstanceId>> {
    let Some(instance) = instance else {
        return Ok(None);
    };

    if let Some(id) = transaction
        .query_row(
            "SELECT id FROM tool_instances
             WHERE project_id = ?1 AND tool_id = ?2 AND instance_key = ?3",
            params![project.get(), tool.get(), instance.as_str()],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    {
        return ToolInstanceId::new(id)
            .map(Some)
            .map_err(StorageError::from);
    }

    transaction.execute(
        "INSERT INTO tool_instances (project_id, tool_id, instance_key, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![project.get(), tool.get(), instance.as_str(), at.as_millis()],
    )?;
    ToolInstanceId::new(transaction.last_insert_rowid())
        .map(Some)
        .map_err(StorageError::from)
}

fn ensure_agent_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    tool: ToolId,
    instance: Option<ToolInstanceId>,
    scope: &str,
    identity: &AgentIdentity,
    at: Timestamp,
) -> StorageResult<AgentId> {
    let existing: Option<(i64, String)> = transaction
        .query_row(
            "SELECT id, kind FROM agents
             WHERE project_id = ?1 AND tool_id = ?2 AND instance_key = ?3 AND name = ?4",
            params![project.get(), tool.get(), scope, identity.name()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;

    let id = if let Some((id, stored_kind)) = existing {
        // An adapter may learn a role later. A known role is never replaced,
        // and an unknown one is only upgraded.
        if stored_kind == AgentKind::Unknown.as_str() && identity.kind() != AgentKind::Unknown {
            transaction.execute(
                "UPDATE agents SET kind = ?1 WHERE id = ?2",
                params![identity.kind().as_str(), id],
            )?;
        }
        id
    } else {
        let parent = match identity.parent() {
            Some(parent_name) => {
                let parent: Option<i64> = transaction
                    .query_row(
                        "SELECT id FROM agents
                         WHERE project_id = ?1 AND tool_id = ?2
                           AND instance_key = ?3 AND name = ?4",
                        params![project.get(), tool.get(), scope, parent_name],
                        |row| row.get(0),
                    )
                    .optional()?;
                Some(parent.ok_or_else(|| StorageError::Conflict {
                    message: format!(
                        "parent agent '{parent_name}' is not registered for this tool instance"
                    ),
                })?)
            }
            None => None,
        };

        transaction.execute(
            "INSERT INTO agents
                (project_id, tool_id, tool_instance_id, instance_key, name, kind,
                 parent_agent_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                project.get(),
                tool.get(),
                instance.map(ToolInstanceId::get),
                scope,
                identity.name(),
                identity.kind().as_str(),
                parent,
                at.as_millis()
            ],
        )?;
        transaction.last_insert_rowid()
    };

    AgentId::new(id).map_err(StorageError::from)
}

#[allow(clippy::too_many_arguments)]
fn ensure_session_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    tool: ToolId,
    scope: &str,
    session_ref: &SessionRef,
    agent: Option<&AgentIdentity>,
    parent_ref: Option<&SessionRef>,
    task_ref: Option<&str>,
    at: Timestamp,
) -> StorageResult<SessionId> {
    if let Some(id) = transaction
        .query_row(
            "SELECT session_id FROM adapter_sessions
             WHERE project_id = ?1 AND tool_id = ?2
               AND instance_scope = ?3 AND session_ref = ?4",
            params![project.get(), tool.get(), scope, session_ref.as_str()],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    {
        return SessionId::new(id).map_err(StorageError::from);
    }

    let parent = match parent_ref {
        Some(parent_ref) => {
            let parent: Option<i64> = transaction
                .query_row(
                    "SELECT session_id FROM adapter_sessions
                     WHERE project_id = ?1 AND tool_id = ?2
                       AND instance_scope = ?3 AND session_ref = ?4",
                    params![project.get(), tool.get(), scope, parent_ref.as_str()],
                    |row| row.get(0),
                )
                .optional()?;
            Some(parent.ok_or_else(|| StorageError::Conflict {
                message: format!(
                    "parent session '{}' is not registered for this tool instance",
                    parent_ref.as_str()
                ),
            })?)
        }
        None => None,
    };

    transaction.execute(
        "INSERT INTO sessions
            (project_id, started_at, agent_name, external_ref,
             parent_session_id, task_ref)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            project.get(),
            at.as_millis(),
            agent.map(AgentIdentity::name),
            session_ref.as_str(),
            parent,
            task_ref
        ],
    )?;
    let session = SessionId::new(transaction.last_insert_rowid())?;

    transaction.execute(
        "INSERT INTO adapter_sessions
            (project_id, tool_id, instance_scope, session_ref, session_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            project.get(),
            tool.get(),
            scope,
            session_ref.as_str(),
            session.get(),
            at.as_millis()
        ],
    )?;
    Ok(session)
}

fn ensure_segment_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    session: SessionId,
    agent: AgentId,
    model: &ModelContext,
    at: Timestamp,
) -> StorageResult<ExecutionSegmentId> {
    // The three identifiers come from one request, but this path is public: a
    // caller must not be able to attach a session and an agent from two
    // different projects to one segment.
    let owners: Option<(i64, i64)> = transaction
        .query_row(
            "SELECT s.project_id, a.project_id
             FROM sessions s, agents a
             WHERE s.id = ?1 AND a.id = ?2",
            params![session.get(), agent.get()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match owners {
        Some((session_project, agent_project))
            if session_project == project.get() && agent_project == project.get() => {}
        Some(_) => {
            return Err(StorageError::Conflict {
                message: "session and agent belong to a different project".to_string(),
            });
        }
        None => {
            return Err(StorageError::NotFound {
                entity: "session or agent",
                id: format!("{session}/{agent}"),
            });
        }
    }

    let latest: Option<LatestSegmentRow> = transaction
        .query_row(
            "SELECT id, agent_id, router, provider, model, ordinal, ended_at
                 FROM execution_segments WHERE session_id = ?1
                 ORDER BY ordinal DESC LIMIT 1",
            [session.get()],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .optional()?;

    if let Some((id, stored_agent, router, provider, model_name, _, ended_at)) = &latest {
        let same_agent = *stored_agent == agent.get();
        let differs = differs(model.router(), router.as_deref())
            || differs(model.provider(), provider.as_deref())
            || differs(model.model(), model_name.as_deref());
        if ended_at.is_none() && same_agent && !differs {
            return ExecutionSegmentId::new(*id).map_err(StorageError::from);
        }
    }

    let next_ordinal = latest
        .as_ref()
        .map_or(1, |(_, _, _, _, _, ordinal, _)| ordinal + 1);
    if let Some((id, _, _, _, _, _, None)) = &latest {
        transaction.execute(
            "UPDATE execution_segments SET ended_at = ?1 WHERE id = ?2",
            params![at.as_millis(), id],
        )?;
    }

    transaction.execute(
        "INSERT INTO execution_segments
            (project_id, session_id, agent_id, ordinal, router, provider, model,
             started_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            project.get(),
            session.get(),
            agent.get(),
            next_ordinal,
            model.router(),
            model.provider(),
            model.model(),
            at.as_millis()
        ],
    )?;
    ExecutionSegmentId::new(transaction.last_insert_rowid()).map_err(StorageError::from)
}

/// Duration added to the reported end of a window when it is correlated with
/// observed changes.
///
/// The watcher collects a burst of filesystem events for a short quiet period
/// and only then reads the working tree, so the change set it records carries a
/// timestamp slightly later than the write that caused it. The grace covers that
/// observation lag and nothing else.
const OBSERVATION_GRACE_MILLIS: i64 = 5_000;

/// Result of claiming a deduplication key inside the ingest transaction.
enum ClaimOutcome {
    /// The caller owns the key and must complete it.
    Claimed,
    /// The delivery was already recorded.
    Duplicate(ChangeSetId),
}

/// Claims a deduplication key, or reports the change set already recorded.
///
/// A legacy in-progress row is deleted and reclaimed only after
/// [`STALE_CLAIM_MILLIS`], so a concurrent delivery that is still inside its own
/// transaction is never stolen.
fn claim_event_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    tool: ToolId,
    scope: &str,
    key: &str,
    at: Timestamp,
) -> StorageResult<ClaimOutcome> {
    if let Some((_id, change_set, created_at)) = transaction
        .query_row(
            "SELECT id, change_set_id, created_at FROM integration_events
             WHERE project_id = ?1 AND tool_id = ?2
               AND instance_scope = ?3 AND dedup_key = ?4",
            params![project.get(), tool.get(), scope, key],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()?
    {
        if let Some(change_set) = change_set {
            return Ok(ClaimOutcome::Duplicate(ChangeSetId::new(change_set)?));
        }
        let age = at.as_millis().saturating_sub(created_at);
        if age < STALE_CLAIM_MILLIS {
            return Err(StorageError::Conflict {
                message: "a delivery with this deduplication key is still being recorded"
                    .to_string(),
            });
        }
        transaction.execute(
            "DELETE FROM integration_events
             WHERE project_id = ?1 AND tool_id = ?2
               AND instance_scope = ?3 AND dedup_key = ?4 AND change_set_id IS NULL",
            params![project.get(), tool.get(), scope, key],
        )?;
    }

    transaction.execute(
        "INSERT INTO integration_events
            (project_id, tool_id, instance_scope, dedup_key, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![project.get(), tool.get(), scope, key, at.as_millis()],
    )?;
    Ok(ClaimOutcome::Claimed)
}

fn complete_event_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    tool: ToolId,
    scope: &str,
    key: &str,
    change_set: ChangeSetId,
) -> StorageResult<()> {
    let updated = transaction.execute(
        "UPDATE integration_events SET change_set_id = ?1
         WHERE project_id = ?2 AND tool_id = ?3
           AND instance_scope = ?4 AND dedup_key = ?5 AND change_set_id IS NULL",
        params![change_set.get(), project.get(), tool.get(), scope, key],
    )?;
    if updated != 1 {
        return Err(StorageError::Conflict {
            message: "the deduplication claim disappeared while recording".to_string(),
        });
    }
    Ok(())
}

/// Returns the change set a completed claim points at.
///
/// A row whose `change_set_id` is still `NULL` is an in-progress legacy claim;
/// it is deliberately not reported here, because [`claim_event_tx`] owns the
/// staleness rules for those rows.
fn completed_claim_change_set_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    tool: ToolId,
    scope: &str,
    key: &str,
) -> StorageResult<Option<ChangeSetId>> {
    transaction
        .query_row(
            "SELECT change_set_id FROM integration_events
             WHERE project_id = ?1 AND tool_id = ?2
               AND instance_scope = ?3 AND dedup_key = ?4",
            params![project.get(), tool.get(), scope, key],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten()
        .map(ChangeSetId::new)
        .transpose()
        .map_err(StorageError::from)
}

/// Sessions of adapter tools that overlap one reported window.
///
/// A session is active during the window when it had started by the window's
/// end and had not ended before its start. The built-in filesystem watcher is
/// excluded: it opens one session row per observed batch and never ends it, so
/// it would otherwise overlap every window forever. The watcher is observation,
/// not an identity: it can never be the agent a change is attributed to.
fn overlapping_adapter_sessions_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    start: i64,
    end: i64,
) -> StorageResult<Vec<SessionId>> {
    let mut statement = transaction.prepare(
        "SELECT DISTINCT s.id
         FROM sessions s
         JOIN adapter_sessions a ON a.session_id = s.id
         JOIN tools t ON t.id = a.tool_id
         WHERE s.project_id = ?1
           AND t.key <> ?2
           AND s.started_at <= ?3
           AND (s.ended_at IS NULL OR s.ended_at >= ?4)
         ORDER BY s.id",
    )?;
    let rows = statement
        .query_map(
            params![project.get(), ToolKey::WATCHER, end, start],
            |row| row.get::<_, i64>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(SessionId::new)
        .collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

/// Change sets recorded inside one window that still carry no identity.
///
/// Only the records the built-in watcher wrote qualify. A change set an
/// adapter's own change delivery recorded is attributed already; one whose
/// effective provider or agent is set belongs to someone. Both are somebody's
/// work, and stealing either would overwrite a correct attribution with a timing
/// guess. A change set with no tool at all comes from manual tracking (the CLI)
/// and is not observation evidence, so timing alone must not claim it.
fn unattributed_change_sets_tx(
    transaction: &Transaction<'_>,
    project: ProjectId,
    start: i64,
    end: i64,
) -> StorageResult<Vec<ChangeSetId>> {
    let mut statement = transaction.prepare(
        "SELECT cs.id
         FROM change_sets cs
         JOIN operations o ON o.id = cs.operation_id
         LEFT JOIN change_set_annotations a ON a.change_set_id = cs.id
         JOIN tools t ON t.id = COALESCE(a.tool_id, o.tool_id)
         WHERE cs.project_id = ?1
           AND cs.created_at >= ?2 AND cs.created_at <= ?3
           AND COALESCE(a.agent_id, o.agent_id) IS NULL
           AND COALESCE(a.provider, o.provider) IS NULL
           AND t.key = ?4
         ORDER BY cs.id",
    )?;
    let rows = statement
        .query_map(
            params![project.get(), start, end, ToolKey::WATCHER],
            |row| row.get::<_, i64>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(ChangeSetId::new)
        .collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

/// Validates an optional reference supplied outside the typed event model.
fn validate_reference(value: Option<&str>, what: &str) -> StorageResult<()> {
    validate_bounded_text(value, what, 200)
}

/// Rejects an empty or over-long text value, and control characters.
fn validate_bounded_text(
    value: Option<&str>,
    what: &str,
    max_characters: usize,
) -> StorageResult<()> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.trim().is_empty() {
        return Err(StorageError::InvalidInput {
            message: format!("{what} must not be empty when provided"),
        });
    }
    if value.chars().count() > max_characters {
        return Err(StorageError::InvalidInput {
            message: format!("{what} must be at most {max_characters} characters"),
        });
    }
    if value.chars().any(char::is_control) {
        return Err(StorageError::InvalidInput {
            message: format!("{what} must not contain control characters"),
        });
    }
    Ok(())
}

/// Reports whether a reported model field differs from the stored one.
///
/// `None` means the event did not report the field, so it can never force a
/// segment split; only a value that is present and different does.
fn differs(reported: Option<&str>, stored: Option<&str>) -> bool {
    reported.is_some_and(|reported| Some(reported) != stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentundo_core::integration::{
        AdapterCapability, CapabilitySet, CapabilitySupport, IntegrationMechanism,
    };
    use agentundo_core::{FileChange, FileState, ProjectRepository, SnapshotStore};

    use crate::data_dir::DataPaths;

    fn fixture() -> (tempfile::TempDir, crate::Storage, ProjectId) {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
        let storage = crate::Storage::open(paths).expect("opens");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("registers")
            .id;
        (temp, storage, project)
    }

    fn descriptor(key: &str, display: &str) -> ToolDescriptor {
        let capabilities = CapabilitySet::new([
            CapabilitySupport::new(
                AdapterCapability::FileChanges,
                IntegrationMechanism::EventStream,
            ),
            CapabilitySupport::new(
                AdapterCapability::RealtimeEvents,
                IntegrationMechanism::EventStream,
            ),
        ])
        .expect("valid capabilities");
        ToolDescriptor::new(ToolKey::new(key).expect("key"), display, capabilities)
            .expect("descriptor")
    }

    fn agent(name: &str) -> AgentIdentity {
        AgentIdentity::new(name, AgentKind::Main).expect("agent")
    }

    fn attribution() -> Attribution {
        Attribution::new("test.adapter", AttributionConfidence::Reported).expect("attribution")
    }

    fn model(provider: &str, name: &str) -> ModelContext {
        ModelContext::unknown()
            .with_provider(provider)
            .expect("provider")
            .with_model(name)
            .expect("model")
    }

    fn changes(storage: &crate::Storage, path: &str, contents: &[u8]) -> Vec<FileChange> {
        let stored = storage
            .snapshots()
            .expect("snapshots")
            .store_bytes(contents)
            .expect("stores");
        let state = FileState::new(stored.hash, stored.size, false);
        vec![FileChange::created(path, state).expect("change")]
    }

    #[allow(clippy::too_many_arguments)]
    fn request(
        project: ProjectId,
        tool: ToolDescriptor,
        instance: Option<&str>,
        session: &str,
        agent_name: Option<&str>,
        model: ModelContext,
        files: Vec<FileChange>,
        at: i64,
    ) -> IngestRequest {
        IngestRequest {
            project,
            tool,
            instance: instance.map(|key| ToolInstanceKey::new(key).expect("instance")),
            attribution: attribution(),
            agent: agent_name.map(agent),
            session: SessionRef::new(session).expect("session"),
            parent_session: None,
            task_ref: None,
            at: Timestamp::from_millis(at).expect("timestamp"),
            kind: OperationKind::Agent,
            instruction: None,
            external_ref: None,
            dedup_key: None,
            model,
            files,
        }
    }

    #[test]
    fn an_adapter_cursor_round_trips_and_survives_a_reopen() {
        let (temp, storage, project) = fixture();
        let at = Timestamp::from_millis(1_000).expect("timestamp");
        let descriptor = descriptor("opencode", "OpenCode");
        let integrations = storage.integrations();
        let tool = integrations.ensure_tool(&descriptor, at).expect("tool");

        assert_eq!(
            integrations.adapter_cursor(project, tool).expect("reads"),
            None
        );
        integrations
            .save_adapter_cursor(project, tool, r#"{"counters":{"x":1}}"#, at)
            .expect("saves");
        assert_eq!(
            integrations.adapter_cursor(project, tool).expect("reads"),
            Some(r#"{"counters":{"x":1}}"#.to_string())
        );

        // Reopening the database keeps the position: a restart resumes instead
        // of replaying old records or counting tokens twice.
        drop(storage);
        let paths = DataPaths::from_root(temp.path().join("data")).expect("paths");
        let reopened = crate::Storage::open(paths).expect("reopens");
        assert_eq!(
            reopened
                .integrations()
                .adapter_cursor(project, tool)
                .expect("reads"),
            Some(r#"{"counters":{"x":1}}"#.to_string())
        );
    }

    #[test]
    fn an_oversized_adapter_cursor_is_refused_instead_of_truncated() {
        let (_temp, storage, project) = fixture();
        let at = Timestamp::from_millis(1_000).expect("timestamp");
        let descriptor = descriptor("opencode", "OpenCode");
        let integrations = storage.integrations();
        let tool = integrations.ensure_tool(&descriptor, at).expect("tool");
        let oversized = "x".repeat(1024 * 1024 + 1);
        assert!(integrations
            .save_adapter_cursor(project, tool, &oversized, at)
            .is_err());
        assert_eq!(
            integrations.adapter_cursor(project, tool).expect("reads"),
            None
        );
    }

    #[test]
    fn capability_claims_are_persisted_and_replaced_by_the_new_descriptor() {
        let (_temp, storage, _project) = fixture();
        let integrations = storage.integrations();
        let at = Timestamp::from_millis(1_000).expect("timestamp");

        let full = descriptor("opencode", "OpenCode");
        let tool = integrations.ensure_tool(&full, at).expect("tool");
        let claims = integrations.capabilities(tool).expect("capabilities");
        assert_eq!(
            claims,
            vec![
                CapabilitySupport::new(
                    AdapterCapability::FileChanges,
                    IntegrationMechanism::EventStream
                ),
                CapabilitySupport::new(
                    AdapterCapability::RealtimeEvents,
                    IntegrationMechanism::EventStream
                ),
            ]
        );

        // A later descriptor that no longer provides real-time events must not
        // leave the old claim advertised.
        let reduced_capabilities = CapabilitySet::new([CapabilitySupport::new(
            AdapterCapability::FileChanges,
            IntegrationMechanism::LogFile,
        )])
        .expect("capabilities");
        let reduced = ToolDescriptor::new(
            ToolKey::new("opencode").expect("key"),
            "OpenCode",
            reduced_capabilities,
        )
        .expect("descriptor");
        let same_tool = integrations.ensure_tool(&reduced, at).expect("tool");
        assert_eq!(same_tool, tool);
        assert_eq!(
            integrations.capabilities(tool).expect("capabilities"),
            vec![CapabilitySupport::new(
                AdapterCapability::FileChanges,
                IntegrationMechanism::LogFile
            )]
        );
    }

    #[test]
    fn the_same_agent_name_in_two_tools_stays_two_identities() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();

        let first = integrations
            .ingest_change_set(request(
                project,
                descriptor("opencode", "OpenCode"),
                Some("workspace"),
                "session-1",
                Some("main"),
                model("deepseek", "deepseek-v4.1"),
                changes(&storage, "src/a.rs", b"a"),
                1_000,
            ))
            .expect("records");
        let IngestOutcome::Recorded {
            change_set: first_set,
        } = first
        else {
            panic!("expected a recording");
        };

        let second = integrations
            .ingest_change_set(request(
                project,
                descriptor("claude-code", "Claude Code"),
                Some("workspace"),
                "session-1",
                Some("main"),
                model("deepseek", "deepseek-v4.1"),
                changes(&storage, "src/b.rs", b"b"),
                2_000,
            ))
            .expect("records");
        let IngestOutcome::Recorded {
            change_set: second_set,
        } = second
        else {
            panic!("expected a recording");
        };

        let first_agent = integrations
            .agent(
                project,
                integrations
                    .tool(&ToolKey::new("opencode").expect("key"))
                    .expect("reads")
                    .expect("tool")
                    .id,
                "workspace",
                "main",
            )
            .expect("reads")
            .expect("agent");
        let second_agent = integrations
            .agent(
                project,
                integrations
                    .tool(&ToolKey::new("claude-code").expect("key"))
                    .expect("reads")
                    .expect("tool")
                    .id,
                "workspace",
                "main",
            )
            .expect("reads")
            .expect("agent");
        assert_ne!(first_agent.id, second_agent.id);

        let first_attribution = integrations
            .change_set_attribution(first_set)
            .expect("reads")
            .expect("attribution");
        assert_eq!(first_attribution.tool.as_deref(), Some("opencode"));
        assert_eq!(first_attribution.agent.as_deref(), Some("main"));
        assert_eq!(first_attribution.model.as_deref(), Some("deepseek-v4.1"));

        assert_eq!(
            integrations
                .change_sets_for_tool(project, &ToolKey::new("opencode").expect("key"))
                .expect("lists"),
            vec![first_set]
        );
        assert_eq!(
            integrations
                .change_sets_for_tool(project, &ToolKey::new("claude-code").expect("key"))
                .expect("lists"),
            vec![second_set]
        );
        assert_ne!(
            integrations
                .change_sets_for_agent(project, first_agent.id)
                .expect("lists"),
            integrations
                .change_sets_for_agent(project, second_agent.id)
                .expect("lists")
        );
    }

    #[test]
    fn returning_to_a_model_opens_a_new_segment_and_keeps_old_models() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();
        let tool = descriptor("opencode", "OpenCode");

        let record = |name: &str, at: i64, model: ModelContext| {
            integrations
                .ingest_change_set(request(
                    project,
                    tool.clone(),
                    Some("workspace"),
                    "session-1",
                    Some("rust-engineer"),
                    model,
                    changes(&storage, name, name.as_bytes()),
                    at,
                ))
                .expect("records")
        };

        let IngestOutcome::Recorded { change_set: first } =
            record("src/one.rs", 1_000, model("deepseek", "deepseek-v4.1"))
        else {
            panic!("expected a recording");
        };
        let IngestOutcome::Recorded { change_set: second } =
            record("src/two.rs", 2_000, model("google", "gemini-pro"))
        else {
            panic!("expected a recording");
        };
        let IngestOutcome::Recorded { change_set: third } =
            record("src/three.rs", 3_000, model("deepseek", "deepseek-v4.1"))
        else {
            panic!("expected a recording");
        };

        let first_attribution = integrations
            .change_set_attribution(first)
            .expect("reads")
            .expect("attribution");
        let second_attribution = integrations
            .change_set_attribution(second)
            .expect("reads")
            .expect("attribution");
        let third_attribution = integrations
            .change_set_attribution(third)
            .expect("reads")
            .expect("attribution");

        assert_eq!(first_attribution.model.as_deref(), Some("deepseek-v4.1"));
        assert_eq!(second_attribution.model.as_deref(), Some("gemini-pro"));
        assert_eq!(third_attribution.model.as_deref(), Some("deepseek-v4.1"));

        let first_segment = first_attribution.execution_segment.expect("segment");
        let second_segment = second_attribution.execution_segment.expect("segment");
        let third_segment = third_attribution.execution_segment.expect("segment");
        assert_ne!(first_segment, second_segment);
        assert_ne!(second_segment, third_segment);
        assert_ne!(first_segment, third_segment);

        let first_record = integrations
            .segment(first_segment)
            .expect("reads")
            .expect("segment");
        let second_record = integrations
            .segment(second_segment)
            .expect("reads")
            .expect("segment");
        assert_eq!(first_record.ordinal, 1);
        assert_eq!(second_record.ordinal, 2);
        assert!(first_record.ended_at.is_some());
        assert_eq!(first_record.model.as_deref(), Some("deepseek-v4.1"));
        assert_eq!(second_record.model.as_deref(), Some("gemini-pro"));

        assert_eq!(
            integrations
                .change_sets_for_segment(first_segment)
                .expect("lists"),
            vec![first]
        );
        assert_eq!(
            integrations
                .change_sets_for_segment(second_segment)
                .expect("lists"),
            vec![second]
        );
        assert_eq!(
            integrations
                .change_sets_for_segment(third_segment)
                .expect("lists"),
            vec![third]
        );
    }

    #[test]
    fn the_same_model_for_two_agents_opens_two_segments() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();
        let tool = descriptor("opencode", "OpenCode");

        let record = |agent_name: &str, file: &str, at: i64| {
            integrations
                .ingest_change_set(request(
                    project,
                    tool.clone(),
                    Some("workspace"),
                    "session-1",
                    Some(agent_name),
                    model("deepseek", "deepseek-v4.1"),
                    changes(&storage, file, file.as_bytes()),
                    at,
                ))
                .expect("records")
        };

        let IngestOutcome::Recorded {
            change_set: first_agent_set,
        } = record("rust-engineer", "src/a.rs", 1_000)
        else {
            panic!("expected a recording");
        };
        let IngestOutcome::Recorded {
            change_set: second_agent_set,
        } = record("reviewer", "src/b.rs", 2_000)
        else {
            panic!("expected a recording");
        };

        let first = integrations
            .change_set_attribution(first_agent_set)
            .expect("reads")
            .expect("attribution");
        let second = integrations
            .change_set_attribution(second_agent_set)
            .expect("reads")
            .expect("attribution");
        assert_ne!(first.execution_segment, second.execution_segment);
        assert_eq!(first.model, second.model);
        assert_ne!(first.agent, second.agent);
    }

    #[test]
    fn a_router_is_stored_separately_from_the_provider_and_model() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();
        let context = ModelContext::unknown()
            .with_router("jackal")
            .expect("router")
            .with_provider("deepseek")
            .expect("provider")
            .with_model("deepseek-v4.1")
            .expect("model");

        let outcome = integrations
            .ingest_change_set(request(
                project,
                descriptor("opencode", "OpenCode"),
                Some("workspace"),
                "session-1",
                Some("rust-engineer"),
                context,
                changes(&storage, "src/lib.rs", b"content"),
                1_000,
            ))
            .expect("records");
        let IngestOutcome::Recorded { change_set } = outcome else {
            panic!("expected a recording");
        };

        let attribution = integrations
            .change_set_attribution(change_set)
            .expect("reads")
            .expect("attribution");
        assert_eq!(attribution.router.as_deref(), Some("jackal"));
        assert_eq!(attribution.provider.as_deref(), Some("deepseek"));
        assert_eq!(attribution.model.as_deref(), Some("deepseek-v4.1"));
    }

    #[test]
    fn a_duplicate_delivery_is_recorded_once() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();
        let tool = descriptor("opencode", "OpenCode");

        let mut first_request = request(
            project,
            tool.clone(),
            Some("workspace"),
            "session-1",
            Some("rust-engineer"),
            model("deepseek", "deepseek-v4.1"),
            changes(&storage, "src/lib.rs", b"content"),
            1_000,
        );
        first_request.dedup_key = Some("event-1".to_string());

        let IngestOutcome::Recorded { change_set } = integrations
            .ingest_change_set(first_request.clone())
            .expect("records")
        else {
            panic!("expected a recording");
        };

        let original_segment = integrations
            .change_set_attribution(change_set)
            .expect("reads")
            .expect("attribution")
            .execution_segment
            .expect("segment");

        // A retried delivery may arrive after the agent already switched model.
        // It must be rejected before any identity or segment is touched.
        let mut duplicate_request = first_request;
        duplicate_request.model = model("google", "gemini-pro");
        let duplicate = integrations
            .ingest_change_set(duplicate_request)
            .expect("retry is accepted");
        assert_eq!(
            duplicate,
            IngestOutcome::Duplicate {
                change_set: Some(change_set)
            }
        );
        assert_eq!(
            integrations
                .change_sets_for_tool(project, tool.key())
                .expect("lists"),
            vec![change_set]
        );
        assert!(
            integrations
                .segment(original_segment)
                .expect("reads")
                .expect("segment")
                .ended_at
                .is_none(),
            "a duplicate delivery must not close the open segment"
        );

        // The same key in another tool is a different delivery, not a duplicate.
        let mut other_tool = request(
            project,
            descriptor("cursor", "Cursor"),
            Some("workspace"),
            "session-1",
            Some("rust-engineer"),
            model("deepseek", "deepseek-v4.1"),
            changes(&storage, "src/lib.rs", b"content"),
            2_000,
        );
        other_tool.dedup_key = Some("event-1".to_string());
        assert!(matches!(
            integrations.ingest_change_set(other_tool).expect("records"),
            IngestOutcome::Recorded { .. }
        ));
    }

    #[test]
    fn session_references_and_parent_links_are_scoped_by_tool() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();

        let opencode = integrations
            .ensure_tool(
                &descriptor("opencode", "OpenCode"),
                Timestamp::from_millis(1).expect("t"),
            )
            .expect("tool");
        let cursor = integrations
            .ensure_tool(
                &descriptor("cursor", "Cursor"),
                Timestamp::from_millis(1).expect("t"),
            )
            .expect("tool");
        let session_ref = SessionRef::new("1").expect("ref");
        let at = Timestamp::from_millis(1_000).expect("t");

        let first = integrations
            .ensure_session(
                project,
                opencode,
                "workspace",
                &session_ref,
                None,
                None,
                None,
                at,
            )
            .expect("session");
        let second = integrations
            .ensure_session(
                project,
                cursor,
                "workspace",
                &session_ref,
                None,
                None,
                None,
                at,
            )
            .expect("session");
        assert_ne!(first, second);

        let reuse = integrations
            .ensure_session(
                project,
                opencode,
                "workspace",
                &session_ref,
                None,
                None,
                None,
                at,
            )
            .expect("session");
        assert_eq!(first, reuse);

        // A parent reference that was never registered cannot be dropped
        // silently; the caller must deliver the parent session first.
        let missing_parent = SessionRef::new("missing").expect("ref");
        let error = integrations
            .ensure_session(
                project,
                opencode,
                "workspace",
                &SessionRef::new("child").expect("ref"),
                None,
                Some(&missing_parent),
                None,
                at,
            )
            .expect_err("missing parent must be rejected");
        assert!(error.to_string().contains("parent session"));
    }

    #[test]
    fn segments_reject_identities_from_another_project() {
        let (temp, storage, first_project) = fixture();
        let second_root = temp.path().join("project-two");
        std::fs::create_dir(&second_root).expect("project dir");
        let second_project = storage
            .projects()
            .register(&second_root, None)
            .expect("registers")
            .id;
        let integrations = storage.integrations();
        let tool = integrations
            .ensure_tool(
                &descriptor("opencode", "OpenCode"),
                Timestamp::from_millis(1).expect("t"),
            )
            .expect("tool");
        let identity = agent("main");
        let at = Timestamp::from_millis(1_000).expect("t");

        let first_agent = integrations
            .ensure_agent(first_project, tool, None, "", &identity, at)
            .expect("agent");
        let second_agent = integrations
            .ensure_agent(second_project, tool, None, "", &identity, at)
            .expect("agent");
        assert_ne!(first_agent, second_agent);

        let first_session = integrations
            .ensure_session(
                first_project,
                tool,
                "",
                &SessionRef::new("session").expect("ref"),
                None,
                None,
                None,
                at,
            )
            .expect("session");

        let error = integrations
            .ensure_segment(
                first_project,
                first_session,
                second_agent,
                &ModelContext::unknown(),
                at,
            )
            .expect_err("cross-project segment must be rejected");
        assert!(error.to_string().contains("different project"));
    }

    #[test]
    fn ingest_rejects_blank_or_unbounded_metadata() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();

        let mut blank_key = request(
            project,
            descriptor("opencode", "OpenCode"),
            Some("workspace"),
            "session-1",
            Some("rust-engineer"),
            model("deepseek", "deepseek-v4.1"),
            changes(&storage, "src/lib.rs", b"content"),
            1_000,
        );
        blank_key.dedup_key = Some("   ".to_string());
        let error = integrations
            .ingest_change_set(blank_key)
            .expect_err("blank dedup key must be rejected");
        assert!(error.to_string().contains("deduplication key"));

        let mut control_task = request(
            project,
            descriptor("opencode", "OpenCode"),
            Some("workspace"),
            "session-2",
            Some("rust-engineer"),
            model("deepseek", "deepseek-v4.1"),
            changes(&storage, "src/lib.rs", b"content"),
            2_000,
        );
        control_task.task_ref = Some("bad\nkey".to_string());
        let error = integrations
            .ingest_change_set(control_task)
            .expect_err("control character in task must be rejected");
        assert!(error.to_string().contains("task reference"));
    }

    #[test]
    fn a_watcher_record_has_no_agent_and_no_segment() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();

        let mut watcher = request(
            project,
            descriptor("watcher", "Filesystem watcher"),
            Some("project"),
            "watch-1",
            None,
            ModelContext::unknown(),
            changes(&storage, "src/lib.rs", b"content"),
            1_000,
        );
        watcher.kind = OperationKind::Watcher;
        watcher.attribution =
            Attribution::new("watcher.observation", AttributionConfidence::Observed)
                .expect("attribution");

        let IngestOutcome::Recorded { change_set } =
            integrations.ingest_change_set(watcher).expect("records")
        else {
            panic!("expected a recording");
        };

        let attribution = integrations
            .change_set_attribution(change_set)
            .expect("reads")
            .expect("attribution");
        assert_eq!(attribution.tool.as_deref(), Some("watcher"));
        assert_eq!(attribution.agent, None);
        assert_eq!(attribution.execution_segment, None);
        assert_eq!(
            attribution.attribution_confidence,
            Some(AttributionConfidence::Observed)
        );
    }

    #[test]
    fn an_empty_change_set_is_rejected_before_anything_is_written() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();

        let error = integrations
            .ingest_change_set(request(
                project,
                descriptor("opencode", "OpenCode"),
                Some("workspace"),
                "session-1",
                Some("rust-engineer"),
                model("deepseek", "deepseek-v4.1"),
                Vec::new(),
                1_000,
            ))
            .expect_err("empty change set must be rejected");
        assert!(error.to_string().contains("at least one file change"));

        assert!(integrations
            .tool(&ToolKey::new("opencode").expect("key"))
            .expect("reads")
            .is_none());
    }

    fn count_uncompleted_claims(storage: &crate::Storage) -> i64 {
        storage
            .database()
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT COUNT(*) FROM integration_events WHERE change_set_id IS NULL",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(StorageError::from)
            })
            .expect("counts")
    }

    #[test]
    fn a_successful_ingest_leaves_no_open_claim() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();
        let mut request = request(
            project,
            descriptor("opencode", "OpenCode"),
            Some("workspace"),
            "session-1",
            Some("main"),
            model("deepseek", "deepseek-v4.1"),
            changes(&storage, "src/lib.rs", b"content"),
            1_000,
        );
        request.dedup_key = Some("event-1".to_string());

        assert!(matches!(
            integrations.ingest_change_set(request).expect("records"),
            IngestOutcome::Recorded { .. }
        ));
        assert_eq!(count_uncompleted_claims(&storage), 0);
    }

    /// The annotate delivery is a delivery like any other: its deduplication
    /// key is claimed and completed with the change set it annotated, and a
    /// duplicate finds the completed claim instead of annotating again.
    #[test]
    fn an_annotation_delivery_claims_its_key_and_a_duplicate_is_reported() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();
        let tool = integrations
            .ensure_tool(
                &descriptor("opencode", "OpenCode"),
                Timestamp::from_millis(1_000).expect("timestamp"),
            )
            .expect("tool");
        let change_set = match integrations
            .ingest_change_set(request(
                project,
                descriptor("opencode", "OpenCode"),
                Some("workspace"),
                "session-1",
                Some("main"),
                model("deepseek", "deepseek-v4.1"),
                changes(&storage, "src/lib.rs", b"content"),
                1_000,
            ))
            .expect("records")
        {
            IngestOutcome::Recorded { change_set } => change_set,
            other => panic!("expected a recording, got {other:?}"),
        };

        let annotate = |dedup_key: &str, at: i64| {
            integrations.annotate_change_set_with_claim(
                project,
                change_set,
                tool,
                "workspace",
                None,
                None,
                None,
                &model("deepseek", "deepseek-v4.1"),
                Some("part-1"),
                Some(dedup_key),
                &attribution(),
                Timestamp::from_millis(at).expect("timestamp"),
            )
        };

        assert_eq!(
            annotate("annotation-1", 2_000).expect("annotates"),
            IngestOutcome::Applied
        );
        assert_eq!(
            annotate("annotation-1", 2_100).expect("duplicate"),
            IngestOutcome::Duplicate {
                change_set: Some(change_set)
            }
        );

        let ledger: Vec<(String, Option<i64>)> = storage
            .database()
            .with_connection(|connection| {
                let mut statement = connection.prepare(
                    "SELECT dedup_key, change_set_id FROM integration_events
                     ORDER BY dedup_key",
                )?;
                let rows = statement
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .expect("reads the ledger");
        assert_eq!(
            ledger,
            vec![("annotation-1".to_string(), Some(change_set.get()))],
            "one delivered annotation leaves one completed claim"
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
            .expect("counts annotations");
        assert_eq!(annotations, 1, "a duplicate never annotates twice");
    }

    /// A failure after the claim must roll the claim back with the annotation:
    /// no delivery may be left "in progress" outside a transaction.
    #[test]
    fn a_failed_annotation_does_not_strand_its_claim() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();
        let tool = integrations
            .ensure_tool(
                &descriptor("opencode", "OpenCode"),
                Timestamp::from_millis(1_000).expect("timestamp"),
            )
            .expect("tool");
        let IngestOutcome::Recorded { change_set } = integrations
            .ingest_change_set(request(
                project,
                descriptor("opencode", "OpenCode"),
                Some("workspace"),
                "session-1",
                Some("main"),
                model("deepseek", "deepseek-v4.1"),
                changes(&storage, "src/lib.rs", b"content"),
                1_000,
            ))
            .expect("records")
        else {
            panic!("expected a recording");
        };

        // An agent identifier that does not exist violates the annotation's
        // foreign key after the claim was taken.
        let error = integrations
            .annotate_change_set_with_claim(
                project,
                change_set,
                tool,
                "workspace",
                None,
                Some(AgentId::new(999_999).expect("id")),
                None,
                &model("deepseek", "deepseek-v4.1"),
                None,
                Some("annotation-broken"),
                &attribution(),
                Timestamp::from_millis(2_000).expect("timestamp"),
            )
            .expect_err("an unknown agent must fail the annotation");
        assert!(matches!(error, StorageError::Database { .. }), "{error}");
        assert_eq!(count_uncompleted_claims(&storage), 0);
        let rows: i64 = storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT COUNT(*) FROM integration_events WHERE dedup_key = 'annotation-broken'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .expect("counts");
        assert_eq!(rows, 0, "the rolled-back claim is not left behind");
    }

    #[test]
    fn a_fresh_legacy_claim_blocks_and_a_stale_one_is_reclaimed() {
        let (_temp, storage, project) = fixture();
        let integrations = storage.integrations();
        let tool = integrations
            .ensure_tool(
                &descriptor("opencode", "OpenCode"),
                Timestamp::from_millis(1_000).expect("timestamp"),
            )
            .expect("tool");

        // Simulate the previous two-step implementation dying between claiming
        // and recording.
        let insert_claim = |created_at: i64| {
            storage
                .database()
                .with_connection(|connection| {
                    connection.execute(
                        "INSERT INTO integration_events
                            (project_id, tool_id, instance_scope, dedup_key, created_at)
                         VALUES (?1, ?2, 'workspace', 'event-1', ?3)",
                        rusqlite::params![project.get(), tool.get(), created_at],
                    )?;
                    Ok(())
                })
                .expect("inserts");
        };

        insert_claim(999_000);
        let mut fresh = request(
            project,
            descriptor("opencode", "OpenCode"),
            Some("workspace"),
            "session-1",
            Some("main"),
            model("deepseek", "deepseek-v4.1"),
            changes(&storage, "src/lib.rs", b"content"),
            1_000_000,
        );
        fresh.dedup_key = Some("event-1".to_string());
        let error = integrations
            .ingest_change_set(fresh)
            .expect_err("a fresh claim must not be stolen");
        assert!(matches!(error, StorageError::Conflict { .. }), "{error}");

        // The abandoned row is old enough to reclaim, so the delivery records.
        storage
            .database()
            .with_connection(|connection| {
                connection.execute("UPDATE integration_events SET created_at = 600000", [])?;
                Ok(())
            })
            .expect("ages the claim");
        let mut stale = request(
            project,
            descriptor("opencode", "OpenCode"),
            Some("workspace"),
            "session-1",
            Some("main"),
            model("deepseek", "deepseek-v4.1"),
            changes(&storage, "src/lib.rs", b"content"),
            1_000_000,
        );
        stale.dedup_key = Some("event-1".to_string());
        assert!(matches!(
            integrations.ingest_change_set(stale).expect("records"),
            IngestOutcome::Recorded { .. }
        ));
        assert_eq!(count_uncompleted_claims(&storage), 0);
    }

    #[test]
    fn concurrent_deliveries_of_one_event_record_exactly_once() {
        let (_temp, storage, project) = fixture();
        let files = changes(&storage, "src/lib.rs", b"content");
        let tool = descriptor("opencode", "OpenCode");

        let mut handles = Vec::new();
        for _ in 0..4 {
            let storage = storage.clone();
            let template = request(
                project,
                tool.clone(),
                Some("workspace"),
                "session-1",
                Some("main"),
                model("deepseek", "deepseek-v4.1"),
                files.clone(),
                1_000,
            );
            handles.push(std::thread::spawn(move || {
                let mut request = template;
                request.dedup_key = Some("event-1".to_string());
                storage.integrations().ingest_change_set(request)
            }));
        }

        let mut recorded = 0;
        let mut duplicates = 0;
        for handle in handles {
            match handle.join().expect("thread").expect("ingest") {
                IngestOutcome::Recorded { .. } => recorded += 1,
                IngestOutcome::Duplicate { .. } => duplicates += 1,
                IngestOutcome::Applied => panic!("ingest cannot apply without a change set"),
            }
        }
        assert_eq!(recorded, 1);
        assert_eq!(duplicates, 3);
        assert_eq!(count_uncompleted_claims(&storage), 0);
        assert_eq!(
            storage
                .integrations()
                .change_sets_for_tool(project, tool.key())
                .expect("lists")
                .len(),
            1
        );
    }
}
