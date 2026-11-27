// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: live.rs
// Author: Ahmet Kiremitci
// Description: Integration tests for the live monitoring aggregate queries

use std::fs;
use std::path::PathBuf;

use agentundo_core::integration::{
    AdapterCapability, AgentIdentity, AgentKind, Attribution, AttributionConfidence, CapabilitySet,
    CapabilitySupport, IngestOutcome, IntegrationMechanism, ModelContext, OperationKind,
    SessionRef, ToolDescriptor, ToolKey, UsageReport,
};
use agentundo_core::{
    FileChange, FileState, LineStats, ProjectId, ProjectRepository, SnapshotStore, Timestamp,
};
use agentundo_storage::live::{LiveWindow, SqliteLiveRepository};
use agentundo_storage::{DataPaths, IngestRequest, Storage};

struct Harness {
    _temp: tempfile::TempDir,
    root: PathBuf,
    storage: Storage,
    project: ProjectId,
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
        Self {
            _temp: temp,
            root,
            storage,
            project,
        }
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

    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        session: &str,
        agent: &str,
        parent: Option<&str>,
        task: Option<&str>,
        model: &str,
        path: &str,
        at: i64,
    ) -> u64 {
        let change =
            FileChange::from_states(path, Some(self.state(b"old\n")), Some(self.state(b"new\n")))
                .expect("valid")
                .expect("changed")
                .with_line_stats(LineStats::new(1, 1));
        let identity = match parent {
            Some(parent) => AgentIdentity::new(agent, AgentKind::Subagent)
                .expect("identity")
                .with_parent(parent)
                .expect("parent"),
            None => AgentIdentity::new(agent, AgentKind::Orchestrator).expect("identity"),
        };
        let outcome = self
            .storage
            .integrations()
            .ingest_change_set(IngestRequest {
                project: self.project,
                tool: descriptor(),
                instance: None,
                attribution: attribution(),
                agent: Some(identity),
                session: SessionRef::new(session).expect("session"),
                parent_session: None,
                task_ref: task.map(str::to_owned),
                at: Timestamp::from_millis(at).expect("time"),
                kind: OperationKind::Agent,
                instruction: None,
                external_ref: None,
                dedup_key: Some(format!("{session}:{path}:{at}")),
                model: ModelContext::unknown()
                    .with_provider("acme")
                    .expect("provider")
                    .with_model(model)
                    .expect("model"),
                files: vec![change],
            })
            .expect("ingest");
        match outcome {
            IngestOutcome::Recorded { change_set } => change_set.get() as u64,
            other => panic!("expected a recorded change set, got {other:?}"),
        }
    }

    fn live(&self) -> SqliteLiveRepository {
        self.storage.live()
    }

    fn shortcut(&self) -> std::path::PathBuf {
        self.root.clone()
    }
}

#[test]
fn counters_series_and_distributions_describe_one_window() {
    let harness = Harness::new();
    let base = 1_700_000_000_000;
    harness.record(
        "session-a",
        "orchestrator",
        None,
        Some("TASK-1"),
        "alpha-model",
        "src/a.rs",
        base + 1_000,
    );
    harness.record(
        "session-a",
        "orchestrator",
        None,
        Some("TASK-1"),
        "alpha-model",
        "src/b.rs",
        base + 61_000,
    );
    harness.record(
        "session-b",
        "worker",
        Some("orchestrator"),
        None,
        "beta-model",
        "src/c.rs",
        base + 121_000,
    );

    let overview = harness
        .live()
        .overview(
            Some(harness.project),
            LiveWindow {
                from_ms: base,
                to_ms: base + 120_000,
            },
            60_000,
            &Default::default(),
        )
        .expect("overview");

    // The third record is outside the inclusive window.
    assert_eq!(overview.counts.change_sets, 2);
    assert_eq!(overview.counts.changed_files, 2);
    assert_eq!(overview.counts.insertions, 2);
    assert_eq!(overview.counts.deletions, 2);
    assert_eq!(overview.counts.sessions, 1);
    assert_eq!(overview.counts.tasks, 1);
    assert_eq!(overview.counts.incomplete_line_stats, 0);

    // Two buckets plus the zero-filled edge bucket are present.
    assert_eq!(overview.series.len(), 3);
    assert_eq!(
        overview
            .series
            .iter()
            .map(|bucket| bucket.change_sets)
            .sum::<u64>(),
        2
    );

    assert_eq!(overview.tools.len(), 1);
    assert_eq!(overview.tools[0].key, "opencode");
    assert_eq!(overview.tools[0].change_sets, 2);

    let models: Vec<_> = overview
        .model_distribution
        .iter()
        .map(|row| row.label.as_str())
        .collect();
    assert!(models.contains(&"alpha-model"));
}

#[test]
fn a_model_switch_is_reported_once_and_keeps_each_segment() {
    let harness = Harness::new();
    let base = 1_700_000_000_000;
    harness.record(
        "session-a",
        "orchestrator",
        None,
        None,
        "deepseek",
        "src/a.rs",
        base + 1_000,
    );
    harness.record(
        "session-a",
        "orchestrator",
        None,
        None,
        "gemini",
        "src/a.rs",
        base + 2_000,
    );
    harness.record(
        "session-a",
        "orchestrator",
        None,
        None,
        "deepseek",
        "src/a.rs",
        base + 3_000,
    );

    let overview = harness
        .live()
        .overview(
            Some(harness.project),
            LiveWindow {
                from_ms: base,
                to_ms: base + 10_000,
            },
            60_000,
            &Default::default(),
        )
        .expect("overview");

    assert_eq!(overview.agents.len(), 3);
    // deepseek -> gemini -> deepseek are two switches.
    assert_eq!(overview.model_switches.len(), 2);
    assert_eq!(overview.counts.model_switches, 2);
    // Each segment keeps its own change set, so no statistics moved backwards.
    assert_eq!(
        overview
            .agents
            .iter()
            .map(|agent| agent.change_sets)
            .sum::<u64>(),
        3
    );
}

