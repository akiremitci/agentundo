// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: opencode.rs
// Author: Ahmet Kiremitci
// Description: Read-only OpenCode adapter over its local SQLite database

//! OpenCode adapter.
//!
//! OpenCode stores sessions, messages and tool parts in `opencode.db`. The
//! adapter opens that database strictly read-only and translates the documented
//! rows into neutral events:
//!
//! - `session_v2` supplies the session, parent session, agent, model, provider,
//!   token totals and archive time.
//! - Tool calls named `edit`, `write`, `patch`, `apply_patch` or `multiedit`
//!   supply the changed paths. OpenCode writes a call either as a `session_part`
//!   row or as a block inside `session_message.content`, and some builds write
//!   both. Both stores are read and merged by tool-call identity, so a call is
//!   counted once whichever layout the database uses.
//! - Each message carries its own model, so a model change inside one session is
//!   attributed to the messages that actually used that model.
//!
//! No capability is claimed for a fact the database does not contain. A router,
//! for example, is not stored by OpenCode, so the descriptor omits router
//! detection instead of guessing it from the provider.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use agentundo_core::integration::{
    AdapterCapability, AdapterEvent, AdapterEventKind, AgentIdentity, AgentKind, ModelContext,
    ObservedFile, OperationObservation, SessionRef, ToolDescriptor, ToolEventContext, UsageReport,
};
use agentundo_core::Timestamp;
use rusqlite::Connection;

use crate::discovery::opencode_database;
use crate::{
    descriptor, AdapterError, CapabilityPairs, PollContext, PollCursor, ToolAdapter, ToolDetection,
    OPENCODE_KEY,
};

/// Model context reported by an OpenCode session row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ReportedModel {
    provider: Option<String>,
    model: Option<String>,
}

impl ReportedModel {
    fn context(&self) -> ModelContext {
        let mut context = ModelContext::unknown();
        if let Some(provider) = &self.provider {
            if let Ok(next) = context.clone().with_provider(provider) {
                context = next;
            }
        }
        if let Some(model) = &self.model {
            if let Ok(next) = context.clone().with_model(model) {
                context = next;
            }
        }
        context
    }

    fn signature(&self) -> String {
        format!(
            "{}|{}",
            self.provider.as_deref().unwrap_or(""),
            self.model.as_deref().unwrap_or("")
        )
    }
}

/// OpenCode adapter implementation.
pub struct OpenCodeAdapter;

impl ToolAdapter for OpenCodeAdapter {
    fn key(&self) -> &'static str {
        OPENCODE_KEY
    }

    fn descriptor(&self) -> ToolDescriptor {
        const CAPABILITIES: CapabilityPairs = &[
            (
                AdapterCapability::ToolDetection,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::AgentDetection,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::SubagentDetection,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::ModelDetection,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::ProviderDetection,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::SessionDetection,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::FileChanges,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::ModelChanges,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::AgentChanges,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::TokenUsage,
                agentundo_core::integration::IntegrationMechanism::StateFile,
            ),
        ];
        descriptor(OPENCODE_KEY, "OpenCode", CAPABILITIES)
    }

    fn detect(&self, home: &Path) -> ToolDetection {
        crate::discovery::detect_opencode(home)
    }

    fn poll(
        &self,
        context: &PollContext<'_>,
        cursor: &mut PollCursor,
    ) -> Result<Vec<AdapterEvent>, AdapterError> {
        let home = context.home;
        let database = opencode_database(home);
        if !database.is_file() {
            return Err(AdapterError::unavailable("opencode.db was not found"));
        }
        poll_database(&database, context, cursor)
    }
}

