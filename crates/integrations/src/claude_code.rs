// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: claude_code.rs
// Author: Ahmet Kiremitci
// Description: Read-only Claude Code adapter over project JSONL session logs

//! Claude Code adapter.
//!
//! Claude Code writes one JSON line per turn under
//! `~/.claude/projects/<project-slug>/<session>.jsonl`. The adapter reads the
//! documented fields:
//!
//! - `cwd`, `sessionId`, `version` identify the project and session.
//! - `message.model` gives the model and `message.usage` the tokens.
//! - `message.content[]` entries of type `tool_use` named `Edit`, `Write`,
//!   `MultiEdit` or `NotebookEdit` give `file_path`.
//! - `isSidechain` marks a sub-agent run.
//!
//! Provider is not stored separately, so provider detection is not claimed.
//! Session end is not written either, so the adapter does not pretend to know
//! when a session finished.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use agentundo_core::integration::{
    AdapterCapability, AdapterEvent, AdapterEventKind, AgentIdentity, AgentKind,
    IntegrationMechanism, ModelContext, ObservedFile, OperationObservation, SessionRef,
    ToolDescriptor, ToolEventContext, UsageReport,
};
use agentundo_core::Timestamp;

use crate::discovery::claude_projects_root;
use crate::{
    descriptor, relative_to_root, AdapterError, CapabilityPairs, PollContext, PollCursor,
    ToolAdapter, ToolDetection, CLAUDE_CODE_KEY,
};

/// Claude Code adapter implementation.
pub struct ClaudeCodeAdapter;

impl ToolAdapter for ClaudeCodeAdapter {
    fn key(&self) -> &'static str {
        CLAUDE_CODE_KEY
    }

    fn descriptor(&self) -> ToolDescriptor {
        const CAPABILITIES: CapabilityPairs = &[
            (
                AdapterCapability::ToolDetection,
                IntegrationMechanism::LogFile,
            ),
            (
                AdapterCapability::AgentDetection,
                IntegrationMechanism::LogFile,
            ),
            (
                AdapterCapability::SubagentDetection,
                IntegrationMechanism::LogFile,
            ),
            (
                AdapterCapability::ModelDetection,
                IntegrationMechanism::LogFile,
            ),
            (
                AdapterCapability::SessionDetection,
                IntegrationMechanism::LogFile,
            ),
            (
                AdapterCapability::FileChanges,
                IntegrationMechanism::LogFile,
            ),
            (
                AdapterCapability::ModelChanges,
                IntegrationMechanism::LogFile,
            ),
            (
                AdapterCapability::AgentChanges,
                IntegrationMechanism::LogFile,
            ),
            (AdapterCapability::TokenUsage, IntegrationMechanism::LogFile),
        ];
        descriptor(CLAUDE_CODE_KEY, "Claude Code", CAPABILITIES)
    }

    fn detect(&self, home: &Path) -> ToolDetection {
        crate::discovery::detect_claude_code(home)
    }

    fn poll(
        &self,
        context: &PollContext<'_>,
        cursor: &mut PollCursor,
    ) -> Result<Vec<AdapterEvent>, AdapterError> {
        let home = context.home;
        let root = claude_projects_root(home);
        if !root.is_dir() {
            return Err(AdapterError::unavailable(
                "no ~/.claude/projects directory was found",
            ));
        }
        let files = crate::collect_files(&root, "", "jsonl", 500);
        let mut events = Vec::new();
        for file in files {
            poll_file(&file, context, cursor, &mut events)?;
        }
        Ok(events)
    }
}

/// How many leading records are scanned to find the working directory of a
/// transcript that is seen for the first time.
const FIRST_SIGHT_METADATA_LINES: usize = 200;

