// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: codex.rs
// Author: Ahmet Kiremitci
// Description: Read-only Codex adapter over rollout JSONL session logs

//! Codex adapter.
//!
//! Codex appends one JSON object per line to a rollout file under
//! `~/.codex/sessions`. The adapter tails those files and reads only documented
//! shapes:
//!
//! - `session_meta` gives the working directory, thread identity, parent thread
//!   and provider.
//! - `turn_context` and `thread_settings_applied` give the model.
//! - `task_started` / `task_complete` give the run state.
//! - `token_count` gives token usage.
//! - `apply_patch` calls wrapped in an `exec` call give the changed paths.
//!
//! A rollout file for another working directory is ignored, and a line that does
//! not match the shape is skipped rather than guessed.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use agentundo_core::integration::{
    AdapterCapability, AdapterEvent, AdapterEventKind, AgentIdentity, AgentKind,
    IntegrationMechanism, ModelContext, ObservedFile, OperationObservation, RunState, SessionRef,
    ToolDescriptor, ToolEventContext, UsageReport,
};
use agentundo_core::Timestamp;

use crate::discovery::codex_sessions_root;
use crate::{
    descriptor, relative_to_root, AdapterError, CapabilityPairs, PollContext, PollCursor,
    ToolAdapter, ToolDetection, CODEX_KEY,
};

/// Codex adapter implementation.
pub struct CodexAdapter;

impl ToolAdapter for CodexAdapter {
    fn key(&self) -> &'static str {
        CODEX_KEY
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
                AdapterCapability::ProviderDetection,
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
            (AdapterCapability::RunState, IntegrationMechanism::LogFile),
            (AdapterCapability::TokenUsage, IntegrationMechanism::LogFile),
        ];
        descriptor(CODEX_KEY, "OpenAI Codex", CAPABILITIES)
    }

    fn detect(&self, home: &Path) -> ToolDetection {
        crate::discovery::detect_codex(home)
    }

    fn poll(
        &self,
        context: &PollContext<'_>,
        cursor: &mut PollCursor,
    ) -> Result<Vec<AdapterEvent>, AdapterError> {
        let home = context.home;
        let root = codex_sessions_root(home);
        if !root.is_dir() {
            return Err(AdapterError::unavailable(
                "no Codex session directory was found",
            ));
        }
        let files = crate::collect_files(&root, "rollout-", "jsonl", 200);
        let mut events = Vec::new();
        for file in files {
            poll_file(&file, context, cursor, &mut events)?;
        }
        Ok(events)
    }
}