/// Polls one OpenCode database. Exposed for fixture tests.
pub fn poll_database(
    database: &Path,
    context: &PollContext<'_>,
    cursor: &mut PollCursor,
) -> Result<Vec<AdapterEvent>, AdapterError> {
    let connection = crate::open_read_only(database).map_err(|error| AdapterError::Database {
        path: database.to_path_buf(),
        message: error.to_string(),
    })?;

    let has_v2: bool = connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'session_v2')",
            [],
            |row| row.get(0),
        )
        .map_err(|error| AdapterError::Database {
            path: database.to_path_buf(),
            message: error.to_string(),
        })?;
    if !has_v2 {
        return Err(AdapterError::unavailable(
            "this OpenCode database has no session_v2 table; the legacy schema is not supported by this adapter yet",
        ));
    }

    let root = context.root.to_string_lossy().to_string();
    let like = format!("{root}/%");

    // The first poll starts at "now": a fresh installation must not replay
    // pre-monitoring history into the activity log. The cursor is persisted, so
    // later polls resume from the last observed record.
    let mut watermark = cursor.counter("opencode.watermark");
    if watermark == 0 {
        watermark = context.now.as_millis();
        cursor.set_counter("opencode.watermark", watermark);
    }
    let mut statement = connection
        .prepare(
            "SELECT id, parent_id, agent, model, tokens_input, tokens_output,
                    time_created, time_updated, time_archived
             FROM session_v2
             WHERE (directory = ?1 OR path = ?1 OR directory LIKE ?2)
               AND time_updated >= ?3
             ORDER BY time_updated DESC
             LIMIT 50",
        )
        .map_err(|error| AdapterError::Database {
            path: database.to_path_buf(),
            message: error.to_string(),
        })?;
    let sessions = statement
        .query_map(
            [root.as_str(), like.as_str(), &watermark.to_string()],
            |row| {
                Ok(SessionRow {
                    id: row.get(0)?,
                    parent_id: row.get(1)?,
                    agent: row.get(2)?,
                    model: row.get(3)?,
                    tokens_input: row.get::<_, i64>(4)?.max(0) as u64,
                    tokens_output: row.get::<_, i64>(5)?.max(0) as u64,
                    time_created: row.get(6)?,
                    time_updated: row.get(7)?,
                    time_archived: row.get(8)?,
                })
            },
        )
        .map_err(|error| AdapterError::Database {
            path: database.to_path_buf(),
            message: error.to_string(),
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| AdapterError::Database {
            path: database.to_path_buf(),
            message: error.to_string(),
        })?;
    drop(statement);

    let mut events = Vec::new();
    let mut newest = watermark;

    for session in &sessions {
        let at = Timestamp::from_millis(session.time_updated.max(session.time_created)).map_err(
            |error| AdapterError::unavailable(format!("invalid OpenCode session time: {error}")),
        )?;
        let session_ref = SessionRef::new(&session.id).map_err(|error| {
            AdapterError::unavailable(format!("invalid OpenCode session id: {error}"))
        })?;
        let model = parse_model(session.model.as_deref());
        let agent_name = session
            .agent
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());

        let state_key = format!("opencode.session.{}", session.id);
        let state = format!(
            "{}|{}|{}",
            agent_name.unwrap_or(""),
            model.signature(),
            session.parent_id.as_deref().unwrap_or("")
        );
        if cursor.mark(&state_key).is_none() {
            let agent =
                agent_name.and_then(|name| AgentIdentity::new(name, AgentKind::Unknown).ok());
            events.push(event(
                context,
                &session_ref,
                at,
                AdapterEventKind::SessionStarted {
                    agent,
                    task_ref: None,
                    parent: session
                        .parent_id
                        .as_deref()
                        .and_then(|parent| SessionRef::new(parent).ok()),
                },
            ));
            cursor.set_mark(state_key.clone(), state.clone());
            if model.provider.is_some() || model.model.is_some() {
                events.push(event(
                    context,
                    &session_ref,
                    at,
                    AdapterEventKind::ModelChanged(model.context()),
                ));
            }
        } else {
            let previous = cursor.mark(&state_key).unwrap_or("").to_string();
            let (previous_agent, previous_model) = split_state(&previous);
            if previous_agent != agent_name.unwrap_or("") {
                if let Some(name) = agent_name {
                    if let Ok(identity) = AgentIdentity::new(name, AgentKind::Unknown) {
                        events.push(event(
                            context,
                            &session_ref,
                            at,
                            AdapterEventKind::AgentChanged(identity),
                        ));
                    }
                }
            }
            if previous_model != model.signature()
                && (model.provider.is_some() || model.model.is_some())
            {
                events.push(event(
                    context,
                    &session_ref,
                    at,
                    AdapterEventKind::ModelChanged(model.context()),
                ));
            }
            cursor.set_mark(state_key.clone(), state);
        }

        // Token totals are cumulative per session; only the delta is reported so
        // a repeated poll never inflates the recorded usage.
        let in_key = format!("opencode.tokens.{}.in", session.id);
        let out_key = format!("opencode.tokens.{}.out", session.id);
        let previous_input = cursor.counter(&in_key).max(0) as u64;
        let previous_output = cursor.counter(&out_key).max(0) as u64;
        if session.time_updated >= watermark
            && (session.tokens_input > previous_input || session.tokens_output > previous_output)
        {
            events.push(event(
                context,
                &session_ref,
                at,
                AdapterEventKind::UsageReported(UsageReport::new(
                    session.tokens_input.saturating_sub(previous_input),
                    session.tokens_output.saturating_sub(previous_output),
                )),
            ));
            cursor.set_counter(in_key, session.tokens_input as i64);
            cursor.set_counter(out_key, session.tokens_output as i64);
        }

        if session.time_archived.is_some() {
            let key = format!("opencode.ended.{}", session.id);
            if cursor.mark(&key).is_none() {
                events.push(event(
                    context,
                    &session_ref,
                    at,
                    AdapterEventKind::SessionEnded,
                ));
                cursor.set_mark(key, "1");
            }
        }

        let scan = change_parts(&connection, &session.id, watermark).map_err(|error| {
            AdapterError::Database {
                path: database.to_path_buf(),
                message: error.to_string(),
            }
        })?;
        if let Some(scanned) = scan.newest {
            newest = newest.max(scanned);
        }
        for part in scan.parts {
            newest = newest.max(part.time_created);
            // A watermark compares timestamps, and a message and its tool call
            // can share one millisecond, so `>= watermark` alone replays the
            // last message. The part identity (message plus index) cannot
            // repeat, so each call is processed exactly once.
            let seen_key = format!("opencode.part.{}.{}", part.message_id, part.ordinal);
            if cursor.mark(&seen_key).is_some() {
                continue;
            }
            cursor.set_mark(seen_key, "1");
            let Some(observed) = part.change_kind() else {
                continue;
            };
            let Some(relative) = normalize_reported_path(&observed.path, context.root) else {
                continue;
            };
            let Ok(file) = ObservedFile::new(&relative) else {
                continue;
            };
            let dedup = format!(
                "opencode:{}:{}:{}",
                session.id, part.message_id, part.ordinal
            );
            let at = Timestamp::from_millis(part.time_created).unwrap_or(context.now);
            // The message's own model wins over the session model: it is what
            // actually produced this call, and it is the only way a model change
            // inside one session can be attributed per change.
            let part_model = part.model.as_ref().unwrap_or(&model).context();
            events.push(event(
                context,
                &session_ref,
                at,
                AdapterEventKind::ChangesObserved {
                    operation: OperationObservation {
                        kind: agentundo_core::integration::OperationKind::Agent,
                        instruction: None,
                        external_ref: observed.part_id.clone(),
                        dedup_key: Some(dedup),
                        model: part_model,
                    },
                    files: vec![file],
                },
            ));
        }
    }

    if newest > watermark {
        cursor.set_counter("opencode.watermark", newest);
    }
    Ok(events)
}

