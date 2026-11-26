// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: hierarchical.rs
// Author: Ahmet Kiremitci
// Description: End-to-end tests for hierarchical and multi-scope selection

//! Hierarchical scope tests.
//!
//! Each test records real attributed change sets through the integration
//! ingest path, writes the matching files to a real project root and verifies
//! that a selective undo touches only the selected agent's files while another
//! agent's content is preserved byte for byte.

use std::fs;
use std::path::PathBuf;

use agentundo_core::integration::{
    AdapterCapability, AgentIdentity, AgentKind, Attribution, AttributionConfidence, CapabilitySet,
    CapabilitySupport, IntegrationMechanism, ModelContext, OperationKind, SessionRef,
    ToolDescriptor, ToolKey,
};
use agentundo_core::{
    ChangeSetId, FileChange, FileState, ProjectRepository, SnapshotStore, Timestamp,
};
use agentundo_recovery::{ApplyOptions, ApplyResult, RecoveryEngine, Selection};
use agentundo_storage::{DataPaths, IngestRequest, Storage};

struct Harness {
    _temp: tempfile::TempDir,
    root: PathBuf,
    storage: Storage,
    engine: RecoveryEngine,
    project: agentundo_core::ProjectId,
}

fn descriptor() -> ToolDescriptor {
    ToolDescriptor::new(
        ToolKey::new("opencode").expect("key"),
        "OpenCode",
        CapabilitySet::new([CapabilitySupport::new(
            AdapterCapability::FileChanges,
            IntegrationMechanism::EventStream,
        )])
        .expect("capabilities"),
    )
    .expect("descriptor")
}

fn attribution() -> Attribution {
    Attribution::new("test", AttributionConfidence::Reported).expect("attribution")
}

impl Harness {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        fs::create_dir_all(&root).expect("root");
        let storage = Storage::open(DataPaths::from_root(temp.path().join("data")).expect("paths"))
            .expect("opens");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("registers")
            .id;
        let engine = RecoveryEngine::new(&storage).expect("engine");
        Self {
            _temp: temp,
            root,
            storage,
            engine,
            project,
        }
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let full = self.root.join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(full, bytes).expect("writes");
    }

    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.root.join(path)).expect("reads")
    }

    fn state(&self, bytes: &[u8]) -> FileState {
        let stored = self
            .storage
            .snapshots()
            .expect("snapshots")
            .store_bytes(bytes)
            .expect("stores");
        FileState::new(
            stored.hash,
            u64::try_from(bytes.len()).expect("size"),
            false,
        )
    }

    fn record(
        &self,
        agent: &str,
        model: &str,
        path: &str,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
        at: i64,
    ) -> ChangeSetId {
        let change = FileChange::from_states(
            path,
            before.map(|bytes| self.state(bytes)),
            after.map(|bytes| self.state(bytes)),
        )
        .expect("valid")
        .expect("changed");
        let outcome = self
            .storage
            .integrations()
            .ingest_change_set(IngestRequest {
                project: self.project,
                tool: descriptor(),
                instance: None,
                attribution: attribution(),
                agent: Some(AgentIdentity::new(agent, AgentKind::Main).expect("identity")),
                session: SessionRef::new(format!("session-{agent}")).expect("session"),
                parent_session: None,
                task_ref: None,
                at: Timestamp::from_millis(at).expect("time"),
                kind: OperationKind::Agent,
                instruction: None,
                external_ref: None,
                dedup_key: Some(format!("{agent}:{path}:{at}")),
                model: ModelContext::unknown()
                    .with_provider("acme")
                    .expect("provider")
                    .with_model(model)
                    .expect("model"),
                files: vec![change],
            })
            .expect("ingests");
        match outcome {
            agentundo_core::integration::IngestOutcome::Recorded { change_set } => change_set,
            other => panic!("expected recorded, got {other:?}"),
        }
    }

    fn agent_id(&self, name: &str) -> u64 {
        let id: i64 = self
            .storage
            .database()
            .with_connection(|connection| {
                Ok(connection.query_row(
                    "SELECT id FROM agents WHERE name = ?1",
                    [name],
                    |row| row.get(0),
                )?)
            })
            .expect("agent id");
        u64::try_from(id).expect("positive")
    }
}