/// How recently a rollout file must have been written for its whole content to
/// be read on first sight.
const FIRST_SIGHT_REPLAY_WINDOW: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Polls one rollout file. Exposed for fixture tests.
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
    let key = format!("codex.offset.{}", path.display());

    let mut file = File::open(path).map_err(|error| AdapterError::Io {
        path: path.to_path_buf(),
        source: error,
    })?;

    let offset = match cursor.offsets.get(&key).copied() {
        Some(offset) if offset <= length => offset,
        _ => {
            // First sight of a file: read its metadata line so the session is
            // known. A session that is running now, or that ended moments ago, is
            // read from its first byte: with a five second poll interval a short
            // run can begin and end between two polls, and skipping it would lose
            // work the application claims to monitor. Older files start at the
            // end so months of history are not replayed as if they happened while
            // monitoring. Re-reading is safe: every observation carries a
            // deduplication key.
            let mut first = String::new();
            let mut reader = file.try_clone().map_err(|error| AdapterError::Io {
                path: path.to_path_buf(),
                source: error,
            })?;
            use std::io::BufRead;
            let mut buffered = std::io::BufReader::new(&mut reader);
            buffered
                .read_line(&mut first)
                .map_err(|error| AdapterError::Io {
                    path: path.to_path_buf(),
                    source: error,
                })?;
            let mut start = length;
            if let Some(meta) = parse_session_meta(first.trim()) {
                let monitored = working_directory_matches(&meta.cwd, &root_string);
                let fresh = metadata
                    .modified()
                    .ok()
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age <= FIRST_SIGHT_REPLAY_WINDOW);
                if monitored && fresh {
                    start = 0;
                } else if monitored {
                    emit_session_started(context, cursor, path, &meta, events);
                }
            }
            cursor.offsets.insert(key.clone(), start);
            if start == length {
                return Ok(());
            }
            start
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
        // Advance only past complete lines so a half-written record is read on
        // the next poll instead of being lost or parsed as a fragment.
        cursor.offsets.insert(key.clone(), offset + consumed);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let payload = value.get("payload").unwrap_or(&serde_json::Value::Null);
            let timestamp = value
                .get("timestamp")
                .and_then(|value| value.as_str())
                .and_then(crate::parse_iso8601_millis)
                .and_then(|millis| Timestamp::from_millis(millis).ok())
                .unwrap_or(context.now);

            match value.get("type").and_then(|kind| kind.as_str()) {
                Some("session_meta") => {
                    if let Some(meta) = parse_session_meta_value(payload) {
                        if working_directory_matches(&meta.cwd, &root_string) {
                            emit_session_started(context, cursor, path, &meta, events);
                        }
                    }
                }
                Some("turn_context") | Some("event_msg") => {
                    if let Some(model) = payload.get("model").and_then(|model| model.as_str()) {
                        emit_model(
                            context,
                            cursor,
                            path,
                            &root_string,
                            model,
                            None,
                            timestamp,
                            events,
                        );
                    }
                    if value.get("type").and_then(|kind| kind.as_str()) == Some("event_msg") {
                        match payload.get("type").and_then(|kind| kind.as_str()) {
                            Some("task_started") => emit_run_state(
                                context,
                                cursor,
                                path,
                                &root_string,
                                RunState::Working,
                                timestamp,
                                events,
                            ),
                            Some("task_complete") => emit_run_state(
                                context,
                                cursor,
                                path,
                                &root_string,
                                RunState::Completed,
                                timestamp,
                                events,
                            ),
                            Some("thread_settings_applied") => {
                                let settings = payload.get("thread_settings");
                                if let Some(model) = settings
                                    .and_then(|settings| settings.get("model"))
                                    .and_then(|model| model.as_str())
                                {
                                    let provider = settings
                                        .and_then(|settings| settings.get("model_provider_id"))
                                        .and_then(|provider| provider.as_str());
                                    emit_model(
                                        context,
                                        cursor,
                                        path,
                                        &root_string,
                                        model,
                                        provider,
                                        timestamp,
                                        events,
                                    );
                                }
                            }
                            Some("token_count") => {
                                if let Some(usage) = payload
                                    .get("info")
                                    .and_then(|info| info.get("last_token_usage"))
                                {
                                    let input = usage
                                        .get("input_tokens")
                                        .and_then(|value| value.as_u64())
                                        .unwrap_or(0);
                                    let output = usage
                                        .get("output_tokens")
                                        .and_then(|value| value.as_u64())
                                        .unwrap_or(0);
                                    if input > 0 || output > 0 {
                                        if let Some(session) = session_for(path, cursor) {
                                            events.push(event(
                                                context,
                                                &session,
                                                timestamp,
                                                AdapterEventKind::UsageReported(UsageReport::new(
                                                    input, output,
                                                )),
                                            ));
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Some("response_item") => {
                    let item_type = payload.get("type").and_then(|kind| kind.as_str());
                    if !matches!(item_type, Some("custom_tool_call") | Some("function_call")) {
                        continue;
                    }
                    let name = payload
                        .get("name")
                        .and_then(|name| name.as_str())
                        .unwrap_or("");
                    let input = payload
                        .get("input")
                        .or_else(|| payload.get("arguments"))
                        .and_then(|input| input.as_str())
                        .unwrap_or("");
                    let is_patch = name == "apply_patch"
                        || (name == "exec" && input.contains("*** Begin Patch"));
                    let patch = if is_patch {
                        Some(input.to_owned())
                    } else {
                        None
                    };
                    let Some(patch) = patch else {
                        continue;
                    };
                    let Some(session) = session_for(path, cursor) else {
                        continue;
                    };
                    let files: Vec<ObservedFile> = patch_paths(&patch, context.root)
                        .into_iter()
                        .filter_map(|path| ObservedFile::new(&path).ok())
                        .collect();
                    if files.is_empty() {
                        continue;
                    }
                    let dedup = payload
                        .get("call_id")
                        .or_else(|| payload.get("id"))
                        .and_then(|value| value.as_str())
                        .map(|value| format!("codex:{value}"))
                        .or_else(|| {
                            payload
                                .get("id")
                                .and_then(|value| value.as_str())
                                .map(|value| format!("codex:{value}"))
                        });
                    let model = cursor
                        .mark(&model_key(path))
                        .map(model_from_signature)
                        .unwrap_or_default();
                    events.push(event(
                        context,
                        &session,
                        timestamp,
                        AdapterEventKind::ChangesObserved {
                            operation: OperationObservation {
                                kind: agentundo_core::integration::OperationKind::Agent,
                                instruction: None,
                                external_ref: payload
                                    .get("id")
                                    .and_then(|value| value.as_str())
                                    .map(str::to_owned),
                                dedup_key: dedup,
                                model,
                                window: None,
                            },
                            files,
                        },
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn model_key(path: &Path) -> String {
    format!("codex.model.{}", path.display())
}

struct SessionMeta {
    id: String,
    parent_id: Option<String>,
    cwd: String,
    provider: Option<String>,
    version: Option<String>,
}

fn parse_session_meta(line: &str) -> Option<SessionMeta> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    if value.get("type").and_then(|kind| kind.as_str()) != Some("session_meta") {
        return None;
    }
    parse_session_meta_value(value.get("payload")?)
}

fn parse_session_meta_value(payload: &serde_json::Value) -> Option<SessionMeta> {
    Some(SessionMeta {
        id: payload
            .get("id")
            .or_else(|| payload.get("session_id"))
            .and_then(|value| value.as_str())?
            .to_owned(),
        parent_id: payload
            .get("parent_thread_id")
            .and_then(|value| value.as_str())
            .map(str::to_owned),
        cwd: payload
            .get("cwd")
            .and_then(|value| value.as_str())?
            .to_owned(),
        provider: payload
            .get("model_provider")
            .and_then(|value| value.as_str())
            .map(str::to_owned),
        version: payload
            .get("cli_version")
            .and_then(|value| value.as_str())
            .map(str::to_owned),
    })
}

fn working_directory_matches(cwd: &str, root: &str) -> bool {
    crate::directory_within(cwd, Path::new(root))
}

fn emit_session_started(
    context: &PollContext<'_>,
    cursor: &mut PollCursor,
    path: &Path,
    meta: &SessionMeta,
    events: &mut Vec<AdapterEvent>,
) {
    let Ok(session) = SessionRef::new(&meta.id) else {
        return;
    };
    cursor.set_mark(
        format!("codex.file-session.{}", path.display()),
        meta.id.clone(),
    );
    let state_key = format!("codex.session.{}", meta.id);
    if cursor.mark(&state_key).is_some() {
        return;
    }
    let (name, kind) = if meta.parent_id.is_some() {
        ("codex-subagent", AgentKind::Subagent)
    } else {
        ("codex", AgentKind::Main)
    };
    let agent = AgentIdentity::new(name, kind).ok();
    if let Some(provider) = &meta.provider {
        cursor.set_mark(format!("codex.provider.{}", meta.id), provider.clone());
    }
    if let Some(version) = &meta.version {
        cursor.set_mark(format!("codex.version.{}", meta.id), version.clone());
    }
    events.push(event(
        context,
        &session,
        context.now,
        AdapterEventKind::SessionStarted {
            agent,
            task_ref: None,
            parent: meta
                .parent_id
                .as_deref()
                .and_then(|parent| SessionRef::new(parent).ok()),
        },
    ));
    cursor.set_mark(state_key, meta.id.clone());
}

#[allow(clippy::too_many_arguments)]
fn emit_model(
    context: &PollContext<'_>,
    cursor: &mut PollCursor,
    path: &Path,
    root: &str,
    model: &str,
    provider: Option<&str>,
    at: Timestamp,
    events: &mut Vec<AdapterEvent>,
) {
    let _ = root;
    let Some(session) = session_for(path, cursor) else {
        return;
    };
    let key = model_key(path);
    let signature = format!("{}|{model}", provider.unwrap_or(""));
    if cursor.mark(&key) == Some(signature.as_str()) {
        return;
    }
    cursor.set_mark(key, signature);
    events.push(event(
        context,
        &session,
        at,
        AdapterEventKind::ModelChanged(model_context(provider, model)),
    ));
}

fn emit_run_state(
    context: &PollContext<'_>,
    cursor: &PollCursor,
    path: &Path,
    _root: &str,
    state: RunState,
    at: Timestamp,
    events: &mut Vec<AdapterEvent>,
) {
    let Some(session) = session_for(path, cursor) else {
        return;
    };
    events.push(event(
        context,
        &session,
        at,
        AdapterEventKind::RunStateChanged(state),
    ));
}

fn model_context(provider: Option<&str>, model: &str) -> ModelContext {
    let mut context = ModelContext::unknown();
    if let Some(provider) = provider {
        if let Ok(next) = context.clone().with_provider(provider) {
            context = next;
        }
    }
    context.with_model(model).unwrap_or_default()
}

fn model_from_signature(signature: &str) -> ModelContext {
    let (provider, model) = signature.split_once('|').unwrap_or(("", signature));
    model_context(
        if provider.is_empty() {
            None
        } else {
            Some(provider)
        },
        model,
    )
}

fn session_for(path: &Path, cursor: &PollCursor) -> Option<SessionRef> {
    // The session id is recorded when the file was first seen.
    let key = format!("codex.file-session.{}", path.display());
    cursor.mark(&key).and_then(|id| SessionRef::new(id).ok())
}

/// Extracts changed paths from an `apply_patch` payload.
///
/// Codex can send the patch in two shapes: the patch text itself, or a small
/// script that calls `tools.apply_patch` with the patch inside a JavaScript string
/// literal. In the second shape the newlines are written as `\n` escapes, so the
/// text is normalised before it is scanned. Only the scan copy is normalised;
/// nothing is executed.
pub fn patch_paths(patch: &str, root: &Path) -> Vec<PathBuf> {
    let normalized;
    let patch = if patch.contains("\\n") {
        normalized = patch.replace("\\n", "\n");
        normalized.as_str()
    } else {
        patch
    };
    let mut paths = Vec::new();
    for line in patch.lines() {
        let trimmed = line.trim();
        for marker in ["*** Update File: ", "*** Add File: ", "*** Delete File: "] {
            if let Some(path) = trimmed.strip_prefix(marker) {
                if let Some(relative) = relative_to_root(path, root) {
                    paths.push(relative);
                }
            }
        }
    }
    paths
}

fn event(
    context: &PollContext<'_>,
    session: &SessionRef,
    at: Timestamp,
    kind: AdapterEventKind,
) -> AdapterEvent {
    AdapterEvent::new(
        ToolEventContext {
            tool: agentundo_core::integration::ToolKey::new(CODEX_KEY).expect("constant tool key"),
            instance: None,
            attribution: agentundo_core::integration::Attribution::new(
                "codex.rollout",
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
    fn patch_paths_are_project_relative() {
        let root = crate::host_absolute("work/project");
        let outside = crate::host_absolute("etc/passwd");
        let patch = format!(
            "*** Begin Patch\n\
             *** Update File: {}/src/a.rs\n\
             *** Add File: {}/src/b.rs\n\
             *** Delete File: {}\n\
             *** End Patch",
            root.display(),
            root.display(),
            outside.display()
        );
        assert_eq!(
            patch_paths(&patch, &root),
            vec![PathBuf::from("src/a.rs"), PathBuf::from("src/b.rs")]
        );
    }

    #[test]
    fn session_meta_requires_a_working_directory() {
        assert!(parse_session_meta(
            r#"{"type":"session_meta","payload":{"id":"s1","cwd":"/work/project"}}"#
        )
        .is_some());
        assert!(parse_session_meta(r#"{"type":"session_meta","payload":{"id":"s1"}}"#).is_none());
        assert!(parse_session_meta("not json").is_none());
    }

    #[test]
    fn only_the_project_directory_matches() {
        assert!(working_directory_matches("/work/project", "/work/project"));
        assert!(working_directory_matches(
            "/work/project/src",
            "/work/project"
        ));
        assert!(!working_directory_matches(
            "/work/project-two",
            "/work/project"
        ));
    }

    #[test]
    fn an_appended_patch_is_read_incrementally() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project");
        let file = temp.path().join("rollout-1.jsonl");
        let session = serde_json::json!({
            "type": "session_meta",
            "payload": {"id": "s1", "cwd": root.to_string_lossy(), "cli_version": "1.0"},
        });
        std::fs::write(&file, format!("{session}\n")).expect("writes");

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

        let patch = format!(
            "*** Begin Patch\n*** Update File: {}\n*** End Patch",
            root.join("src/a.rs").display()
        );
        let line = serde_json::json!({
            "timestamp": "2026-11-25T22:10:22.972Z",
            "type": "response_item",
            "payload": {
                "type": "custom_tool_call",
                "name": "apply_patch",
                "call_id": "call_1",
                "input": patch,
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
        let change = second
            .iter()
            .find(|event| matches!(event.kind, AdapterEventKind::ChangesObserved { .. }))
            .expect("change event");
        assert!(
            matches!(&change.kind, AdapterEventKind::ChangesObserved { files, .. }
            if files.iter().any(|file| file.path() == Path::new("src/a.rs")))
        );
    }

    /// A tool can report the same directory under a different spelling. On macOS
    /// `/tmp/x` and `/private/tmp/x` are one directory, so a plain string prefix
    /// made the adapter ignore a real session.
    ///
    /// Unix only: creating the symlink and the `/private` spelling are POSIX
    /// behaviours; Windows has no equivalent path aliasing to verify here.
    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_spelling_of_the_root_still_matches() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project");
        let linked = temp.path().join("link");
        std::os::unix::fs::symlink(&root, &linked).expect("symlink");
        assert!(crate::directory_within(
            linked.to_string_lossy().as_ref(),
            &root
        ));
        assert!(crate::directory_within(
            root.join("src").to_string_lossy().as_ref(),
            &root
        ));
        assert!(!crate::directory_within(
            temp.path().join("other").to_string_lossy().as_ref(),
            &root
        ));
        // A reported path through the link resolves back into the project.
        let file = root.join("math.js");
        std::fs::write(&file, b"x").expect("file");
        let reported = linked.join("math.js");
        assert_eq!(
            crate::relative_to_root(reported.to_string_lossy().as_ref(), &root),
            Some(PathBuf::from("math.js"))
        );
        assert_eq!(
            crate::relative_to_root("/etc/passwd", &root),
            None,
            "a path outside the project stays refused"
        );
    }

    /// A short run can start and finish between two polls. Reading the file from
    /// its end on first sight would drop the whole run, so a file written within
    /// the replay window is read from the start instead.
    #[test]
    fn a_short_run_first_seen_when_it_ended_is_still_read() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir_all(root.join("src")).expect("project");
        std::fs::write(root.join("src/lib.rs"), b"fn main() {}\n").expect("file");
        let sessions = temp.path().join(".codex/sessions/2026/11/28");
        std::fs::create_dir_all(&sessions).expect("sessions");
        let file = sessions.join("rollout-short.jsonl");
        let patch = serde_json::json!({
            "type": "response_item",
            "payload": {
                "type": "custom_tool_call",
                "call_id": "c1",
                "name": "apply_patch",
                "input": format!(
                    "*** Begin Patch\n*** Update File: {}\n*** End Patch",
                    root.join("src/lib.rs").display()
                ),
            },
        });
        let session = serde_json::json!({
            "type": "session_meta",
            "payload": {"id": "t1", "cwd": root.to_string_lossy()},
        });
        let content = format!("{session}\n{patch}\n");
        std::fs::write(&file, content).expect("writes");

        let context = PollContext {
            project: agentundo_core::ProjectId::new(1).expect("project"),
            root: &root,
            home: temp.path(),
            now: Timestamp::now(),
        };
        let mut cursor = PollCursor::default();
        let mut events = Vec::new();
        poll_file(&file, &context, &mut cursor, &mut events).expect("polls");
        assert!(
            events.iter().any(|event| matches!(
                &event.kind,
                AdapterEventKind::ChangesObserved { files, .. }
                    if files.iter().any(|file| file.path() == Path::new("src/lib.rs"))
            )),
            "the run that ended before the first poll is still observed"
        );
    }

    /// A Codex `exec` bridge call carries the patch inside a JavaScript string
    /// literal, so its newlines are escapes. Reading only real newlines found no
    /// path and the whole run was invisible.
    #[test]
    fn a_patch_inside_a_bridge_script_is_still_read() {
        let root = crate::host_absolute("work/project");
        let script = format!(
            "const patch = \"*** Begin Patch\\n*** Update File: {}\\n@@\\n-old\\n+new\\n*** End Patch\";\ntext(await tools.apply_patch(patch));\n",
            root.join("src/a.rs").display()
        );
        assert_eq!(patch_paths(&script, &root), vec![PathBuf::from("src/a.rs")]);
    }
}
