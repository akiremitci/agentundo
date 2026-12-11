// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: cursor_ai.rs
// Author: Ahmet Kiremitci
// Description: Read-only Cursor adapter over agent transcripts and AI code tracking

//! Cursor adapter.
//!
//! Cursor is the most limited of the bundled tools. It writes:
//!
//! - `~/.cursor/projects/<slug>/agent-transcripts/<conversation>/*.jsonl`, one
//!   record per assistant turn with `tool_use` parts,
//! - `~/.cursor/ai-tracking/ai-code-tracking.db`, which maps a file hash and a
//!   conversation to a model name.
//!
//! Agent transcripts have no timestamps and no token counts, so the adapter uses
//! the file modification time and never claims usage or run state. A file tool
//! part is the only change evidence; process activity is not inferred.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use agentundo_core::integration::{
    AdapterCapability, AdapterEvent, AdapterEventKind, AgentIdentity, AgentKind,
    IntegrationMechanism, ModelContext, ObservedFile, OperationObservation, SessionRef,
    ToolDescriptor, ToolEventContext,
};
use agentundo_core::Timestamp;

use crate::discovery::{cursor_projects_root, cursor_tracking_database};
use crate::{
    descriptor, relative_to_root, AdapterError, CapabilityPairs, PollContext, PollCursor,
    ToolAdapter, ToolDetection, CURSOR_KEY,
};

/// Cursor adapter implementation.
pub struct CursorAdapter;

impl ToolAdapter for CursorAdapter {
    fn key(&self) -> &'static str {
        CURSOR_KEY
    }

    fn descriptor(&self) -> ToolDescriptor {
        const CAPABILITIES: CapabilityPairs = &[
            (
                AdapterCapability::ToolDetection,
                IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::AgentDetection,
                IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::SubagentDetection,
                IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::ModelDetection,
                IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::SessionDetection,
                IntegrationMechanism::StateFile,
            ),
            (
                AdapterCapability::FileChanges,
                IntegrationMechanism::StateFile,
            ),
        ];
        descriptor(CURSOR_KEY, "Cursor", CAPABILITIES)
    }

    fn detect(&self, home: &Path) -> ToolDetection {
        crate::discovery::detect_cursor(home)
    }

    fn poll(
        &self,
        context: &PollContext<'_>,
        cursor: &mut PollCursor,
    ) -> Result<Vec<AdapterEvent>, AdapterError> {
        let home = context.home;
        let slug = project_slug(context.root);
        let project_root = cursor_projects_root(home).join(&slug);
        if !project_root.is_dir() {
            return Err(AdapterError::unavailable(format!(
                "no Cursor transcripts were found for the project slug '{slug}'"
            )));
        }
        let database = cursor_tracking_database(home);
        let models = read_models(&database);

        let transcripts = project_root.join("agent-transcripts");
        let files = crate::collect_files(&transcripts, "", "jsonl", 500);
        let mut events = Vec::new();
        for file in files {
            poll_file(&file, &models, context, cursor, &mut events)?;
        }
        Ok(events)
    }
}

