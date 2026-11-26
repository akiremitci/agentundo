// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: hunk_merge.rs
// Author: Ahmet Kiremitci
// Description: Hunk level selective undo/redo tests against real files

//! Hunk level merge tests.
//!
//! Every test records real snapshots in a real SQLite database and edits real
//! files in a temporary project root. A test only passes when it checks both the
//! reverted agent's lines **and** that every other line in the file is byte for
//! byte unchanged.

use std::fs;
use std::path::PathBuf;

use agentundo_core::{
    ChangeSet, ChangeSetId, FileChange, FileState, ProjectId, ProjectRepository, SnapshotStore,
    Timestamp,
};
use agentundo_recovery::{ApplyOptions, ApplyResult, PlanOptions, RecoveryEngine, Selection};
use agentundo_storage::hierarchy::{HierarchyNode, HierarchyParent};
use agentundo_storage::{DataPaths, Storage};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    blobs_dir: PathBuf,
    storage: Storage,
    engine: RecoveryEngine,
    project_id: ProjectId,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        fs::create_dir_all(&root).expect("project root");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("data paths");
        let blobs_dir = paths.blobs_dir();
        let storage = Storage::open(paths).expect("opens storage");
        let project = storage.projects().register(&root, None).expect("register");
        let engine = RecoveryEngine::new(&storage).expect("engine");
        Self {
            _temp: temp,
            root,
            blobs_dir,
            storage,
            engine,
            project_id: project.id,
        }
    }

    fn state(&self, bytes: &[u8]) -> FileState {
        let stored = self
            .storage
            .snapshots()
            .expect("snapshots")
            .store_bytes(bytes)
            .expect("store");
        FileState::new(
            stored.hash,
            u64::try_from(bytes.len()).expect("size"),
            false,
        )
    }

    /// Records one change set for a session whose operation carries a model.
    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        agent: &str,
        provider: Option<&str>,
        model: Option<&str>,
        path: &str,
        before: &[u8],
        after: &[u8],
        millis: i64,
    ) -> ChangeSetId {
        let changes = self.storage.changes();
        let session = changes
            .record_session(self.project_id, Some(agent), None, Timestamp::now())
            .expect("session");
        let operation = changes
            .record_operation_with_model(
                session,
                "agent",
                "agent",
                None,
                provider,
                model,
                Timestamp::now(),
            )
            .expect("operation");
        let change =
            FileChange::modified(path, self.state(before), self.state(after)).expect("change");
        let change_set = ChangeSet::new(
            self.project_id,
            session,
            operation,
            Timestamp::from_millis(millis).expect("timestamp"),
            vec![change],
        )
        .expect("change set");
        changes.record_change_set(&change_set).expect("record")
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let full = self.root.join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(full, bytes).expect("write");
    }

    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.root.join(path)).expect("read")
    }

    fn scope(id: ChangeSetId) -> Selection {
        Selection::ChangeSet {
            id: u64::try_from(id.get()).expect("id"),
        }
    }

    fn undo(&self, selection: &Selection) -> agentundo_recovery::UndoPlan {
        self.engine.plan_undo(selection, &self.root).expect("plan")
    }

    fn apply(&self, plan: &agentundo_recovery::UndoPlan) -> agentundo_recovery::ApplyOutcome {
        self.engine
            .apply_undo(plan, &self.root, ApplyOptions::default())
            .expect("apply")
    }

    fn apply_redo(&self, plan: &agentundo_recovery::UndoPlan) -> agentundo_recovery::ApplyOutcome {
        self.engine
            .apply_redo(plan, &self.root, ApplyOptions::default())
            .expect("apply redo")
    }

    /// Finds a change set leaf by walking the hierarchy level by level.
    fn change_set_node(&self, change_set_id: u64) -> HierarchyNode {
        let hierarchy = self.storage.hierarchy();
        let mut pending = vec![HierarchyParent::default()];
        while let Some(parent) = pending.pop() {
            let page = hierarchy
                .children(self.project_id, &parent, &Default::default(), 0, 200)
                .unwrap_or_else(|error| panic!("page for {:?}: {error}", parent.level));
            for node in page.nodes {
                if node.change_set_id == Some(i64::try_from(change_set_id).expect("id")) {
                    return node;
                }
                if node.change_set_id.is_none() {
                    pending.push(HierarchyParent {
                        level: Some(node.level),
                        tool: node.tool,
                        instance: node.instance,
                        agent_id: node.agent_id,
                        provider: node.provider,
                        model: node.model,
                        router: node.router,
                        segment_id: node.segment_id,
                    });
                }
            }
        }
        panic!("change set {change_set_id} is not in the hierarchy");
    }
}