/// Polls one Claude Code session file. Exposed for fixture tests.
pub fn poll_file(
    path: &Path,
    context: &PollContext<'_>,
    cursor: &mut PollCursor,
    events: &mut Vec<AdapterEvent>,
) -> Result<(), AdapterError> {
    let root_string = context.root.to_string_lossy().to_string();
    let metadata = fs::metadata(path).map_err(|error| AdapterError::Io {
        path: path.to_path_buf(),
        source: error,
    })?;
    let length = metadata.len();
    let key = format!("claude.offset.{}", path.display());
    let mut file = File::open(path).map_err(|error| AdapterError::Io {
        path: path.to_path_buf(),
        source: error,
    })?;

    let offset = match cursor.offsets.get(&key).copied() {
        Some(offset) if offset <= length => offset,
        _ => {
            // First sight: establish which session the file belongs to, then
            // start at the end so months of history are not replayed as if they
            // happened while monitoring.
            //
            // The first record is not always the one that carries the working
            // directory: Claude Code writes bookkeeping records (`queue-operation`
            // and similar) before the first message. Looking only at the first
            // line left such a transcript permanently unattributed, because the
            // offset moved to the end and later polls never saw its metadata.
            let mut reader =
                BufReader::new(file.try_clone().map_err(|error| AdapterError::Io {
                    path: path.to_path_buf(),
                    source: error,
                })?);
            for _ in 0..FIRST_SIGHT_METADATA_LINES {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(error) => {
                        return Err(AdapterError::Io {
                            path: path.to_path_buf(),
                            source: error,
                        })
                    }
                }
                let Some(meta) = parse_line(line.trim()) else {
                    continue;
                };
                let Some(cwd) = meta.cwd.as_deref() else {
                    continue;
                };
                if working_directory_matches(cwd, &root_string) {
                    emit_session_started(context, cursor, path, &meta, events);
                }
                // The first record with a working directory decides the
                // project; a later one belongs to a resumed or forked run.
                break;
            }
            cursor.offsets.insert(key, length);
            return Ok(());
        }
    };

    if offset < length {
        let mut buffer = Vec::new();
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.read_to_end(&mut buffer))
            .map_err(|error| AdapterError::Io {
                path: path.to_path_buf(),
                source: error,
            })?;
        let (text, consumed) = crate::take_complete_lines(&buffer);
        cursor.offsets.insert(key, offset + consumed);
        for line in text.lines() {
            let Some(line) = parse_line(line.trim()) else {
                continue;
            };
            if line
                .cwd
                .as_deref()
                .is_some_and(|cwd| !working_directory_matches(cwd, &root_string))
            {
                continue;
            }
            let Some(session) = session_ref(path, cursor, &line) else {
                continue;
            };
            let at = line
                .timestamp
                .as_deref()
                .and_then(crate::parse_iso8601_millis)
                .and_then(|millis| Timestamp::from_millis(millis).ok())
                .unwrap_or(context.now);

            let model = line
                .model
                .as_deref()
                .filter(|model| !model.is_empty() && *model != "<synthetic>");
            if let Some(model) = model {
                let key = format!("claude.model.{}", session.as_str());
                if cursor.mark(&key) != Some(model) {
                    cursor.set_mark(key, model);
                    events.push(event(
                        context,
                        &session,
                        at,
                        AdapterEventKind::ModelChanged(
                            ModelContext::unknown()
                                .with_model(model)
                                .unwrap_or_else(|_| ModelContext::unknown()),
                        ),
                    ));
                }
            }

            if line.sidechain {
                let key = format!("claude.agent.{}", session.as_str());
                if cursor.mark(&key) != Some("subagent") {
                    cursor.set_mark(key, "subagent");
                    if let Ok(identity) = AgentIdentity::new("claude-subagent", AgentKind::Subagent)
                    {
                        events.push(event(
                            context,
                            &session,
                            at,
                            AdapterEventKind::AgentChanged(identity),
                        ));
                    }
                }
            }

            if line.input_tokens > 0 || line.output_tokens > 0 {
                events.push(event(
                    context,
                    &session,
                    at,
                    AdapterEventKind::UsageReported(UsageReport::new(
                        line.input_tokens,
                        line.output_tokens,
                    )),
                ));
            }

            for tool in &line.tools {
                let Some(relative) = relative_to_root(&tool.file_path, context.root) else {
                    continue;
                };
                let Ok(observed) = ObservedFile::new(&relative) else {
                    continue;
                };
                let dedup = format!(
                    "claude:{}:{}",
                    line.uuid
                        .clone()
                        .unwrap_or_else(|| path.display().to_string()),
                    tool.tool_id.clone().unwrap_or_else(|| tool.name.clone())
                );
                events.push(event(
                    context,
                    &session,
                    at,
                    AdapterEventKind::ChangesObserved {
                        operation: OperationObservation {
                            kind: agentundo_core::integration::OperationKind::Agent,
                            instruction: None,
                            external_ref: tool.tool_id.clone(),
                            dedup_key: Some(dedup),
                            model: model
                                .map(|model| {
                                    ModelContext::unknown()
                                        .with_model(model)
                                        .unwrap_or_else(|_| ModelContext::unknown())
                                })
                                .unwrap_or_default(),
                            window: None,
                        },
                        files: vec![observed],
                    },
                ));
            }
        }
    }
    Ok(())
}

