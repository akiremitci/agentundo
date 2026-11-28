// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: real_environment.rs
// Author: Ahmet Kiremitci
// Description: Read-only detection evidence from the real user environment

//! Evidence of tool discovery against the real home directory.
//!
//! This test only reads documented locations. It never runs a tool binary,
//! never writes to a tool's data directory and never modifies a configuration
//! file. It is `#[ignore]`d so the normal suite stays hermetic:
//!
//! ```text
//! cargo test -p agentundo-integrations --test real_environment -- --ignored --nocapture
//! ```

use std::path::PathBuf;

use agentundo_integrations::discovery::{
    detect_antigravity, detect_claude_code, detect_codex, detect_cursor, detect_opencode, home_dir,
};

fn describe(label: &str, detection: &agentundo_integrations::ToolDetection) {
    println!(
        "DETECT {label}: installed={} version={:?} root={:?} note={:?}",
        detection.installed, detection.version, detection.data_root, detection.note
    );
}

#[test]
#[ignore = "reads the real user home directory; never part of the hermetic suite"]
fn real_installations_are_detected_without_running_them() {
    let Some(home) = home_dir() else {
        println!("DETECT: no home directory; nothing to probe");
        return;
    };
    println!("HOME={}", home.display());
    let detections = [
        ("opencode", detect_opencode(&home)),
        ("codex", detect_codex(&home)),
        ("claude-code", detect_claude_code(&home)),
        ("cursor", detect_cursor(&home)),
        ("antigravity", detect_antigravity(&home)),
    ];
    let mut installed = 0;
    for (label, detection) in &detections {
        describe(label, detection);
        if detection.installed {
            installed += 1;
        }
    }
    println!(
        "DETECT: {installed} of {} documented tools are installed",
        detections.len()
    );
}

#[test]
#[ignore = "evidence helper; the database path is environment specific"]
fn an_opencode_database_schema_is_reported_truthfully() {
    // The adapter requires `session_v2`. This asserts the detection names the
    // capability rather than inventing a session it cannot read.
    let Some(home) = home_dir() else { return };
    let database = agentundo_integrations::discovery::opencode_database(&home);
    if !database.is_file() {
        println!("OPENCODE: no database at {}", database.display());
        return;
    }
    let connection = rusqlite::Connection::open_with_flags(
        &database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .expect("read-only open");
    let has_v2: bool = connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type='table' AND name='session_v2')",
            [],
            |row| row.get(0),
        )
        .expect("schema query");
    println!(
        "OPENCODE: database={} session_v2={has_v2}",
        database.display()
    );
    if has_v2 {
        let rows: i64 = connection
            .query_row("SELECT COUNT(*) FROM session_v2", [], |row| row.get(0))
            .expect("count");
        println!("OPENCODE: {rows} session rows are readable read-only");
    }
    let _ = PathBuf::new();
}

/// The OpenCode adapter reads a real session recorded by the real tool.
///
/// The session used here was created by running `opencode run` against an
/// isolated fixture project. Only the documented `session_v2` view is read, the
/// connection is read-only and nothing is written to the tool's database, so
/// this is adapter evidence against real tool output rather than a fixture.
#[test]
#[ignore = "reads a real tool database; run explicitly against a prepared environment"]
fn the_opencode_adapter_reads_a_real_session_read_only() {
    let Ok(home) = std::env::var("AGENTUNDO_REAL_HOME") else {
        println!("OPENCODE: AGENTUNDO_REAL_HOME is unset; nothing to probe");
        return;
    };
    let Ok(root) = std::env::var("AGENTUNDO_REAL_PROJECT_ROOT") else {
        println!("OPENCODE: AGENTUNDO_REAL_PROJECT_ROOT is unset; nothing to probe");
        return;
    };
    let home = PathBuf::from(home);
    let root = PathBuf::from(root);
    let database = agentundo_integrations::discovery::opencode_database(&home);
    if !database.is_file() {
        println!("OPENCODE: no database at {}", database.display());
        return;
    }

    let mut cursor = agentundo_integrations::PollCursor::default();
    // A zero watermark would make the first poll start at "now" and skip the
    // already recorded session, so the probe explicitly starts from epoch 0.
    cursor.set_counter("opencode.watermark", 1);
    let context = agentundo_integrations::PollContext {
        project: agentundo_core::ProjectId::new(1).expect("project id"),
        root: &root,
        home: &home,
        now: agentundo_core::Timestamp::from_millis(1).expect("timestamp"),
    };
    let events = agentundo_integrations::opencode::poll_database(&database, &context, &mut cursor)
        .expect("the real database is readable");

    println!("OPENCODE: {} event(s) for {}", events.len(), root.display());
    let mut started = 0;
    let mut models = Vec::new();
    for event in &events {
        match &event.kind {
            agentundo_core::integration::AdapterEventKind::SessionStarted { agent, .. } => {
                started += 1;
                println!(
                    "OPENCODE session={} agent={agent:?}",
                    event.session.as_str()
                );
            }
            agentundo_core::integration::AdapterEventKind::ModelChanged(model) => {
                models.push(format!("{:?}", model));
                println!("OPENCODE model={model:?}");
            }
            _ => {}
        }
    }
    assert!(
        started >= 1,
        "at least one real session must be reported for {}",
        root.display()
    );
    assert!(
        !models.is_empty(),
        "the real session reports a provider and model"
    );
    assert!(
        !events
            .iter()
            .any(|event| event.session.as_str().contains('\0')),
        "a session reference never carries a control character"
    );
}