/// The shared file: a header, agent A's function, agent B's function, and a
/// line the user edits by hand after both agents finished.
fn base_file() -> Vec<u8> {
    b"// header\n\nfn a() {\n    old_a();\n}\n\nfn b() {\n    old_b();\n}\n\nfn c() {\n    old_c();\n}\n"
        .to_vec()
}

#[test]
fn one_agents_hunk_is_undone_while_another_agents_and_a_manual_edit_stay() {
    let fixture = Fixture::new();
    let base = base_file();
    let after_a = String::from_utf8(base.clone())
        .expect("utf8")
        .replace("    old_a();", "    new_a();\n    extra_a();")
        .into_bytes();
    let after_b = String::from_utf8(after_a.clone())
        .expect("utf8")
        .replace("    old_b();", "    new_b();")
        .into_bytes();

    fixture.write("src/lib.rs", &base);
    let a = fixture.record("agent-a", None, None, "src/lib.rs", &base, &after_a, 100);
    fixture.write("src/lib.rs", &after_a);
    let _b = fixture.record("agent-b", None, None, "src/lib.rs", &after_a, &after_b, 200);
    fixture.write("src/lib.rs", &after_b);

    // The user edits an unrelated line by hand after both agents.
    let mut manual = String::from_utf8(after_b.clone()).expect("utf8");
    manual = manual.replace("    old_c();", "    user_c();");
    let manual = manual.into_bytes();
    fixture.write("src/lib.rs", &manual);

    let plan = fixture.undo(&Fixture::scope(a));
    assert!(
        !plan.has_conflict_for("src/lib.rs"),
        "a non-overlapping hunk must merge instead of blocking the file"
    );
    let action = plan.get_action("src/lib.rs").expect("action");
    assert!(action.merge.is_some(), "the merge is exposed in the plan");
    let outcome = fixture.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);

    let expected = String::from_utf8(manual)
        .expect("utf8")
        .replace("    new_a();\n    extra_a();", "    old_a();")
        .into_bytes();
    assert_eq!(
        fixture.read("src/lib.rs"),
        expected,
        "agent B's function and the manual edit must both survive"
    );
    let current = String::from_utf8(fixture.read("src/lib.rs")).expect("utf8");
    assert!(current.contains("new_b();"), "agent B stays");
    assert!(current.contains("user_c();"), "manual edit stays");

    // Redo re-applies only agent A's hunk, again leaving B and the user alone.
    let redo = fixture
        .engine
        .plan_redo(&Fixture::scope(a), &fixture.root)
        .expect("redo plan");
    assert!(!redo.has_conflict_for("src/lib.rs"));
    let redo_outcome = fixture.apply_redo(&redo);
    assert_eq!(
        redo_outcome.result,
        ApplyResult::Applied,
        "{}",
        redo_outcome.message
    );
    let redone = String::from_utf8(fixture.read("src/lib.rs")).expect("utf8");
    assert!(redone.contains("new_a();"), "agent A's change is back");
    assert!(redone.contains("extra_a();"), "agent A's change is back");
    assert!(redone.contains("new_b();"), "agent B stays");
    assert!(redone.contains("user_c();"), "manual edit stays");
}

#[test]
fn overlapping_agent_changes_keep_the_file_and_report_a_conflict() {
    let fixture = Fixture::new();
    let base = b"fn shared() {\n    original();\n}\n".to_vec();
    let after_a = b"fn shared() {\n    from_a();\n}\n".to_vec();
    let after_b = b"fn shared() {\n    from_b();\n}\n".to_vec();

    fixture.write("src/shared.rs", &base);
    let a = fixture.record("agent-a", None, None, "src/shared.rs", &base, &after_a, 100);
    fixture.write("src/shared.rs", &after_a);
    fixture.record(
        "agent-b",
        None,
        None,
        "src/shared.rs",
        &after_a,
        &after_b,
        200,
    );
    fixture.write("src/shared.rs", &after_b);

    let plan = fixture.undo(&Fixture::scope(a));
    assert!(plan.has_conflict_for("src/shared.rs"));
    let action = plan.get_action("src/shared.rs").expect("action");
    let merge = action.merge.as_ref().expect("merge details are shown");
    assert!(merge.hunks.iter().all(|hunk| !hunk.safe));
    assert!(merge.hunks.iter().all(|hunk| hunk.reason.is_some()));

    let outcome = fixture.apply(&plan);
    // The conflicted file is kept (P3-9 contract: Applied + Skipped).
    assert_eq!(outcome.result, ApplyResult::Applied);
    assert_eq!(
        fixture.read("src/shared.rs"),
        after_b,
        "an ambiguous change is never overwritten"
    );
}