fn change_parts(
    connection: &Connection,
    session_id: &str,
    watermark: i64,
) -> Result<PartScan, rusqlite::Error> {
    // The `session_part` table is not present in every database version; a
    // missing table means that layout simply has nothing to contribute.
    let mut parts = if has_table(connection, "session_part")? {
        part_rows(connection, session_id, watermark)?
    } else {
        Vec::new()
    };
    let mut newest = parts
        .iter()
        .map(|part| part.time_created)
        .max()
        .unwrap_or(watermark);

    // Newer databases also keep the whole message, including the model that
    // produced it and sometimes the tool call itself. Both stores are read and
    // merged by tool-call identity: the same call must never be counted twice,
    // and a message's own model must reach the call it belongs to.
    if has_table(connection, "session_message")? {
        let messages = message_rows(connection, session_id, watermark)?;
        let mut models: BTreeMap<String, ReportedModel> = BTreeMap::new();
        for message in &messages {
            newest = newest.max(message.time_created);
            if let Some(model) = &message.model {
                models.insert(message.id.clone(), model.clone());
            }
        }
        for part in &mut parts {
            if part.model.is_none() {
                part.model = models.get(&part.message_id).cloned();
            }
        }
        let mut seen: BTreeSet<String> = parts
            .iter()
            .filter_map(|part| part_identity(&part.data))
            .collect();
        for message in messages {
            let Some(blocks) = tool_blocks(&message.data) else {
                continue;
            };
            for (index, block) in blocks.into_iter().enumerate() {
                if let Some(identity) = &block.identity {
                    if !seen.insert(identity.clone()) {
                        continue;
                    }
                }
                parts.push(PartRow {
                    message_id: message.id.clone(),
                    ordinal: i64::try_from(index).unwrap_or(0),
                    data: block.data,
                    time_created: block.time_created,
                    model: message.model.clone(),
                });
            }
        }
    }

    parts.sort_by_key(|part| part.time_created);
    Ok(PartScan {
        parts,
        newest: Some(newest),
    })
}