struct ParsedLine {
    session_id: Option<String>,
    cwd: Option<String>,
    timestamp: Option<String>,
    uuid: Option<String>,
    model: Option<String>,
    sidechain: bool,
    input_tokens: u64,
    output_tokens: u64,
    tools: Vec<ReportedTool>,
}

struct ReportedTool {
    name: String,
    tool_id: Option<String>,
    file_path: String,
}

fn parse_line(line: &str) -> Option<ParsedLine> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let message = value.get("message");
    let mut tools = Vec::new();
    if let Some(content) = message
        .and_then(|message| message.get("content"))
        .and_then(|content| content.as_array())
    {
        for part in content {
            if part.get("type").and_then(|kind| kind.as_str()) != Some("tool_use") {
                continue;
            }
            let name = part
                .get("name")
                .and_then(|name| name.as_str())
                .unwrap_or("")
                .to_owned();
            if !matches!(
                name.as_str(),
                "Edit" | "Write" | "MultiEdit" | "NotebookEdit"
            ) {
                continue;
            }
            let Some(file_path) = part
                .get("input")
                .and_then(|input| input.get("file_path"))
                .and_then(|path| path.as_str())
            else {
                continue;
            };
            tools.push(ReportedTool {
                name,
                tool_id: part.get("id").and_then(|id| id.as_str()).map(str::to_owned),
                file_path: file_path.to_owned(),
            });
        }
    }

    let usage = message.and_then(|message| message.get("usage"));
    Some(ParsedLine {
        session_id: value
            .get("sessionId")
            .and_then(|id| id.as_str())
            .map(str::to_owned),
        cwd: value
            .get("cwd")
            .and_then(|cwd| cwd.as_str())
            .map(str::to_owned),
        timestamp: value
            .get("timestamp")
            .and_then(|timestamp| timestamp.as_str())
            .map(str::to_owned),
        uuid: value
            .get("uuid")
            .and_then(|uuid| uuid.as_str())
            .map(str::to_owned),
        model: message
            .and_then(|message| message.get("model"))
            .and_then(|model| model.as_str())
            .map(str::to_owned),
        sidechain: value
            .get("isSidechain")
            .and_then(|sidechain| sidechain.as_bool())
            .unwrap_or(false),
        input_tokens: usage
            .and_then(|usage| usage.get("input_tokens"))
            .and_then(|value| value.as_u64())
            .unwrap_or(0),
        output_tokens: usage
            .and_then(|usage| usage.get("output_tokens"))
            .and_then(|value| value.as_u64())
            .unwrap_or(0),
        tools,
    })
}

fn working_directory_matches(cwd: &str, root: &str) -> bool {
    cwd == root || cwd.starts_with(&format!("{root}/"))
}

fn emit_session_started(
    context: &PollContext<'_>,
    cursor: &mut PollCursor,
    path: &Path,
    line: &ParsedLine,
    events: &mut Vec<AdapterEvent>,
) {
    let Some(id) = &line.session_id else {
        return;
    };
    cursor.set_mark(
        format!("claude.file-session.{}", path.display()),
        id.clone(),
    );
    let state_key = format!("claude.session.{id}");
    if cursor.mark(&state_key).is_some() {
        return;
    }
    let Ok(session) = SessionRef::new(id) else {
        return;
    };
    let agent = AgentIdentity::new("claude", AgentKind::Main).ok();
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
    cursor.set_mark(state_key, id.clone());
}

fn session_ref(path: &Path, cursor: &mut PollCursor, line: &ParsedLine) -> Option<SessionRef> {
    if let Some(id) = &line.session_id {
        cursor.set_mark(
            format!("claude.file-session.{}", path.display()),
            id.clone(),
        );
        return SessionRef::new(id).ok();
    }
    cursor
        .mark(&format!("claude.file-session.{}", path.display()))
        .and_then(|id| SessionRef::new(id).ok())
}