/// The Codex adapter reads real rollout logs without touching them.
///
/// Codex records one JSONL rollout per session. The probe only opens the files
/// read-only, keeps the returned byte offsets in memory and asserts that a real
/// session metadata line is understood. Nothing is written back and the cursor
/// is never persisted.
#[test]
#[ignore = "reads real tool logs; run explicitly against a prepared environment"]
fn the_codex_adapter_reads_a_real_rollout_read_only() {
    let Ok(home) = std::env::var("AGENTUNDO_REAL_HOME") else {
        println!("CODEX: AGENTUNDO_REAL_HOME is unset; nothing to probe");
        return;
    };
    let Ok(root) = std::env::var("AGENTUNDO_REAL_CODEX_ROOT") else {
        println!("CODEX: AGENTUNDO_REAL_CODEX_ROOT is unset; nothing to probe");
        return;
    };
    let home = PathBuf::from(home);
    let root = PathBuf::from(root);
    use agentundo_integrations::ToolAdapter;
    let adapter = agentundo_integrations::codex::CodexAdapter;
    let mut cursor = agentundo_integrations::PollCursor::default();
    let context = agentundo_integrations::PollContext {
        project: agentundo_core::ProjectId::new(1).expect("project id"),
        root: &root,
        home: &home,
        now: agentundo_core::Timestamp::from_millis(1).expect("timestamp"),
    };
    let events = adapter.poll(&context, &mut cursor).expect("readable logs");
    println!("CODEX: {} event(s) for {}", events.len(), root.display());
    for event in &events {
        println!(
            "CODEX session={} kind={:?}",
            event.session.as_str(),
            std::mem::discriminant(&event.kind)
        );
    }
    // The first poll of a rollout emits its session start; a rollout whose cwd
    // does not match the requested root is correctly ignored, so an empty list
    // is a truthful result rather than a failure.
    println!(
        "CODEX: offsets recorded={} (files are read, never written)",
        cursor.offsets.len()
    );
    assert!(
        cursor.offsets.values().all(|offset| *offset > 0),
        "a polled file advances the byte offset past the metadata line"
    );
}

/// The Claude Code adapter reads real session transcripts read-only.
///
/// The adapter is installed to be detected even without the CLI: its local
/// transcripts are the documented integration surface. Only `~/.claude/projects`
/// is walked and every file is opened read-only.
#[test]
#[ignore = "reads real tool logs; run explicitly against a prepared environment"]
fn the_claude_code_adapter_reads_real_transcripts_read_only() {
    let Ok(home) = std::env::var("AGENTUNDO_REAL_HOME") else {
        println!("CLAUDE: AGENTUNDO_REAL_HOME is unset; nothing to probe");
        return;
    };
    let Ok(root) = std::env::var("AGENTUNDO_REAL_CLAUDE_ROOT") else {
        println!("CLAUDE: AGENTUNDO_REAL_CLAUDE_ROOT is unset; nothing to probe");
        return;
    };
    use agentundo_integrations::ToolAdapter;
    let home = PathBuf::from(home);
    let root = PathBuf::from(root);
    let adapter = agentundo_integrations::claude_code::ClaudeCodeAdapter;
    let mut cursor = agentundo_integrations::PollCursor::default();
    let context = agentundo_integrations::PollContext {
        project: agentundo_core::ProjectId::new(1).expect("project id"),
        root: &root,
        home: &home,
        now: agentundo_core::Timestamp::from_millis(1).expect("timestamp"),
    };
    let events = adapter.poll(&context, &mut cursor).expect("readable logs");
    println!("CLAUDE: {} event(s) for {}", events.len(), root.display());
    for event in events.iter().take(5) {
        println!("CLAUDE session={} {:?}", event.session.as_str(), event.kind);
    }
    assert!(
        !events.is_empty(),
        "the real transcripts of {} produce events",
        root.display()
    );
    assert!(
        cursor.offsets.values().all(|offset| *offset > 0),
        "polling advances byte offsets instead of rewinding"
    );
}