/// Tool calls of one scan, plus the newest record the scan looked at.
///
/// The newest timestamp is reported separately from the calls: a message with no
/// file change must still advance the watermark, otherwise every poll re-reads
/// it.
struct PartScan {
    parts: Vec<PartRow>,
    newest: Option<i64>,
}

/// Reads the canonical `session_part` tool rows.
fn part_rows(
    connection: &Connection,
    session_id: &str,
    watermark: i64,
) -> Result<Vec<PartRow>, rusqlite::Error> {
    let mut statement = connection.prepare(
        "SELECT message_id, ordinal, data, time_created
         FROM session_part
         WHERE session_id = ?1 AND type = 'tool' AND time_created >= ?2
         ORDER BY time_created ASC
         LIMIT 2000",
    )?;
    let rows = statement
        .query_map([session_id, &watermark.to_string()], |row| {
            Ok(PartRow {
                message_id: row.get(0)?,
                ordinal: row.get(1)?,
                data: row.get(2)?,
                time_created: row.get(3)?,
                model: None,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // A call that is still running is re-read on the next poll instead of being
    // consumed now; its timestamp must not advance the watermark either.
    Ok(rows
        .into_iter()
        .filter(|row| completion_of(&row.data) != Completion::Pending)
        .collect())
}

/// One message row of a session, with the model it recorded.
struct MessageRow {
    id: String,
    data: String,
    model: Option<ReportedModel>,
    time_created: i64,
}

/// Reads the messages of one session, with the model each one recorded.
fn message_rows(
    connection: &Connection,
    session_id: &str,
    watermark: i64,
) -> Result<Vec<MessageRow>, rusqlite::Error> {
    let mut statement = connection.prepare(
        "SELECT id, data, time_created
         FROM session_message
         WHERE session_id = ?1 AND time_created >= ?2
         ORDER BY time_created ASC
         LIMIT 2000",
    )?;
    let rows = statement
        .query_map([session_id, &watermark.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, data, time_created)| MessageRow {
            model: message_model(&data),
            id,
            data,
            time_created,
        })
        .collect())
}

/// Reads the model an assistant message recorded.
fn message_model(data: &str) -> Option<ReportedModel> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    let model = value.get("model")?;
    let reported = ReportedModel {
        provider: model
            .get("providerID")
            .or_else(|| model.get("provider_id"))
            .and_then(|value| value.as_str())
            .map(str::to_owned),
        model: model
            .get("id")
            .or_else(|| model.get("modelID"))
            .and_then(|value| value.as_str())
            .map(str::to_owned),
    };
    (reported.provider.is_some() || reported.model.is_some()).then_some(reported)
}

/// A tool call embedded in a message's `content` array.
struct ContentBlock {
    identity: Option<String>,
    data: String,
    time_created: i64,
}

/// Extracts tool calls embedded in a message's `content` array.
///
/// Some OpenCode 2.x builds write each tool call once as a `session_part` row
/// and once as a content block; others write only the block. Returning both and
/// letting the caller merge by identity keeps either layout correct.
fn tool_blocks(data: &str) -> Option<Vec<ContentBlock>> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    let content = value.get("content")?.as_array()?;
    let fallback = value
        .get("time")
        .and_then(|time| time.get("created"))
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0);
    let mut blocks = Vec::new();
    for block in content.iter() {
        if block.get("type").and_then(|kind| kind.as_str()) != Some("tool") {
            continue;
        }
        let at = block
            .get("time")
            .and_then(|time| {
                time.get("completed")
                    .or_else(|| time.get("ran"))
                    .or_else(|| time.get("created"))
            })
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(fallback);
        let rendered = block.to_string();
        if completion_of(&rendered) == Completion::Pending {
            continue;
        }
        blocks.push(ContentBlock {
            identity: part_identity(&rendered),
            data: rendered,
            time_created: at,
        });
    }
    Some(blocks)
}

/// The tool-call identity OpenCode writes on a call, when it writes one.
fn part_identity(data: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    value
        .get("id")
        .and_then(|id| id.as_str())
        .map(str::to_owned)
}

/// How far a recorded tool call has progressed.
///
/// OpenCode writes a message row before its tool call has finished, so a call
/// can be read while it is still running. Such a call is not an observation yet:
/// treating it as one both loses the finished call and advances the watermark
/// past it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Completion {
    /// The call finished and produced its final result.
    Completed,
    /// The call finished without a result (error, cancellation).
    Failed,
    /// The call is still running; read it again on a later poll.
    Pending,
}