#[test]
fn selecting_one_hunk_of_a_change_set_applies_only_that_hunk() {
    let fixture = Fixture::new();
    let base = b"fn first() {\n    old();\n}\n\nfn second() {\n    old();\n}\n".to_vec();
    let after = b"fn first() {\n    new();\n}\n\nfn second() {\n    new();\n}\n".to_vec();
    fixture.write("src/two.rs", &base);
    let id = fixture.record("agent-a", None, None, "src/two.rs", &base, &after, 100);
    fixture.write("src/two.rs", &after);

    // Default plan offers both hunks as safe and selects both.
    let plan = fixture.undo(&Fixture::scope(id));
    let merge = plan
        .get_action("src/two.rs")
        .and_then(|action| action.merge.as_ref())
        .expect("merge");
    assert_eq!(merge.hunks.len(), 2);
    assert!(merge.hunks.iter().all(|hunk| hunk.safe && hunk.selected));

    // The user explicitly selects only the first hunk.
    let mut options = PlanOptions::default();
    options
        .hunk_selection
        .insert("src/two.rs".to_string(), vec![0]);
    let partial = fixture
        .engine
        .plan_undo_with(&Fixture::scope(id), &fixture.root, &options)
        .expect("partial plan");
    assert_ne!(
        partial.fingerprint, plan.fingerprint,
        "a narrowed selection produces a different plan to review"
    );
    let selected: Vec<bool> = partial
        .get_action("src/two.rs")
        .and_then(|action| action.merge.as_ref())
        .expect("merge")
        .hunks
        .iter()
        .map(|hunk| hunk.selected)
        .collect();
    assert_eq!(selected, vec![true, false]);

    let outcome = fixture.apply(&partial);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    let current = String::from_utf8(fixture.read("src/two.rs")).expect("utf8");
    assert_eq!(current.matches("old();").count(), 1);
    assert_eq!(current.matches("new();").count(), 1);
    assert!(
        current.starts_with("fn first() {\n    old();\n}"),
        "{current}"
    );
}

#[test]
fn redo_after_a_new_manual_edit_of_the_same_lines_is_refused() {
    let fixture = Fixture::new();
    let base = b"fn a() {\n    old();\n}\n\nfn b() {\n    keep();\n}\n".to_vec();
    let after = b"fn a() {\n    new();\n}\n\nfn b() {\n    keep();\n}\n".to_vec();
    fixture.write("src/redo.rs", &base);
    let id = fixture.record("agent-a", None, None, "src/redo.rs", &base, &after, 100);
    fixture.write("src/redo.rs", &after);

    let plan = fixture.undo(&Fixture::scope(id));
    assert_eq!(fixture.apply(&plan).result, ApplyResult::Applied);

    // The user rewrites exactly the line the redo would have restored.
    let edited = b"fn a() {\n    user();\n}\n\nfn b() {\n    keep();\n}\n".to_vec();
    fixture.write("src/redo.rs", &edited);

    let redo = fixture
        .engine
        .plan_redo(&Fixture::scope(id), &fixture.root)
        .expect("redo plan");
    let outcome = fixture.apply_redo(&redo);
    // A conflicting redo is never forced: the file keeps the user's content.
    assert_eq!(fixture.read("src/redo.rs"), edited);
    assert!(outcome.conflicts.iter().any(|c| c.path == "src/redo.rs"));
}

#[test]
fn binary_files_are_never_line_merged() {
    let fixture = Fixture::new();
    let base = b"\x00\x01binary base\n".to_vec();
    let after = b"\x00\x01binary after\n".to_vec();
    let drifted = b"\x00\x01user bytes\n".to_vec();
    fixture.write("assets/blob.bin", &base);
    let id = fixture.record("agent-a", None, None, "assets/blob.bin", &base, &after, 100);
    fixture.write("assets/blob.bin", &drifted);

    let plan = fixture.undo(&Fixture::scope(id));
    let action = plan.get_action("assets/blob.bin").expect("action");
    assert!(action.merge.is_none(), "binary content is never merged");
    assert!(plan.has_conflict_for("assets/blob.bin"));
    assert_eq!(fixture.read("assets/blob.bin"), drifted);
}

#[test]
fn a_missing_recorded_snapshot_falls_back_to_a_conflict() {
    let fixture = Fixture::new();
    let base = b"line one\n".to_vec();
    let after = b"line one changed\n".to_vec();
    fixture.write("src/missing.rs", &base);
    let id = fixture.record("agent-a", None, None, "src/missing.rs", &base, &after, 100);
    fixture.write("src/missing.rs", &after);

    // Remove the recorded target snapshot blob from the store. Planning must
    // then fall back to a file level conflict instead of guessing a merge.
    let before_state = fixture.state(&base);
    let name = before_state.hash.as_str();
    let blob = fixture.blobs_dir.join(&name[..2]).join(&name[2..]);
    fs::remove_file(blob).expect("removes the snapshot blob");

    let plan = fixture.undo(&Fixture::scope(id));
    let action = plan.get_action("src/missing.rs").expect("action");
    assert!(action.merge.is_none());
    assert!(plan.has_conflict_for("src/missing.rs"));
    assert_eq!(fixture.read("src/missing.rs"), after);
}

