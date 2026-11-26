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

use agentundo_core::integration::{
    AdapterCapability, AgentIdentity, AgentKind, Attribution, AttributionConfidence,
    CapabilitySupport, IngestOutcome, IntegrationMechanism, ModelContext, OperationKind, RunState,
    SessionRef, ToolDescriptor, ToolInstanceKey, ToolKey, MAX_EVENT_FILES,
};
use agentundo_core::{
    AgentId, ChangeSet, ChangeSetId, ExecutionSegmentId, FileChange, ProjectId, SessionId,
    Timestamp, ToolId, ToolInstanceId,
};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use crate::change_repository::{OperationAttribution, SqliteChangeRepository};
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
    changes: SqliteChangeRepository,
}

impl SqliteIntegrationRepository {
    /// Creates a repository over the given database.
    pub fn new(database: &Database) -> Self {
        Self {
            database: database.clone(),
            changes: SqliteChangeRepository::new(database),
        }
    }

    /// Registers a tool or refreshes its display name.
    pub fn ensure_tool(&self, descriptor: &ToolDescriptor, at: Timestamp) -> StorageResult<ToolId> {
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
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

            // The descriptor is authoritative: replacing the rows means a
            // capability the adapter no longer claims stops being advertised.
            transaction.execute("DELETE FROM tool_capabilities WHERE tool_id = ?1", [id])?;
            for support in descriptor.capabilities().supports_list() {
                transaction.execute(
                    "INSERT INTO tool_capabilities (tool_id, capability, mechanism)
                     VALUES (?1, ?2, ?3)",
                    params![id, support.capability.as_str(), support.mechanism.as_str()],
                )?;
            }

            let tool = ToolId::new(id)?;
            transaction.commit()?;
            Ok(tool)
        })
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
        let Some(instance) = instance else {
            return Ok(None);
        };

        self.database.with_connection(|connection| {
            if let Some(id) = connection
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

            connection.execute(
                "INSERT INTO tool_instances (project_id, tool_id, instance_key, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![project.get(), tool.get(), instance.as_str(), at.as_millis()],
            )?;
            ToolInstanceId::new(connection.last_insert_rowid())
                .map(Some)
                .map_err(StorageError::from)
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
        self.database.with_connection(|connection| {
            let existing: Option<(i64, String)> = connection
                .query_row(
                    "SELECT id, kind FROM agents
                     WHERE project_id = ?1 AND tool_id = ?2 AND instance_key = ?3 AND name = ?4",
                    params![project.get(), tool.get(), scope, identity.name()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;

            let id = if let Some((id, stored_kind)) = existing {
                // An adapter may learn a role later. A known role is never
                // replaced, and an unknown one is only upgraded.
                if stored_kind == AgentKind::Unknown.as_str()
                    && identity.kind() != AgentKind::Unknown
                {
                    connection.execute(
                        "UPDATE agents SET kind = ?1 WHERE id = ?2",
                        params![identity.kind().as_str(), id],
                    )?;
                }
                id
            } else {
                let parent = match identity.parent() {
                    Some(parent_name) => {
                        let parent: Option<i64> = connection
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

                connection.execute(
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
                connection.last_insert_rowid()
            };

            AgentId::new(id).map_err(StorageError::from)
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
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;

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
                let session = SessionId::new(id)?;
                transaction.commit()?;
                return Ok(session);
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
            transaction.commit()?;
            Ok(session)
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
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;

            // The three identifiers come from one request, but this method is
            // public: a caller must not be able to attach a session and an agent
            // from two different projects to one segment.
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
                    let segment = ExecutionSegmentId::new(*id)?;
                    transaction.commit()?;
                    return Ok(segment);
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
            let segment = ExecutionSegmentId::new(transaction.last_insert_rowid())?;
            transaction.commit()?;
            Ok(segment)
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

    /// Records one attributed change through the shared ingest path.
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

        let tool = self.ensure_tool(&request.tool, request.at)?;
        // Claim before resolving anything else. A duplicate delivery must not
        // create an instance, session or segment as a side effect, especially
        // not a segment that would reopen an old model context.
        let claim = match request.dedup_key.as_deref() {
            Some(key) => match self.claim_event(
                request.project,
                tool,
                request.instance_scope(),
                key,
                request.at,
            )? {
                EventClaim::Duplicate { change_set } => {
                    return Ok(IngestOutcome::Duplicate { change_set });
                }
                EventClaim::Claimed { event } => Some(event),
                EventClaim::InProgress => {
                    return Err(StorageError::Conflict {
                        message: "a delivery with this deduplication key is still being recorded"
                            .to_string(),
                    });
                }
            },
            None => None,
        };

        let instance =
            self.ensure_instance(request.project, tool, request.instance.as_ref(), request.at)?;
        let agent = match request.agent.as_ref() {
            Some(identity) => Some(self.ensure_agent(
                request.project,
                tool,
                instance,
                request.instance_scope(),
                identity,
                request.at,
            )?),
            None => None,
        };
        let session = self.ensure_session(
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
            Some(agent) => Some(self.ensure_segment(
                request.project,
                session,
                agent,
                &request.model,
                request.at,
            )?),
            None => None,
        };

        let outcome = (|| {
            let operation = self.changes.record_operation_with_attribution(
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
            let change_set = self.changes.record_change_set(&change_set)?;
            if let Some(event) = claim {
                self.complete_event(event, change_set)?;
            }
            Ok(IngestOutcome::Recorded { change_set })
        })();

        if outcome.is_err() {
            if let Some(event) = claim {
                // Releasing the claim lets a retry record the work instead of
                // leaving a permanent "in progress" row behind.
                let _ = self.release_event(event);
            }
        }
        outcome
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

    fn claim_event(
        &self,
        project: ProjectId,
        tool: ToolId,
        scope: &str,
        key: &str,
        at: Timestamp,
    ) -> StorageResult<EventClaim> {
        self.database.with_connection(|connection| {
            if let Some((_id, change_set)) = connection
                .query_row(
                    "SELECT id, change_set_id FROM integration_events
                     WHERE project_id = ?1 AND tool_id = ?2
                       AND instance_scope = ?3 AND dedup_key = ?4",
                    params![project.get(), tool.get(), scope, key],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
                )
                .optional()?
            {
                return match change_set {
                    Some(change_set) => Ok(EventClaim::Duplicate {
                        change_set: Some(ChangeSetId::new(change_set)?),
                    }),
                    None => Ok(EventClaim::InProgress),
                };
            }

            connection.execute(
                "INSERT INTO integration_events
                    (project_id, tool_id, instance_scope, dedup_key, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![project.get(), tool.get(), scope, key, at.as_millis()],
            )?;
            Ok(EventClaim::Claimed {
                event: EventId::new(connection.last_insert_rowid())?,
            })
        })
    }

    fn complete_event(&self, event: EventId, change_set: ChangeSetId) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            connection.execute(
                "UPDATE integration_events SET change_set_id = ?1 WHERE id = ?2",
                params![change_set.get(), event.get()],
            )?;
            Ok(())
        })
    }

    fn release_event(&self, event: EventId) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            connection.execute(
                "DELETE FROM integration_events WHERE id = ?1 AND change_set_id IS NULL",
                [event.get()],
            )?;
            Ok(())
        })
    }
}

/// Result of claiming a deduplication key.
enum EventClaim {
    Claimed { event: EventId },
    Duplicate { change_set: Option<ChangeSetId> },
    InProgress,
}

/// Identifier of one `integration_events` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EventId(i64);

impl EventId {
    fn new(value: i64) -> StorageResult<Self> {
        if value <= 0 {
            return Err(StorageError::Corrupted {
                message: format!("integration event id must be positive, got {value}"),
            });
        }
        Ok(Self(value))
    }

    fn get(self) -> i64 {
        self.0
    }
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
}