/// Classifies the recorded state of a tool call.
fn completion_of(data: &str) -> Completion {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
        return Completion::Failed;
    };
    match value
        .get("state")
        .and_then(|state| state.get("status"))
        .and_then(|status| status.as_str())
    {
        Some("completed") => Completion::Completed,
        Some("error" | "failed" | "cancelled" | "aborted") => Completion::Failed,
        _ => Completion::Pending,
    }
}

/// Reports whether the database has a table with this exact name.
fn has_table(connection: &Connection, name: &str) -> Result<bool, rusqlite::Error> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    )
}

struct SessionRow {
    id: String,
    parent_id: Option<String>,
    agent: Option<String>,
    model: Option<String>,
    tokens_input: u64,
    tokens_output: u64,
    time_created: i64,
    time_updated: i64,
    time_archived: Option<i64>,
}

/// One tool call, in whichever layout the database stored it.
struct PartRow {
    message_id: String,
    ordinal: i64,
    data: String,
    time_created: i64,
    /// Model reported by the message that ran the call, when the layout
    /// records one. A `session_part` row has none and falls back to the
    /// session model.
    model: Option<ReportedModel>,
}

impl PartRow {
    fn change_kind(&self) -> Option<ObservedPart> {
        let value: serde_json::Value = serde_json::from_str(&self.data).ok()?;
        let name = value.get("name")?.as_str()?;
        if !matches!(
            name,
            "edit" | "write" | "patch" | "apply_patch" | "multiedit"
        ) {
            return None;
        }
        if completion_of(&self.data) != Completion::Completed {
            return None;
        }
        let input = value.get("state")?.get("input")?;
        let path = ["path", "filePath", "file_path", "target_file"]
            .iter()
            .find_map(|key| input.get(*key).and_then(|value| value.as_str()))?;
        Some(ObservedPart {
            path: path.to_owned(),
            part_id: value
                .get("id")
                .and_then(|id| id.as_str())
                .map(str::to_owned),
        })
    }
}

struct ObservedPart {
    path: String,
    part_id: Option<String>,
}

fn parse_model(raw: Option<&str>) -> ReportedModel {
    let Some(raw) = raw else {
        return ReportedModel::default();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return ReportedModel::default();
    };
    ReportedModel {
        provider: value
            .get("providerID")
            .or_else(|| value.get("provider_id"))
            .and_then(|value| value.as_str())
            .map(str::to_owned),
        model: value
            .get("id")
            .or_else(|| value.get("modelID"))
            .and_then(|value| value.as_str())
            .map(str::to_owned),
    }
}

fn split_state(state: &str) -> (String, String) {
    let mut parts = state.split('|');
    (
        parts.next().unwrap_or("").to_owned(),
        format!(
            "{}|{}",
            parts.next().unwrap_or(""),
            parts.next().unwrap_or("")
        ),
    )
}

fn event(
    context: &PollContext<'_>,
    session: &SessionRef,
    at: Timestamp,
    kind: AdapterEventKind,
) -> AdapterEvent {
    AdapterEvent::new(
        ToolEventContext {
            tool: agentundo_core::integration::ToolKey::new(OPENCODE_KEY)
                .expect("constant tool key"),
            instance: None,
            attribution: agentundo_core::integration::Attribution::new(
                "opencode.database",
                agentundo_core::integration::AttributionConfidence::Reported,
            )
            .expect("constant attribution"),
        },
        context.project,
        session.clone(),
        at,
        kind,
    )
}

/// Converts a tool-reported path to a project-relative path when possible.
///
/// A path outside the project is ignored: the adapter must never point the
/// reader at a file the user did not register.
fn normalize_reported_path(path: &str, root: &Path) -> Option<PathBuf> {
    let path = Path::new(path);
    let relative = if path.is_absolute() {
        path.strip_prefix(root).ok()?.to_path_buf()
    } else {
        path.to_path_buf()
    };
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return None;
    }
    Some(relative)
}