#[test]
fn an_agent_undo_preserves_another_agents_files() {
    let harness = Harness::new();
    // The selected agent creates and modifies its own files.
    harness.write("main.rs", b"fn main() {}\n");
    harness.write("touched.rs", b"selected change\n");
    // Another agent's work must survive untouched.
    harness.write("other.rs", b"other agent content\n");

    let selected = harness.record(
        "orchestrator",
        "deepseek",
        "main.rs",
        None,
        Some(b"fn main() {}\n"),
        1_000,
    );
    harness.record(
        "orchestrator",
        "deepseek",
        "touched.rs",
        Some(b"before\n"),
        Some(b"selected change\n"),
        2_000,
    );
    harness.record(
        "rust-engineer",
        "gemini",
        "other.rs",
        None,
        Some(b"other agent content\n"),
        3_000,
    );

    let selection = Selection::AgentId {
        id: harness.agent_id("orchestrator"),
    };
    let plan = harness
        .engine
        .plan_undo(&selection, &harness.root)
        .expect("plans");
    assert_eq!(plan.change_set_ids.len(), 2);
    assert!(plan
        .change_set_ids
        .contains(&u64::try_from(selected.get()).expect("positive")));

    let outcome = harness
        .engine
        .apply_undo(&plan, &harness.root, ApplyOptions::default())
        .expect("applies");
    match outcome.result {
        ApplyResult::Applied => {}
        other => panic!("expected applied, got {other:?}"),
    }
    assert!(!harness.root.join("main.rs").exists());
    assert_eq!(harness.read("touched.rs"), b"before\n");
    assert_eq!(harness.read("other.rs"), b"other agent content\n");
}

#[test]
fn a_tool_scope_covers_every_agent_once_and_multiple_dedupes() {
    let harness = Harness::new();
    harness.write("a.rs", b"a\n");
    harness.write("b.rs", b"b\n");
    let first = harness.record(
        "orchestrator",
        "deepseek",
        "a.rs",
        None,
        Some(b"a\n"),
        1_000,
    );
    let second = harness.record("rust-engineer", "gemini", "b.rs", None, Some(b"b\n"), 2_000);

    let plan = harness
        .engine
        .plan_undo(
            &Selection::Tool {
                key: "opencode".to_string(),
            },
            &harness.root,
        )
        .expect("plans");
    assert_eq!(plan.change_set_ids.len(), 2);

    // The same change set reached through several entries is applied once.
    let multiple = Selection::Multiple {
        selections: vec![
            Selection::ChangeSet {
                id: first.get() as u64,
            },
            Selection::Tool {
                key: "opencode".to_string(),
            },
            Selection::ChangeSet {
                id: second.get() as u64,
            },
        ],
    };
    let plan = harness
        .engine
        .plan_undo(&multiple, &harness.root)
        .expect("plans");
    assert_eq!(plan.change_set_ids.len(), 2);
}

#[test]
fn a_model_scope_can_be_narrowed_to_one_agent() {
    let harness = Harness::new();
    harness.write("a.rs", b"a\n");
    harness.write("b.rs", b"b\n");
    harness.record(
        "orchestrator",
        "deepseek",
        "a.rs",
        None,
        Some(b"a\n"),
        1_000,
    );
    harness.record(
        "rust-engineer",
        "deepseek",
        "b.rs",
        None,
        Some(b"b\n"),
        2_000,
    );

    let global = harness
        .engine
        .plan_undo(
            &Selection::Model {
                name: "deepseek".into(),
                agent_id: None,
                tool: None,
            },
            &harness.root,
        )
        .expect("plans");
    assert_eq!(global.change_set_ids.len(), 2);

    let scoped = harness
        .engine
        .plan_undo(
            &Selection::Model {
                name: "deepseek".into(),
                agent_id: Some(harness.agent_id("orchestrator")),
                tool: None,
            },
            &harness.root,
        )
        .expect("plans");
    assert_eq!(scoped.change_set_ids.len(), 1);
}

#[test]
fn another_agents_later_edit_blocks_the_undo_instead_of_overwriting_it() {
    let harness = Harness::new();
    harness.write("shared.rs", b"selected after\n");
    harness.record(
        "orchestrator",
        "deepseek",
        "shared.rs",
        Some(b"original\n"),
        Some(b"selected after\n"),
        1_000,
    );

    // Another process changes the same file after the recorded revision.
    harness.write("shared.rs", b"someone else changed this\n");

    let plan = harness
        .engine
        .plan_undo(
            &Selection::AgentId {
                id: harness.agent_id("orchestrator"),
            },
            &harness.root,
        )
        .expect("plans");
    let outcome = harness
        .engine
        .apply_undo(&plan, &harness.root, ApplyOptions::default())
        .expect("applies");
    // The conflicted file is kept, never overwritten. Nothing else was in the
    // plan, so no write happens and the file result reports the conflict.
    assert!(!outcome.conflicts.is_empty());
    assert_eq!(
        outcome.file_results.get("shared.rs"),
        Some(&agentundo_recovery::FileApplyResult::Skipped)
    );
    assert_eq!(harness.read("shared.rs"), b"someone else changed this\n");
}