fn event(
    context: &PollContext<'_>,
    session: &SessionRef,
    at: Timestamp,
    kind: AdapterEventKind,
) -> AdapterEvent {
    AdapterEvent::new(
        ToolEventContext {
            tool: agentundo_core::integration::ToolKey::new(CLAUDE_CODE_KEY)
                .expect("constant tool key"),
            instance: None,
            attribution: agentundo_core::integration::Attribution::new(
                "claude.session-log",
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
    fn an_edit_tool_use_is_parsed() {
        let line = r#"{"type":"assistant","uuid":"u1","sessionId":"s1","cwd":"/work/project","message":{"model":"claude-4","content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"/work/project/src/a.rs"}}],"usage":{"input_tokens":10,"output_tokens":4}}}"#;
        let parsed = parse_line(line).expect("parses");
        assert_eq!(parsed.model.as_deref(), Some("claude-4"));
        assert_eq!(parsed.tools.len(), 1);
        assert_eq!(parsed.tools[0].file_path, "/work/project/src/a.rs");
        assert_eq!(parsed.input_tokens, 10);
    }

    #[test]
    fn a_read_tool_use_is_not_a_change() {
        let line = r#"{"type":"assistant","sessionId":"s1","message":{"content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"src/a.rs"}}]}}"#;
        assert!(parse_line(line).expect("parses").tools.is_empty());
    }

    /// A real Claude Code transcript starts with bookkeeping records that carry
    /// no working directory. The session must still be attributed, otherwise the
    /// whole file stays unknown because the first poll moves to the end.
    #[test]
    fn a_transcript_whose_first_record_has_no_cwd_is_still_attributed() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project");
        let file = temp.path().join("session.jsonl");
        let user = serde_json::json!({
            "type": "user",
            "sessionId": "s1",
            "cwd": root.to_string_lossy(),
        });
        std::fs::write(
            &file,
            format!(
                "{{\"type\":\"queue-operation\",\"operation\":\"enqueue\",\"timestamp\":\"2026-10-16T16:20:40.631Z\"}}\n{user}\n"
            ),
        )
        .expect("writes");

        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: &root,
            home: temp.path(),
            now: Timestamp::from_millis(2_000_000_000_000).expect("timestamp"),
        };
        let mut cursor = PollCursor::default();
        let mut events = Vec::new();
        poll_file(&file, &context, &mut cursor, &mut events).expect("baselines");

        let started = events
            .iter()
            .find(|event| matches!(event.kind, AdapterEventKind::SessionStarted { .. }))
            .expect("the session is attributed even though the first record has no cwd");
        assert_eq!(started.session.as_str(), "s1");
    }

    #[test]
    fn an_appended_edit_is_read_once_the_file_is_known() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project");
        let file = temp.path().join("session.jsonl");
        let user = serde_json::json!({
            "type": "user",
            "sessionId": "s1",
            "cwd": root.to_string_lossy(),
        });
        std::fs::write(&file, format!("{user}\n")).expect("writes");

        let now = Timestamp::from_millis(2_000_000_000_000).expect("timestamp");
        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: &root,
            home: temp.path(),
            now,
        };
        let mut cursor = PollCursor::default();
        let mut first = Vec::new();
        poll_file(&file, &context, &mut cursor, &mut first).expect("baselines");
        assert!(first
            .iter()
            .all(|event| !matches!(event.kind, AdapterEventKind::ChangesObserved { .. })));

        let line = serde_json::json!({
            "type": "assistant",
            "uuid": "u1",
            "sessionId": "s1",
            "cwd": root.to_string_lossy(),
            "timestamp": "2026-11-25T22:10:22.972Z",
            "message": {
                "model": "claude-4",
                "content": [{
                    "type": "tool_use",
                    "id": "t1",
                    "name": "Edit",
                    "input": {"file_path": root.join("src/a.rs").to_string_lossy()},
                }],
                "usage": {"input_tokens": 3, "output_tokens": 2},
            },
        });
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .expect("opens")
            .write_all(format!("{line}\n").as_bytes())
            .expect("appends");

        let mut second = Vec::new();
        poll_file(&file, &context, &mut cursor, &mut second).expect("polls");
        assert!(second.iter().any(|event| matches!(
            &event.kind,
            AdapterEventKind::ChangesObserved { files, .. }
                if files.iter().any(|file| file.path() == Path::new("src/a.rs"))
        )));
        assert!(second.iter().any(|event| matches!(
            event.kind,
            AdapterEventKind::UsageReported(usage) if usage.input_tokens == 3
        )));
    }
}