/// Returns the set of file tools that produce recoverable changes.
pub fn file_tools() -> BTreeSet<&'static str> {
    ["edit", "write", "patch", "apply_patch", "multiedit"]
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_json_is_split_into_provider_and_model() {
        let model = parse_model(Some(
            r#"{"id":"deepseek-v4.1-flash","providerID":"evren","variant":"default"}"#,
        ));
        assert_eq!(model.provider.as_deref(), Some("evren"));
        assert_eq!(model.model.as_deref(), Some("deepseek-v4.1-flash"));
        assert_eq!(parse_model(Some("not json")), ReportedModel::default());
    }

    #[test]
    fn absolute_paths_inside_the_root_become_relative() {
        assert_eq!(
            normalize_reported_path("/work/project/src/lib.rs", Path::new("/work/project")),
            Some(PathBuf::from("src/lib.rs"))
        );
        assert_eq!(
            normalize_reported_path("/etc/passwd", Path::new("/work/project")),
            None
        );
        assert_eq!(
            normalize_reported_path("../outside.rs", Path::new("/work/project")),
            None
        );
    }

    #[test]
    fn the_descriptor_does_not_claim_a_router() {
        let adapter = OpenCodeAdapter;
        let descriptor = adapter.descriptor();
        let supports = descriptor.capabilities().supports_list();
        assert!(!supports
            .iter()
            .any(|support| support.capability == AdapterCapability::RouterDetection));
        assert!(supports
            .iter()
            .any(|support| support.capability == AdapterCapability::TokenUsage));
    }

    #[test]
    fn changes_and_identity_are_read_from_a_fixture_database() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project");
        let database = temp.path().join("opencode.db");
        let now = Timestamp::from_millis(2_000_000_000_000).expect("timestamp");
        {
            let connection = rusqlite::Connection::open(&database).expect("opens");
            connection
                .execute_batch(
                    "CREATE TABLE session_v2 (
                        id TEXT PRIMARY KEY, parent_id TEXT, agent TEXT, model TEXT,
                        tokens_input INTEGER, tokens_output INTEGER,
                        time_created INTEGER, time_updated INTEGER, time_archived INTEGER,
                        directory TEXT, path TEXT
                    );
                    CREATE TABLE session_part (
                        message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT,
                        data TEXT, time_created INTEGER, time_updated INTEGER
                    );",
                )
                .expect("schema");
            connection
                .execute(
                    "INSERT INTO session_v2 VALUES
                        ('ses_1', NULL, 'main', '{\"id\":\"deepseek\",\"providerID\":\"evren\"}',
                         10, 4, ?1, ?1, NULL, ?2, NULL)",
                    rusqlite::params![now.as_millis(), root.to_string_lossy()],
                )
                .expect("session");
            connection
                .execute(
                    "INSERT INTO session_part VALUES
                        ('msg_1', 'ses_1', 0, 'tool',
                         '{\"name\":\"edit\",\"id\":\"part_1\",\"state\":{\"status\":\"completed\",\"input\":{\"path\":\"src/lib.rs\"}}}',
                         ?1, ?1)",
                    [now.as_millis()],
                )
                .expect("part");
        }

        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: &root,
            home: temp.path(),
            now,
        };
        let mut cursor = PollCursor::default();
        let first = poll_database(&database, &context, &mut cursor).expect("polls");
        assert!(first
            .iter()
            .any(|event| matches!(event.kind, AdapterEventKind::SessionStarted { .. })));
        assert!(first.iter().any(|event| matches!(
            &event.kind,
            AdapterEventKind::ChangesObserved { files, .. }
                if files.iter().any(|file| file.path() == Path::new("src/lib.rs"))
        )));
        assert!(first.iter().any(|event| matches!(
            event.kind,
            AdapterEventKind::UsageReported(usage) if usage.input_tokens == 10
        )));

        let second = poll_database(&database, &context, &mut cursor).expect("polls");
        assert!(!second
            .iter()
            .any(|event| matches!(event.kind, AdapterEventKind::SessionStarted { .. })));
    }

    /// OpenCode 2.x keeps tool calls inside `session_message.content`, not in
    /// `session_part`. Reading only the older layout silently recorded nothing
    /// for a real agent run, so this fixture mirrors the real row shape.
    #[test]
    fn tool_calls_are_read_from_the_message_content_layout() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project");
        let database = temp.path().join("opencode.db");
        let now = Timestamp::from_millis(2_000_000_000_000).expect("timestamp");
        let at = now.as_millis();
        let message = format!(
            r#"{{"agent":"build","model":{{"id":"glm-5.3","providerID":"evren"}},
                 "time":{{"created":{at}}},
                 "content":[
                   {{"type":"tool","id":"call_1","name":"read",
                     "state":{{"status":"completed","input":{{"path":"{root}/src/read.rs"}}}}}},
                   {{"type":"tool","id":"call_2","name":"edit",
                     "state":{{"status":"completed","input":{{"path":"{root}/src/lib.rs"}}}},
                     "time":{{"completed":{at}}}}},
                   {{"type":"tool","id":"call_3","name":"batch",
                     "state":{{"status":"completed","input":{{"path":"{root}/src/ignored.rs"}}}}}}
                 ]}}"#,
            root = root.to_string_lossy(),
            at = at
        );
        {
            let connection = rusqlite::Connection::open(&database).expect("opens");
            connection
                .execute_batch(
                    "CREATE TABLE session_v2 (
                        id TEXT PRIMARY KEY, parent_id TEXT, agent TEXT, model TEXT,
                        tokens_input INTEGER, tokens_output INTEGER,
                        time_created INTEGER, time_updated INTEGER, time_archived INTEGER,
                        directory TEXT, path TEXT
                    );
                    CREATE TABLE session_message (
                        id TEXT PRIMARY KEY, session_id TEXT, data TEXT, time_created INTEGER
                    );",
                )
                .expect("schema");
            connection
                .execute(
                    "INSERT INTO session_v2 VALUES
                        ('ses_1', NULL, 'build', '{\"id\":\"glm-5.3\",\"providerID\":\"evren\"}',
                         0, 0, ?1, ?1, NULL, ?2, NULL)",
                    rusqlite::params![at, root.to_string_lossy()],
                )
                .expect("session");
            connection
                .execute(
                    "INSERT INTO session_message VALUES ('msg_1', 'ses_1', ?1, ?2)",
                    rusqlite::params![message, at],
                )
                .expect("message");
        }

        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: &root,
            home: temp.path(),
            now,
        };
        let mut cursor = PollCursor::default();
        let events = poll_database(&database, &context, &mut cursor).expect("polls");
        let files: Vec<_> = events
            .iter()
            .filter_map(|event| match &event.kind {
                AdapterEventKind::ChangesObserved { files, operation } => {
                    Some((files.clone(), operation.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(files.len(), 1, "only the edit call is a file change");
        assert_eq!(files[0].0.len(), 1);
        assert_eq!(files[0].0[0].path(), Path::new("src/lib.rs"));
        // The message's own model is attributed, not a guess.
        assert_eq!(files[0].1.model.model(), Some("glm-5.3"));
        assert_eq!(files[0].1.model.provider(), Some("evren"));

        // A second poll at the same content must not replay the change.
        let again = poll_database(&database, &context, &mut cursor).expect("polls");
        assert!(!again
            .iter()
            .any(|event| matches!(event.kind, AdapterEventKind::ChangesObserved { .. })));
    }

    /// A real OpenCode 2.x database keeps the tool call as a `session_part` row
    /// while the message keeps only the model. Reading one store alone loses
    /// either the change or the model, so both are read and merged.
    #[test]
    fn a_part_row_takes_its_model_from_the_message_that_ran_it() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project");
        let database = temp.path().join("opencode.db");
        let now = Timestamp::from_millis(3_000_000_000_000).expect("timestamp");
        let at = now.as_millis();
        let message = format!(
            r#"{{"agent":"build","model":{{"id":"glm-5.3","providerID":"evren"}},
                 "time":{{"created":{at}}},"content":[]}}"#
        );
        let part = format!(
            r#"{{"type":"tool","id":"call_edit","name":"edit",
                 "state":{{"status":"completed","input":{{"path":"{root}/math.js"}}}}}}"#,
            root = root.to_string_lossy()
        );
        {
            let connection = rusqlite::Connection::open(&database).expect("opens");
            connection
                .execute_batch(
                    "CREATE TABLE session_v2 (
                        id TEXT PRIMARY KEY, parent_id TEXT, agent TEXT, model TEXT,
                        tokens_input INTEGER, tokens_output INTEGER,
                        time_created INTEGER, time_updated INTEGER, time_archived INTEGER,
                        directory TEXT, path TEXT
                    );
                    CREATE TABLE session_message (
                        id TEXT PRIMARY KEY, session_id TEXT, data TEXT, time_created INTEGER
                    );
                    CREATE TABLE session_part (
                        message_id TEXT, session_id TEXT, ordinal INTEGER,
                        type TEXT, data TEXT, time_created INTEGER
                    );",
                )
                .expect("schema");
            connection
                .execute(
                    "INSERT INTO session_v2 VALUES
                        ('ses_2', NULL, 'build', '{\"id\":\"glm-5.3\",\"providerID\":\"evren\"}',
                         0, 0, ?1, ?1, NULL, ?2, NULL)",
                    rusqlite::params![at, root.to_string_lossy()],
                )
                .expect("session");
            connection
                .execute(
                    "INSERT INTO session_message VALUES ('msg_2', 'ses_2', ?1, ?2)",
                    rusqlite::params![message, at],
                )
                .expect("message");
            connection
                .execute(
                    "INSERT INTO session_part VALUES ('msg_2', 'ses_2', 0, 'tool', ?1, ?2)",
                    rusqlite::params![part, at],
                )
                .expect("part");
        }

        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: &root,
            home: temp.path(),
            now,
        };
        let mut cursor = PollCursor::default();
        let events = poll_database(&database, &context, &mut cursor).expect("polls");
        let changes: Vec<_> = events
            .iter()
            .filter_map(|event| match &event.kind {
                AdapterEventKind::ChangesObserved { files, operation } => {
                    Some((files.clone(), operation.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(changes.len(), 1, "one call, recorded once");
        assert_eq!(changes[0].0[0].path(), Path::new("math.js"));
        assert_eq!(changes[0].1.model.model(), Some("glm-5.3"));

        let again = poll_database(&database, &context, &mut cursor).expect("polls");
        assert!(!again
            .iter()
            .any(|event| matches!(event.kind, AdapterEventKind::ChangesObserved { .. })));
    }

    /// OpenCode writes a message row while its tool call is still running. A
    /// running call must not be consumed: it has no result yet, and consuming it
    /// advances the watermark past the finished call, so the change is lost for
    /// good. This is what happened in the live multi-tool session.
    #[test]
    fn a_running_tool_call_is_read_again_once_it_finishes() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project");
        let path = root.join("math.js");
        std::fs::write(&path, "export function add() {}\n").expect("file");
        let database = temp.path().join("opencode.db");
        let at = 4_000_000_000_000_i64;
        let now = Timestamp::from_millis(at + 5_000).expect("timestamp");
        {
            let connection = rusqlite::Connection::open(&database).expect("opens");
            connection
                .execute_batch(
                    "CREATE TABLE session_v2 (
                        id TEXT PRIMARY KEY, parent_id TEXT, agent TEXT, model TEXT,
                        tokens_input INTEGER, tokens_output INTEGER,
                        time_created INTEGER, time_updated INTEGER, time_archived INTEGER,
                        directory TEXT, path TEXT
                    );
                    CREATE TABLE session_part (
                        message_id TEXT, session_id TEXT, ordinal INTEGER,
                        type TEXT, data TEXT, time_created INTEGER
                    );",
                )
                .expect("schema");
            connection
                .execute(
                    "INSERT INTO session_v2 VALUES
                        ('ses_3', NULL, 'build', '{\"id\":\"glm-5.3\",\"providerID\":\"evren\"}',
                         0, 0, ?1, ?1, NULL, ?2, NULL)",
                    rusqlite::params![at, root.to_string_lossy()],
                )
                .expect("session");
        }
        let running = format!(
            r#"{{"type":"tool","id":"call_running","name":"edit",
                 "state":{{"status":"running","input":{{"path":"{path}"}}}}}}"#,
            path = path.to_string_lossy()
        );
        let finished = format!(
            r#"{{"type":"tool","id":"call_running","name":"edit",
                 "state":{{"status":"completed","input":{{"path":"{path}"}}}}}}"#,
            path = path.to_string_lossy()
        );
        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: &root,
            home: temp.path(),
            now,
        };
        let mut cursor = PollCursor::default();
        cursor.set_counter("opencode.watermark", at);

        {
            let connection = rusqlite::Connection::open(&database).expect("opens");
            connection
                .execute(
                    "INSERT INTO session_part VALUES ('msg_3', 'ses_3', 0, 'tool', ?1, ?2)",
                    rusqlite::params![running, at + 1_000],
                )
                .expect("part");
        }
        let first = poll_database(&database, &context, &mut cursor).expect("polls");
        assert!(
            !first
                .iter()
                .any(|event| matches!(event.kind, AdapterEventKind::ChangesObserved { .. })),
            "a running call is not a change yet"
        );

        {
            let connection = rusqlite::Connection::open(&database).expect("opens");
            connection
                .execute(
                    "UPDATE session_part SET data = ?1, time_created = ?2 WHERE message_id = 'msg_3'",
                    rusqlite::params![finished, at + 2_000],
                )
                .expect("finish part");
        }
        std::fs::write(
            &path,
            "export function add() {}\nexport function sub() {}\n",
        )
        .expect("file");
        let second = poll_database(&database, &context, &mut cursor).expect("polls");
        let changes: Vec<_> = second
            .iter()
            .filter_map(|event| match &event.kind {
                AdapterEventKind::ChangesObserved { files, .. } => Some(files.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            changes.len(),
            1,
            "the finished call is recorded exactly once"
        );
        assert_eq!(changes[0][0].path(), Path::new("math.js"));
    }
}