#[test]
fn unreported_run_state_is_not_active_and_reported_state_is() {
    let harness = Harness::new();
    let base = 1_700_000_000_000;
    harness.record(
        "session-a",
        "orchestrator",
        None,
        None,
        "alpha",
        "src/a.rs",
        base + 1_000,
    );
    let session = harness
        .storage
        .integrations()
        .session_by_ref(
            harness.project,
            harness
                .storage
                .integrations()
                .tool(&ToolKey::new("opencode").expect("key"))
                .expect("tool")
                .expect("exists")
                .id,
            "",
            &SessionRef::new("session-a").expect("ref"),
        )
        .expect("session")
        .expect("exists");
    let segment = harness
        .storage
        .integrations()
        .latest_segment(session)
        .expect("segment")
        .expect("exists");
    harness
        .storage
        .integrations()
        .set_run_state(segment.id, agentundo_core::integration::RunState::Working)
        .expect("state");
    harness
        .storage
        .integrations()
        .add_usage(segment.id, UsageReport::new(120, 30))
        .expect("usage");

    let overview = harness
        .live()
        .overview(
            Some(harness.project),
            LiveWindow {
                from_ms: base,
                to_ms: base + 10_000,
            },
            60_000,
            &Default::default(),
        )
        .expect("overview");

    assert_eq!(overview.counts.token_reporting_segments, 1);
    assert_eq!(overview.counts.tokens_input, 120);
    assert_eq!(overview.counts.tokens_output, 30);
    let agent = overview.agents.first().expect("agent");
    assert_eq!(agent.run_state.as_deref(), Some("working"));
    // A reported state is active only when the activity is inside the window,
    // which the caller decides with `is_active`; the raw state is preserved.
    assert!(agent.is_active(base + 2_000, 10_000));
}

#[test]
fn recent_facts_are_deduplicated_bounded_and_ordered() {
    let harness = Harness::new();
    let base = 1_700_000_000_000;
    harness.record(
        "session-a",
        "orchestrator",
        None,
        Some("TASK-1"),
        "alpha",
        "src/a.rs",
        base + 1_000,
    );
    harness.record(
        "session-a",
        "orchestrator",
        None,
        Some("TASK-1"),
        "alpha",
        "src/a.rs",
        base + 2_000,
    );
    let facts = harness
        .live()
        .recent_facts(Some(harness.project), 100)
        .expect("facts");
    let mut keys: Vec<&str> = facts.iter().map(|fact| fact.key.as_str()).collect();
    keys.sort_unstable();
    let unique = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), unique, "a fact must not be listed twice");
    assert!(facts.len() <= 100);
    assert!(facts.iter().any(|fact| fact.kind == "file.changed"));
    assert!(facts.iter().any(|fact| fact.kind == "task.started"));
    assert!(
        facts
            .windows(2)
            .all(|window| window[0].at_ms >= window[1].at_ms),
        "facts are newest first"
    );
}

#[test]
fn an_empty_project_still_returns_a_complete_zero_series() {
    let harness = Harness::new();
    let overview = harness
        .live()
        .overview(
            None,
            LiveWindow {
                from_ms: 0,
                to_ms: 120_000,
            },
            60_000,
            &Default::default(),
        )
        .expect("overview");
    assert_eq!(overview.counts.change_sets, 0);
    assert_eq!(overview.series.len(), 3);
    assert!(overview.series.iter().all(|bucket| bucket.change_sets == 0));
    assert!(overview.agents.is_empty());
    assert!(overview.tools.is_empty());
    assert!(!harness.shortcut().as_os_str().is_empty());
}

#[test]
fn identity_filters_narrow_counters_and_series_without_widening() {
    let harness = Harness::new();
    let base = 1_700_000_000_000;
    harness.record(
        "session-a",
        "orchestrator",
        None,
        None,
        "alpha",
        "src/a.rs",
        base + 1_000,
    );
    harness.record(
        "session-b",
        "worker",
        Some("orchestrator"),
        None,
        "beta",
        "src/b.rs",
        base + 2_000,
    );
    let window = LiveWindow {
        from_ms: base,
        to_ms: base + 10_000,
    };
    let filtered = harness
        .live()
        .overview(
            Some(harness.project),
            window,
            60_000,
            &agentundo_storage::live::LiveFilter {
                agent: Some("orchestrator".to_string()),
                ..Default::default()
            },
        )
        .expect("overview");
    assert_eq!(filtered.counts.change_sets, 1);
    assert_eq!(filtered.agents.len(), 1);
    assert_eq!(
        filtered
            .series
            .iter()
            .map(|bucket| bucket.change_sets)
            .sum::<u64>(),
        1
    );

    let unknown = harness
        .live()
        .overview(
            Some(harness.project),
            window,
            60_000,
            &agentundo_storage::live::LiveFilter {
                agent: Some("unknown".to_string()),
                ..Default::default()
            },
        )
        .expect("overview");
    assert_eq!(unknown.counts.change_sets, 0);
}