/// Polls one Cursor transcript. Exposed for fixture tests.
pub fn poll_file(
    path: &Path,
    models: &HashMap<String, String>,
    context: &PollContext<'_>,
    cursor: &mut PollCursor,
    events: &mut Vec<AdapterEvent>,
) -> Result<(), AdapterError> {
    let metadata = fs::metadata(path).map_err(|error| AdapterError::Io {
        path: path.to_path_buf(),
        source: error,
    })?;
    let length = metadata.len();
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .and_then(|millis| Timestamp::from_millis(millis).ok())
        .unwrap_or(context.now);
    let key = format!("cursor.offset.{}", path.display());
    let conversation = conversation_id(path);
    let mut file = File::open(path).map_err(|error| AdapterError::Io {
        path: path.to_path_buf(),
        source: error,
    })?;

    let offset = match cursor.offsets.get(&key).copied() {
        Some(offset) if offset <= length => offset,
        _ => {
            let mut line = String::new();
            BufReader::new(file.try_clone().map_err(|error| AdapterError::Io {
                path: path.to_path_buf(),
                source: error,
            })?)
            .read_line(&mut line)
            .map_err(|error| AdapterError::Io {
                path: path.to_path_buf(),
                source: error,
            })?;
            cursor.offsets.insert(key, length);
            if let Some(conversation) = &conversation {
                emit_session_started(context, cursor, conversation, path, events);
            }
            return Ok(());
        }
    };

    if offset >= length {
        return Ok(());
    }
    let mut buffer = Vec::new();
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_to_end(&mut buffer))
        .map_err(|error| AdapterError::Io {
            path: path.to_path_buf(),
            source: error,
        })?;
    let text = String::from_utf8_lossy(&buffer);
    let (text, consumed) = crate::take_complete_lines(text.as_bytes());
    cursor.offsets.insert(key, offset + consumed);

    let Some(conversation) = conversation else {
        return Ok(());
    };
    let session = SessionRef::new(&conversation).map_err(|error| {
        AdapterError::unavailable(format!("invalid Cursor conversation: {error}"))
    })?;
    if cursor
        .mark(&format!("cursor.session.{conversation}"))
        .is_none()
    {
        emit_session_started(context, cursor, &conversation, path, events);
    }
    let model = models.get(&conversation).cloned();
    let model_context = model
        .as_deref()
        .and_then(|model| ModelContext::unknown().with_model(model).ok())
        .unwrap_or_default();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(content) = value
            .get("message")
            .and_then(|message| message.get("content"))
            .and_then(|content| content.as_array())
        else {
            continue;
        };
        for part in content {
            if part.get("type").and_then(|kind| kind.as_str()) != Some("tool_use") {
                continue;
            }
            let name = part
                .get("name")
                .and_then(|name| name.as_str())
                .unwrap_or("");
            if !matches!(name, "StrReplace" | "Write" | "Delete") {
                continue;
            }
            let input = part.get("input").unwrap_or(&serde_json::Value::Null);
            let Some(path_value) = ["path", "file_path", "target_file"]
                .iter()
                .find_map(|key| input.get(*key).and_then(|value| value.as_str()))
            else {
                continue;
            };
            let Some(relative) = relative_to_root(path_value, context.root) else {
                continue;
            };
            let Ok(observed) = ObservedFile::new(&relative) else {
                continue;
            };
            let sequence_key = format!("cursor.seq.{}", path.display());
            let sequence = cursor.counter(&sequence_key) + 1;
            cursor.set_counter(sequence_key, sequence);
            let dedup = format!(
                "cursor:{conversation}:{}:{sequence}",
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("transcript")
            );
            events.push(event(
                context,
                &session,
                modified,
                AdapterEventKind::ChangesObserved {
                    operation: OperationObservation {
                        kind: agentundo_core::integration::OperationKind::Agent,
                        instruction: None,
                        external_ref: part.get("id").and_then(|id| id.as_str()).map(str::to_owned),
                        dedup_key: Some(dedup),
                        model: model_context.clone(),
                        window: None,
                    },
                    files: vec![observed],
                },
            ));
        }
    }
    Ok(())
}

/// Cursor's on-disk project slug for an absolute project root.
pub fn project_slug(root: &Path) -> String {
    let mut components = Vec::new();
    for component in root.components() {
        if let std::path::Component::Normal(name) = component {
            components.push(name.to_string_lossy().to_string());
        }
    }
    components.join("-")
}

fn conversation_id(path: &Path) -> Option<String> {
    let mut current = path.parent();
    while let Some(directory) = current {
        if directory.file_name().and_then(|name| name.to_str()) == Some("agent-transcripts") {
            return None;
        }
        if let Some(name) = directory.file_name().and_then(|name| name.to_str()) {
            if name != "subagents" {
                return Some(name.to_owned());
            }
        }
        current = directory.parent();
    }
    None
}