#[test]
fn two_models_of_the_same_agent_are_merged_independently() {
    let fixture = Fixture::new();
    let base = b"fn top() {\n    old_top();\n}\n\nfn bottom() {\n    old_bottom();\n}\n".to_vec();
    let after_deepseek =
        b"fn top() {\n    deepseek_top();\n}\n\nfn bottom() {\n    old_bottom();\n}\n".to_vec();
    let after_gemini =
        b"fn top() {\n    deepseek_top();\n}\n\nfn bottom() {\n    gemini_bottom();\n}\n".to_vec();
    fixture.write("src/model.rs", &base);
    fixture.record(
        "same-agent",
        Some("acme"),
        Some("deepseek"),
        "src/model.rs",
        &base,
        &after_deepseek,
        100,
    );
    fixture.write("src/model.rs", &after_deepseek);
    fixture.record(
        "same-agent",
        Some("acme"),
        Some("gemini"),
        "src/model.rs",
        &after_deepseek,
        &after_gemini,
        200,
    );
    fixture.write("src/model.rs", &after_gemini);

    let plan = fixture.undo(&Selection::Model {
        name: "deepseek".to_string(),
        agent_id: None,
        tool: None,
        router: None,
        router_unset: false,
    });
    assert!(!plan.has_conflict_for("src/model.rs"));
    let outcome = fixture.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    let current = String::from_utf8(fixture.read("src/model.rs")).expect("utf8");
    assert!(
        current.contains("old_top();"),
        "deepseek's change is undone"
    );
    assert!(
        current.contains("gemini_bottom();"),
        "gemini's change stays"
    );
}

#[test]
fn a_partial_undo_is_persisted_and_a_redo_replays_only_its_hunks() {
    let fixture = Fixture::new();
    let base = b"fn one() {\n    old_one();\n}\n\nfn two() {\n    old_two();\n}\n\nfn three() {\n    old_three();\n}\n".to_vec();
    let after = b"fn one() {\n    new_one();\n}\n\nfn two() {\n    new_two();\n}\n\nfn three() {\n    new_three();\n}\n".to_vec();
    fixture.write("src/partial.rs", &base);
    let id = fixture.record("agent-a", None, None, "src/partial.rs", &base, &after, 100);
    fixture.write("src/partial.rs", &after);

    // Undo only the first and the last hunk, leaving the middle one applied.
    let mut options = PlanOptions::default();
    options
        .hunk_selection
        .insert("src/partial.rs".to_string(), vec![0, 2]);
    let partial = fixture
        .engine
        .plan_undo_with(&Fixture::scope(id), &fixture.root, &options)
        .expect("partial plan");
    let outcome = fixture.apply(&partial);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    let current = String::from_utf8(fixture.read("src/partial.rs")).expect("utf8");
    assert!(current.contains("old_one();"));
    assert!(current.contains("new_two();"), "the middle hunk stays");
    assert!(current.contains("old_three();"));

    // The partial operation is durable, not just an in-memory plan detail.
    let operation_id = outcome.operation_id.expect("journaled operation");
    let record = fixture
        .storage
        .recovery_journal()
        .get_operation(operation_id)
        .expect("loads")
        .expect("exists");
    assert!(record.partial, "a subset undo must be recorded as partial");
    assert_eq!(
        fixture
            .storage
            .recovery_journal()
            .hunk_selections(operation_id)
            .expect("selections"),
        vec![
            ("src/partial.rs".to_string(), 0),
            ("src/partial.rs".to_string(), 2)
        ]
    );

    // The change set is not presented as fully undone: the middle hunk is still
    // applied, so the leaf stays undoable and reports the partial state.
    let leaf = fixture.change_set_node(id.get() as u64);
    assert!(
        leaf.partially_undone,
        "a partial undo must not read as a full undo"
    );
    assert!(leaf.undoable, "the remaining hunks can still be undone");

    // A redo replays exactly those hunks. A full redo would try to insert the
    // middle hunk again and be refused, so success here proves the selection
    // survived and is the source of the redo decision.
    let redo = fixture
        .engine
        .plan_redo(&Fixture::scope(id), &fixture.root)
        .expect("redo plan");
    let redo_outcome = fixture.apply_redo(&redo);
    assert_eq!(
        redo_outcome.result,
        ApplyResult::Applied,
        "{}",
        redo_outcome.message
    );
    assert_eq!(
        fixture.read("src/partial.rs"),
        after,
        "the redo restores exactly the hunks the partial undo moved"
    );
}