fn emit_session_started(
    context: &PollContext<'_>,
    cursor: &mut PollCursor,
    conversation: &str,
    path: &Path,
    events: &mut Vec<AdapterEvent>,
) {
    let Ok(session) = SessionRef::new(conversation) else {
        return;
    };
    cursor.set_mark(format!("cursor.session.{conversation}"), conversation);
    let kind = if path
        .components()
        .any(|component| component.as_os_str() == "subagents")
    {
        AgentKind::Subagent
    } else {
        AgentKind::Main
    };
    let name = if kind == AgentKind::Subagent {
        "cursor-subagent"
    } else {
        "cursor"
    };
    let agent = AgentIdentity::new(name, kind).ok();
    events.push(event(
        context,
        &session,
        context.now,
        AdapterEventKind::SessionStarted {
            agent,
            task_ref: None,
            parent: None,
        },
    ));
}

/// Reads the newest model per conversation from Cursor's tracking database.
///
/// The database is optional: without it the adapter still reports file changes,
/// it simply does not claim a model.
pub fn read_models(database: &Path) -> HashMap<String, String> {
    let mut models = HashMap::new();
    if !database.is_file() {
        return models;
    }
    let Ok(connection) = crate::open_read_only(database) else {
        return models;
    };
    let Ok(mut statement) = connection.prepare(
        "SELECT conversationId, model FROM ai_code_hashes
         WHERE conversationId IS NOT NULL AND model IS NOT NULL
         ORDER BY timestamp ASC",
    ) else {
        return models;
    };
    let Ok(rows) = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) else {
        return models;
    };
    for row in rows.flatten() {
        models.insert(row.0, row.1);
    }
    models
}

fn event(
    context: &PollContext<'_>,
    session: &SessionRef,
    at: Timestamp,
    kind: AdapterEventKind,
) -> AdapterEvent {
    AdapterEvent::new(
        ToolEventContext {
            tool: agentundo_core::integration::ToolKey::new(CURSOR_KEY).expect("constant tool key"),
            instance: None,
            attribution: agentundo_core::integration::Attribution::new(
                "cursor.transcript",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_slug_matches_cursor_naming() {
        assert_eq!(
            project_slug(Path::new("/Users/a/Projects/AgentUndo")),
            "Users-a-Projects-AgentUndo"
        );
    }

    #[test]
    fn a_missing_database_yields_no_models() {
        let temp = tempfile::tempdir().expect("temp");
        assert!(read_models(&temp.path().join("missing.db")).is_empty());
    }

    #[test]
    fn an_appended_transcript_tool_use_is_read() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        let transcript = temp
            .path()
            .join("projects")
            .join(project_slug(&root))
            .join("agent-transcripts/conv-1/conv-1.jsonl");
        std::fs::create_dir_all(transcript.parent().expect("parent")).expect("dirs");
        std::fs::write(
            &transcript,
            "{\"role\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"hi\"}]}}\n",
        )
        .expect("writes");

        let now = Timestamp::from_millis(2_000_000_000_000).expect("timestamp");
        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: &root,
            home: temp.path(),
            now,
        };
        let mut cursor = PollCursor::default();
        let models = HashMap::new();
        let mut first = Vec::new();
        poll_file(&transcript, &models, &context, &mut cursor, &mut first).expect("baselines");

        let line = "{\"role\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\",\"name\":\"StrReplace\",\"input\":{\"path\":\"src/a.rs\"}}]}}\n";
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .expect("opens")
            .write_all(line.as_bytes())
            .expect("appends");

        let mut second = Vec::new();
        poll_file(&transcript, &models, &context, &mut cursor, &mut second).expect("polls");
        assert!(second.iter().any(|event| matches!(
            &event.kind,
            AdapterEventKind::ChangesObserved { files, .. }
                if files.iter().any(|file| file.path() == Path::new("src/a.rs"))
        )));
    }
}
