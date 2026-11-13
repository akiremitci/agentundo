// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: engine.rs
// Author: Ahmet Kiremitci
// Description: End-to-end tests for recovery planning, application and crash recovery

//! End-to-end tests for the recovery engine.
//!
//! Every test uses a real SQLite storage instance in a temporary directory and
//! a real project root, so planning, compare-and-swap verification, atomic
//! writes, rollback and crash recovery are exercised against the filesystem.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use agentundo_core::{
    ChangeSet, ChangeSetId, ContentHash, FileChange, FileState, OperationId, ProjectId,
    ProjectRepository, SessionId, SnapshotStore, Timestamp,
};
use agentundo_recovery::{
    ApplyOptions, ApplyOutcome, ApplyResult, ConflictOption, EngineConfig, FileAction,
    FileActionType, FileApplyResult, RecoveryEngine, RecoveryError, Selection, UndoPlan,
};
use agentundo_storage::{
    DataPaths, NewFileAction, NewRecoveryOperation, ProjectLock, RecoveryFileActionKind,
    RecoveryFileActionStatus, RecoveryOperationRecord, RecoveryOperationStatus, Storage,
};

/// A registered project with an open storage instance and recovery engine.
struct Harness {
    _temp: tempfile::TempDir,
    root: PathBuf,
    storage: Storage,
    engine: RecoveryEngine,
    project_id: ProjectId,
    session: SessionId,
    operation: OperationId,
}

impl Harness {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        fs::create_dir_all(&root).expect("project root");

        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid data paths");
        let storage = Storage::open(paths).expect("opens storage");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("registers project");
        let changes = storage.changes();
        let session = changes
            .record_session(project.id, Some("codex"), None, Timestamp::now())
            .expect("records session");
        let operation = changes
            .record_operation(session, "agent", "agent", None, Timestamp::now())
            .expect("records operation");
        let engine = RecoveryEngine::new(&storage).expect("creates engine");

        Self {
            _temp: temp,
            root,
            storage,
            engine,
            project_id: project.id,
            session,
            operation,
        }
    }

    fn add_session(&self, agent: &str) -> (SessionId, OperationId) {
        let changes = self.storage.changes();
        let session = changes
            .record_session(self.project_id, Some(agent), None, Timestamp::now())
            .expect("records session");
        let operation = changes
            .record_operation(session, "agent", "agent", None, Timestamp::now())
            .expect("records operation");
        (session, operation)
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let full = self.root.join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("creates parent directory");
        }
        fs::write(&full, bytes).expect("writes file");
    }

    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.root.join(path)).expect("reads file")
    }

    fn snapshot_state(&self, bytes: &[u8], executable: bool) -> FileState {
        let stored = self
            .storage
            .snapshots()
            .expect("snapshot store")
            .store_bytes(bytes)
            .expect("stores snapshot");
        FileState::new(
            stored.hash,
            u64::try_from(bytes.len()).expect("size fits"),
            executable,
        )
    }

    fn modified(&self, path: &str, before: &[u8], after: &[u8], executable: bool) -> FileChange {
        FileChange::modified(
            path,
            self.snapshot_state(before, executable),
            self.snapshot_state(after, executable),
        )
        .expect("valid modified change")
    }

    fn created(&self, path: &str, after: &[u8], executable: bool) -> FileChange {
        FileChange::created(path, self.snapshot_state(after, executable))
            .expect("valid created change")
    }

    fn snapshot_deleted(&self, path: &str, before: &[u8], executable: bool) -> FileChange {
        FileChange::deleted(path, self.snapshot_state(before, executable))
            .expect("valid deleted change")
    }

    fn record(&self, changes: Vec<FileChange>, millis: i64) -> ChangeSetId {
        self.record_in(self.session, self.operation, changes, millis)
    }

    fn record_in(
        &self,
        session: SessionId,
        operation: OperationId,
        changes: Vec<FileChange>,
        millis: i64,
    ) -> ChangeSetId {
        let change_set = ChangeSet::new(
            self.project_id,
            session,
            operation,
            Timestamp::from_millis(millis).expect("valid timestamp"),
            changes,
        )
        .expect("valid change set");
        self.storage
            .changes()
            .record_change_set(&change_set)
            .expect("records change set")
    }

    fn selection(&self, id: ChangeSetId) -> Selection {
        Selection::ChangeSet {
            id: u64::try_from(id.get()).expect("positive id"),
        }
    }

    fn plan_undo(&self, selection: &Selection) -> UndoPlan {
        self.engine
            .plan_undo(selection, &self.root)
            .expect("plans undo")
    }

    fn plan_redo(&self, selection: &Selection) -> UndoPlan {
        self.engine
            .plan_redo(selection, &self.root)
            .expect("plans redo")
    }

    fn apply(&self, plan: &UndoPlan) -> ApplyOutcome {
        self.engine
            .apply_undo(plan, &self.root, ApplyOptions::default())
            .expect("applies undo")
    }

    fn apply_redo(&self, plan: &UndoPlan) -> ApplyOutcome {
        self.engine
            .apply_redo(plan, &self.root, ApplyOptions::default())
            .expect("applies redo")
    }

    fn history(&self) -> Vec<RecoveryOperationRecord> {
        self.engine
            .history(self.project_id, 100)
            .expect("reads history")
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("sets permissions");
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn planning_is_read_only() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"after");

    let plan = harness.plan_undo(&harness.selection(id));

    assert_eq!(plan.file_actions.len(), 1);
    let action = plan.get_action("src/app.txt").expect("action present");
    assert_eq!(action.action, FileActionType::Restore);
    assert!(!action.has_conflict);
    let after_hash = ContentHash::from_bytes(b"after");
    let before_hash = ContentHash::from_bytes(b"before");
    assert_eq!(action.current_hash.as_deref(), Some(after_hash.as_str()));
    assert_eq!(action.target_hash.as_deref(), Some(before_hash.as_str()));
    assert!(action.diff_preview.contains("-after"));
    assert!(action.diff_preview.contains("+before"));
    assert!(plan.summary.contains("1 restore"));

    // Planning must not write a file, create the lock directory or journal a row.
    assert_eq!(harness.read("src/app.txt"), b"after");
    assert!(!harness.root.join(".agentundo").exists());
    assert!(harness.history().is_empty());
}

#[test]
fn undo_and_redo_round_trip_preserves_bytes_and_executable_bit() {
    let harness = Harness::new();
    let before = b"line one\r\nline two".to_vec();
    let after = b"line one\r\nLINE TWO\r\nline three".to_vec();
    let change = harness.modified("bin/tool.sh", &before, &after, true);
    let id = harness.record(vec![change], 100);
    harness.write("bin/tool.sh", &after);
    #[cfg(unix)]
    set_mode(&harness.root.join("bin/tool.sh"), 0o755);

    let undo_plan = harness.plan_undo(&harness.selection(id));
    assert!(!undo_plan.has_conflicts());
    let undo = harness.apply(&undo_plan);
    assert_eq!(undo.result, ApplyResult::Applied, "{}", undo.message);
    assert_eq!(harness.read("bin/tool.sh"), before);
    #[cfg(unix)]
    assert_eq!(mode(&harness.root.join("bin/tool.sh")), 0o755);

    let redo_plan = harness.plan_redo(&harness.selection(id));
    assert_eq!(redo_plan.file_actions.len(), 1);
    assert!(redo_plan.summary.contains("redo"));
    let redo = harness.apply_redo(&redo_plan);
    assert_eq!(redo.result, ApplyResult::Applied, "{}", redo.message);
    assert_eq!(harness.read("bin/tool.sh"), after);
    #[cfg(unix)]
    assert_eq!(mode(&harness.root.join("bin/tool.sh")), 0o755);

    // The redo operation references the undo operation it reverts.
    let history = harness.history();
    assert_eq!(history.len(), 2);
    assert_eq!(
        history[0].kind,
        agentundo_storage::RecoveryOperationKind::Redo
    );
    assert_eq!(history[0].redo_of, Some(history[1].id));
}

#[test]
fn manual_edit_after_ai_change_is_a_conflict() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"ai-before", b"ai-after", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"ai-after");
    harness.write("src/app.txt", b"manual edit");

    let plan = harness.plan_undo(&harness.selection(id));
    assert!(plan.has_conflict_for("src/app.txt"));
    let action = plan.get_action("src/app.txt").expect("action");
    assert_eq!(action.action, FileActionType::Restore);
    assert!(action
        .conflict_reason
        .as_deref()
        .expect("reason")
        .contains("modified outside AgentUndo"));
    assert_eq!(
        action.expected_hash,
        Some(ContentHash::from_bytes(b"ai-after").to_string())
    );

    // Without an explicit resolution the conflicted file is skipped, not
    // applied: nothing is overwritten and no journal row is created.
    let skipped = harness.apply(&plan);
    assert_eq!(skipped.result, ApplyResult::Applied, "{}", skipped.message);
    assert_eq!(skipped.operation_id, None);
    assert!(skipped.message.starts_with("nothing to apply"));
    assert!(skipped.message.contains("skipped"), "{}", skipped.message);
    assert_eq!(
        skipped.file_results.get("src/app.txt"),
        Some(&FileApplyResult::Skipped)
    );
    assert_eq!(harness.read("src/app.txt"), b"manual edit");
    assert!(
        harness.history().is_empty(),
        "a skipped plan writes no journal"
    );

    let manual_hash = ContentHash::from_bytes(b"manual edit");
    let overridden = harness
        .engine
        .apply_undo(
            &plan,
            &harness.root,
            ApplyOptions {
                allow_restore_anyway: true,
                ..ApplyOptions::default()
            },
        )
        .expect("applies with explicit confirmation");

    assert_eq!(
        overridden.result,
        ApplyResult::Applied,
        "{}",
        overridden.message
    );
    assert_eq!(harness.read("src/app.txt"), b"ai-before");
    assert_eq!(
        overridden.safety_snapshots.get("src/app.txt"),
        Some(&manual_hash.to_string())
    );

    // The manual content is recoverable from the snapshot store.
    let recovered = harness
        .storage
        .snapshots()
        .expect("snapshot store")
        .read(&manual_hash)
        .expect("safety snapshot readable");
    assert_eq!(recovered, b"manual edit");

    // The journal records the safety snapshot as the expected current hash.
    let operation = &harness.history()[0];
    assert_eq!(
        operation.file_actions[0].expected_current_hash,
        Some(manual_hash)
    );
    assert_eq!(operation.status, RecoveryOperationStatus::Applied);
}

#[test]
fn multi_agent_changes_are_detected_as_conflicts() {
    let harness = Harness::new();
    let (session_a, operation_a) = harness.add_session("agent-a");
    let (session_b, operation_b) = harness.add_session("agent-b");

    let first = harness.modified("src/shared.txt", b"agent-a-before", b"agent-a-after", false);
    let first_id = harness.record_in(session_a, operation_a, vec![first], 100);

    let second = harness.modified("src/shared.txt", b"agent-a-after", b"agent-b-after", false);
    let second_id = harness.record_in(session_b, operation_b, vec![second], 200);
    harness.write("src/shared.txt", b"agent-b-after");

    // Agent A's undo cannot be applied while agent B's change is still on disk:
    // the conflicted file is skipped and left exactly as it is.
    let conflicted = harness.plan_undo(&harness.selection(first_id));
    assert!(conflicted.has_conflict_for("src/shared.txt"));
    let skipped = harness.apply(&conflicted);
    assert_eq!(skipped.result, ApplyResult::Applied, "{}", skipped.message);
    assert_eq!(
        skipped.file_results.get("src/shared.txt"),
        Some(&FileApplyResult::Skipped)
    );
    assert_eq!(harness.read("src/shared.txt"), b"agent-b-after");

    // Undoing the newer change first is safe and exact.
    let newer = harness.plan_undo(&harness.selection(second_id));
    assert!(!newer.has_conflicts());
    assert_eq!(harness.apply(&newer).result, ApplyResult::Applied);
    assert_eq!(harness.read("src/shared.txt"), b"agent-a-after");

    // Once the newer layer is gone, agent A's change can be undone too.
    let older = harness.plan_undo(&harness.selection(first_id));
    assert!(!older.has_conflicts());
    assert_eq!(harness.apply(&older).result, ApplyResult::Applied);
    assert_eq!(harness.read("src/shared.txt"), b"agent-a-before");
}

#[test]
fn applying_a_stale_plan_is_refused_without_a_journal() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"after");

    let plan = harness.plan_undo(&harness.selection(id));
    harness.write("src/app.txt", b"changed after planning");

    let outcome = harness.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Conflict);
    assert_eq!(outcome.operation_id, None);
    assert!(outcome.message.contains("stale"));
    assert_eq!(harness.read("src/app.txt"), b"changed after planning");
    assert!(harness.history().is_empty());
}

#[test]
fn idempotent_undo_is_a_noop() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"after");

    let first = harness.plan_undo(&harness.selection(id));
    assert_eq!(harness.apply(&first).result, ApplyResult::Applied);
    assert_eq!(harness.read("src/app.txt"), b"before");

    let repeated = harness.plan_undo(&harness.selection(id));
    assert!(!repeated.has_conflicts());
    assert_eq!(repeated.actionable_count(), 0);
    assert_eq!(repeated.idempotent_count(), 1);
    assert!(
        repeated
            .get_action("src/app.txt")
            .expect("action")
            .is_idempotent
    );

    let outcome = harness.apply(&repeated);
    assert_eq!(outcome.result, ApplyResult::Applied);
    assert_eq!(outcome.operation_id, None);
    assert_eq!(outcome.message, "nothing to apply");
    assert_eq!(
        outcome.file_results.get("src/app.txt"),
        Some(&FileApplyResult::Skipped)
    );
    assert_eq!(harness.read("src/app.txt"), b"before");

    // A fully idempotent plan creates no journal row.
    let history = harness.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].file_actions.len(), 1);
}

#[test]
fn redo_without_a_recorded_undo_is_empty() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"after");

    let plan = harness.plan_redo(&harness.selection(id));
    assert!(plan.file_actions.is_empty());
    assert!(plan.summary.contains("no change sets"));

    // The redo plan is empty, so applying it must not create a journal row.
    let outcome = harness.apply_redo(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied);
    assert_eq!(outcome.operation_id, None);
    assert_eq!(outcome.message, "nothing to apply");
    assert_eq!(harness.read("src/app.txt"), b"after");
    assert!(harness.history().is_empty());
}

#[cfg(unix)]
#[test]
fn rollback_restores_already_applied_files() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("a/first.txt", b"first-before", b"first-after", false),
        harness.modified("b/second.txt", b"second-before", b"second-after", false),
    ];
    let id = harness.record(changes, 100);
    harness.write("a/first.txt", b"first-after");
    harness.write("b/second.txt", b"second-after");

    let plan = harness.plan_undo(&harness.selection(id));
    assert_eq!(plan.file_actions.len(), 2);

    // Make the second destination directory read-only so its temporary file
    // cannot be created after the first file has already been restored.
    set_mode(&harness.root.join("b"), 0o500);
    let outcome = harness.apply(&plan);
    set_mode(&harness.root.join("b"), 0o755);

    assert_eq!(
        outcome.result,
        ApplyResult::RolledBack,
        "{}",
        outcome.message
    );
    assert!(outcome.message.contains("rolled back"));
    assert_eq!(harness.read("a/first.txt"), b"first-after");
    assert_eq!(harness.read("b/second.txt"), b"second-after");

    let operation = &harness.history()[0];
    assert_eq!(operation.status, RecoveryOperationStatus::RolledBack);
    assert!(operation.error_message.is_some());
}

#[test]
fn crash_recovery_classifies_target_pending_and_conflict() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("src/target.txt", b"target-before", b"target-after", false),
        harness.modified(
            "src/pending.txt",
            b"pending-before",
            b"pending-after",
            false,
        ),
        harness.modified(
            "src/conflict.txt",
            b"conflict-before",
            b"conflict-after",
            false,
        ),
    ];
    harness.record(changes, 100);
    harness.write("src/target.txt", b"target-after");
    harness.write("src/pending.txt", b"pending-after");
    harness.write("src/conflict.txt", b"conflict-after");

    let journal = harness.storage.recovery_journal();
    let mut operation_ids = Vec::new();
    for (path, before, after) in [
        (
            "src/target.txt",
            b"target-before".as_slice(),
            b"target-after".as_slice(),
        ),
        (
            "src/pending.txt",
            b"pending-before".as_slice(),
            b"pending-after".as_slice(),
        ),
        (
            "src/conflict.txt",
            b"conflict-before".as_slice(),
            b"conflict-after".as_slice(),
        ),
    ] {
        let operation = NewRecoveryOperation {
            project_id: harness.project_id,
            kind: agentundo_storage::RecoveryOperationKind::Undo,
            scope_json: "{\"kind\":\"change_set\",\"id\":1}".to_string(),
            fingerprint: "crash-test".to_string(),
            target_change_set_id: None,
            redo_of: None,
        };
        let action = NewFileAction {
            path: path.to_string(),
            action: RecoveryFileActionKind::Restore,
            expected_current_hash: Some(ContentHash::from_bytes(after)),
            target_hash: Some(ContentHash::from_bytes(before)),
        };
        let id = journal
            .create_operation_with_actions(operation, &[action])
            .expect("creates journal operation");
        journal
            .mark_status(id, RecoveryOperationStatus::Applying, None)
            .expect("marks applying");
        operation_ids.push(id);
    }

    // Simulate a crash: one file reached the target, one is untouched, one was
    // edited by hand after the operation started.
    harness.write("src/target.txt", b"target-before");
    harness.write("src/conflict.txt", b"manual after crash");

    let recovered = harness
        .engine
        .crash_recover(&harness.root)
        .expect("runs crash recovery");
    assert_eq!(recovered.len(), 3);

    let target = journal
        .get_operation(operation_ids[0])
        .expect("reads")
        .expect("present");
    assert_eq!(target.status, RecoveryOperationStatus::Applied);
    assert_eq!(
        target.file_actions[0].status,
        RecoveryFileActionStatus::Applied
    );

    let pending = journal
        .get_operation(operation_ids[1])
        .expect("reads")
        .expect("present");
    assert_eq!(pending.status, RecoveryOperationStatus::Applying);
    assert_eq!(
        pending.file_actions[0].status,
        RecoveryFileActionStatus::Pending
    );

    let conflict = journal
        .get_operation(operation_ids[2])
        .expect("reads")
        .expect("present");
    assert_eq!(conflict.status, RecoveryOperationStatus::Failed);
    assert_eq!(
        conflict.file_actions[0].status,
        RecoveryFileActionStatus::Conflict
    );
    assert!(conflict.error_message.is_some());

    // Crash recovery never writes file content.
    assert_eq!(harness.read("src/pending.txt"), b"pending-after");
    assert_eq!(harness.read("src/conflict.txt"), b"manual after crash");
}

#[cfg(unix)]
#[test]
fn symlink_leaf_and_ancestor_are_rejected() {
    let harness = Harness::new();

    // A symlinked leaf must never be followed.
    harness.write("src/real.txt", b"real content");
    std::os::unix::fs::symlink(
        harness.root.join("src/real.txt"),
        harness.root.join("src/link.txt"),
    )
    .expect("creates symlink");
    let leaf_change = harness.created("src/link.txt", b"real content", false);
    let leaf_id = harness.record(vec![leaf_change], 100);

    let leaf_plan = harness.plan_undo(&harness.selection(leaf_id));
    assert!(leaf_plan.has_conflict_for("src/link.txt"));
    assert!(leaf_plan
        .get_action("src/link.txt")
        .expect("action")
        .conflict_reason
        .as_deref()
        .expect("reason")
        .contains("symlink"));
    assert_eq!(harness.apply(&leaf_plan).result, ApplyResult::Conflict);

    // A symlinked ancestor directory is rejected even when it points inside.
    harness.write("src/real/nested.txt", b"nested content");
    std::os::unix::fs::symlink(
        harness.root.join("src/real"),
        harness.root.join("src/alias"),
    )
    .expect("creates directory symlink");
    let ancestor_change = harness.created("src/alias/nested.txt", b"nested content", false);
    let ancestor_id = harness.record(vec![ancestor_change], 200);

    let ancestor_plan = harness.plan_undo(&harness.selection(ancestor_id));
    assert!(ancestor_plan.has_conflict_for("src/alias/nested.txt"));
    assert_eq!(harness.apply(&ancestor_plan).result, ApplyResult::Conflict);

    // The links are untouched and the real files are intact.
    assert!(fs::symlink_metadata(harness.root.join("src/link.txt"))
        .expect("leaf link")
        .file_type()
        .is_symlink());
    assert_eq!(harness.read("src/real.txt"), b"real content");
    assert_eq!(harness.read("src/real/nested.txt"), b"nested content");
}

#[test]
fn project_lock_prevents_a_second_concurrent_apply() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"after");
    let plan = harness.plan_undo(&harness.selection(id));

    let lock = ProjectLock::acquire(&harness.root).expect("acquires lock");
    let error = harness
        .engine
        .apply_undo(&plan, &harness.root, ApplyOptions::default())
        .expect_err("locked project must refuse the apply");
    assert!(matches!(error, RecoveryError::JournalError { .. }));
    assert_eq!(harness.read("src/app.txt"), b"after");
    assert!(harness.history().is_empty());

    drop(lock);
    assert_eq!(harness.apply(&plan).result, ApplyResult::Applied);
    assert_eq!(harness.read("src/app.txt"), b"before");
}

#[test]
fn path_escape_is_rejected() {
    let harness = Harness::new();

    for path in ["../outside.txt", "/etc/passwd"] {
        let selection = Selection::File {
            path: path.to_string(),
        };
        let error = harness
            .engine
            .plan_undo(&selection, &harness.root)
            .expect_err("escaping selection must be rejected");
        assert!(matches!(error, RecoveryError::PathEscape { .. }));
    }

    // A crafted plan cannot make the apply step write outside the project.
    let mut plan = UndoPlan::new(
        Selection::ChangeSet { id: 1 },
        u64::try_from(harness.project_id.get()).expect("id"),
        false,
    );
    plan.file_actions.insert(
        "../outside.txt".to_string(),
        FileAction {
            path: "../outside.txt".to_string(),
            action: FileActionType::Restore,
            diff_preview: String::new(),
            has_conflict: false,
            conflict_reason: None,
            current_hash: None,
            target_hash: None,
            expected_hash: None,
            target_executable: false,
            is_idempotent: false,
        },
    );

    let outcome = harness.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Conflict);
    assert!(!harness
        .root
        .parent()
        .expect("parent")
        .join("outside.txt")
        .exists());
    assert!(harness.history().is_empty());
}

#[test]
fn fingerprint_is_stable_and_tracks_state_changes() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("src/app.txt", b"before", b"after", false),
        harness.modified("src/other.txt", b"other-before", b"other-after", false),
    ];
    let id = harness.record(changes, 100);
    harness.write("src/app.txt", b"after");
    harness.write("src/other.txt", b"other-after");
    let selection = harness.selection(id);

    let first = harness.plan_undo(&selection);
    let second = harness.plan_undo(&selection);
    assert_eq!(first.fingerprint, second.fingerprint);
    assert_eq!(
        first.fingerprint.to_string(),
        second.fingerprint.to_string()
    );
    assert!(!first.fingerprint.scope_hash.is_empty());

    // Re-applying the same plan value yields the identical fingerprint.
    let reused = first.clone();
    assert_eq!(first.fingerprint, reused.fingerprint);
    assert_eq!(
        first.fingerprint.as_string(),
        reused.fingerprint.as_string()
    );

    harness.write("src/app.txt", b"manually changed");
    let third = harness.plan_undo(&selection);
    assert_ne!(first.fingerprint, third.fingerprint);

    // A change to any other file of the plan changes the fingerprint too.
    harness.write("src/other.txt", b"other manually changed");
    let fourth = harness.plan_undo(&selection);
    assert_ne!(first.fingerprint, fourth.fingerprint);
    assert_ne!(third.fingerprint, fourth.fingerprint);

    let redo = harness.plan_redo(&selection);
    assert_ne!(first.fingerprint, redo.fingerprint);
}

#[test]
fn file_selection_only_plans_the_selected_path() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("src/a.txt", b"a-before", b"a-after", false),
        harness.modified("src/b.txt", b"b-before", b"b-after", false),
    ];
    let _id = harness.record(changes, 100);
    harness.write("src/a.txt", b"a-after");
    harness.write("src/b.txt", b"b-after");

    let plan = harness.plan_undo(&Selection::File {
        path: "src/a.txt".to_string(),
    });
    assert_eq!(plan.file_actions.len(), 1);
    assert!(plan.get_action("src/a.txt").is_some());
    assert!(plan.get_action("src/b.txt").is_none());
}

#[test]
fn history_and_status_report_operations() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"after");

    let before = harness.engine.status(harness.project_id).expect("status");
    assert_eq!(before.total(), 0);
    assert!(before.latest.is_none());

    let plan = harness.plan_undo(&harness.selection(id));
    let outcome = harness.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied);

    let history = harness.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, RecoveryOperationStatus::Applied);
    assert_eq!(history[0].file_actions.len(), 1);

    let status = harness.engine.status(harness.project_id).expect("status");
    assert_eq!(status.applied, 1);
    assert_eq!(status.total(), 1);
    assert_eq!(
        status.latest.as_ref().map(|record| record.id),
        Some(history[0].id)
    );
}

#[test]
fn created_and_deleted_files_round_trip() {
    let harness = Harness::new();
    let changes = vec![
        harness.created("src/new.txt", b"created by agent", true),
        harness.snapshot_deleted("src/gone.txt", b"deleted by agent", false),
    ];
    let id = harness.record(changes, 100);
    harness.write("src/new.txt", b"created by agent");
    harness.write("src/gone.txt", b"deleted by agent");
    fs::remove_file(harness.root.join("src/gone.txt")).expect("removes deleted file");

    // Undo: remove the created file and restore the deleted one.
    let undo = harness.plan_undo(&harness.selection(id));
    assert!(!undo.has_conflicts(), "{:?}", undo.conflicts);
    assert_eq!(
        undo.get_action("src/new.txt").expect("action").action,
        FileActionType::Delete
    );
    assert_eq!(
        undo.get_action("src/gone.txt").expect("action").action,
        FileActionType::Restore
    );
    let outcome = harness.apply(&undo);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert!(!harness.root.join("src/new.txt").exists());
    assert_eq!(harness.read("src/gone.txt"), b"deleted by agent");

    // Redo: recreate the created file and delete the restored one.
    let redo = harness.plan_redo(&harness.selection(id));
    assert!(!redo.has_conflicts());
    let outcome = harness.apply_redo(&redo);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(harness.read("src/new.txt"), b"created by agent");
    assert!(!harness.root.join("src/gone.txt").exists());
}

#[test]
fn engine_config_can_be_replaced() {
    let harness = Harness::new();
    let mut engine = RecoveryEngine::new(&harness.storage).expect("engine");
    assert!(engine.config().detect_symlinks);
    assert_eq!(engine.config().max_file_size, 10 * 1024 * 1024);

    engine.set_config(EngineConfig {
        detect_symlinks: false,
        max_file_size: 1024,
        preserve_permissions: false,
        enable_crash_recovery: false,
        preview_context_lines: 1,
    });
    assert!(!engine.config().detect_symlinks);
    assert_eq!(engine.config().max_file_size, 1024);

    // Crash recovery is disabled through configuration.
    assert!(engine
        .crash_recover(&harness.root)
        .expect("disabled recovery is a no-op")
        .is_empty());

    let replaced = engine.with_config(EngineConfig::default());
    assert!(replaced.config().enable_crash_recovery);
}

#[test]
fn empty_selection_plan_has_a_summary_and_no_actions() {
    let harness = Harness::new();
    let plan = harness.plan_undo(&Selection::Agent {
        name: "unknown-agent".to_string(),
    });
    assert!(plan.file_actions.is_empty());
    assert!(plan.summary.contains("0 change set(s)"));
}

// Compile-time helper kept close to the tests so a changed `FileAction` shape
// cannot silently break crafted plans.

/// A plan with one conflicted file and one clean file, plus the conflicted path.
fn conflicted_and_clean_plan(harness: &Harness) -> (UndoPlan, String) {
    let changes = vec![
        harness.modified(
            "src/conflicted.txt",
            b"conflicted-before",
            b"conflicted-after",
            false,
        ),
        harness.modified("src/clean.txt", b"clean-before", b"clean-after", false),
    ];
    let id = harness.record(changes, 100);
    harness.write("src/conflicted.txt", b"manual edit");
    harness.write("src/clean.txt", b"clean-after");

    let plan = harness.plan_undo(&harness.selection(id));
    assert!(plan.has_conflict_for("src/conflicted.txt"));
    assert!(!plan.has_conflict_for("src/clean.txt"));
    (plan, "src/conflicted.txt".to_string())
}

#[test]
fn per_file_keep_current_skips_only_that_file() {
    let harness = Harness::new();
    let (plan, conflicted) = conflicted_and_clean_plan(&harness);

    let outcome = harness
        .engine
        .apply_undo(
            &plan,
            &harness.root,
            ApplyOptions {
                overrides: BTreeMap::from([(conflicted.clone(), ConflictOption::KeepCurrent)]),
                ..ApplyOptions::default()
            },
        )
        .expect("applies the plan");

    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(
        outcome.file_results.get(&conflicted),
        Some(&FileApplyResult::Skipped)
    );
    assert_eq!(
        outcome.file_results.get("src/clean.txt"),
        Some(&FileApplyResult::Applied)
    );
    // The kept file is untouched, the clean file was restored.
    assert_eq!(harness.read(&conflicted), b"manual edit");
    assert_eq!(harness.read("src/clean.txt"), b"clean-before");

    // Only the applied file is journaled.
    let history = harness.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].file_actions.len(), 1);
    assert_eq!(history[0].file_actions[0].path, "src/clean.txt");
}

#[test]
fn a_conflicted_file_without_an_override_is_skipped_and_others_apply() {
    let harness = Harness::new();
    let (plan, conflicted) = conflicted_and_clean_plan(&harness);

    let outcome = harness.apply(&plan);

    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(
        outcome.file_results.get(&conflicted),
        Some(&FileApplyResult::Skipped)
    );
    assert_eq!(harness.read(&conflicted), b"manual edit");
    assert_eq!(harness.read("src/clean.txt"), b"clean-before");
    assert!(outcome.message.contains("skipped"), "{}", outcome.message);
}

#[test]
fn restore_anyway_never_deletes_a_conflicted_file() {
    let harness = Harness::new();
    let change = harness.created("src/created.txt", b"created by agent", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/created.txt", b"edited after the agent");

    let plan = harness.plan_undo(&harness.selection(id));
    let action = plan.get_action("src/created.txt").expect("action");
    assert_eq!(action.action, FileActionType::Delete);
    assert!(action.has_conflict);

    let explicit = ApplyOptions {
        overrides: BTreeMap::from([("src/created.txt".to_string(), ConflictOption::RestoreAnyway)]),
        ..ApplyOptions::default()
    };
    let global = ApplyOptions {
        allow_restore_anyway: true,
        ..ApplyOptions::default()
    };

    for options in [explicit, global] {
        let outcome = harness
            .engine
            .apply_undo(&plan, &harness.root, options)
            .expect("applies the plan");

        assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
        assert_eq!(
            outcome.file_results.get("src/created.txt"),
            Some(&FileApplyResult::Skipped)
        );
        assert!(
            outcome.message.contains("not deleted"),
            "{}",
            outcome.message
        );
        // A kept file needs no safety snapshot, and the plan journals nothing.
        assert!(outcome.safety_snapshots.is_empty());
        assert_eq!(outcome.operation_id, None);
        assert_eq!(harness.read("src/created.txt"), b"edited after the agent");
    }

    assert!(harness.history().is_empty());
}

#[test]
fn explicit_abort_aborts_the_whole_plan() {
    let harness = Harness::new();
    let (plan, conflicted) = conflicted_and_clean_plan(&harness);

    let outcome = harness
        .engine
        .apply_undo(
            &plan,
            &harness.root,
            ApplyOptions {
                overrides: BTreeMap::from([(conflicted.clone(), ConflictOption::Abort)]),
                ..ApplyOptions::default()
            },
        )
        .expect("refuses the plan");

    assert_eq!(outcome.result, ApplyResult::Conflict);
    assert_eq!(outcome.operation_id, None);
    assert!(outcome.message.contains(&conflicted), "{}", outcome.message);
    // Nothing was written, including the file that had no conflict.
    assert_eq!(harness.read(&conflicted), b"manual edit");
    assert_eq!(harness.read("src/clean.txt"), b"clean-after");
    assert!(harness.history().is_empty());
}

#[test]
fn fingerprint_mismatch_refuses_the_apply() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after", false);
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"after");

    let plan = harness.plan_undo(&harness.selection(id));

    let stale = harness
        .engine
        .apply_undo(
            &plan,
            &harness.root,
            ApplyOptions {
                expected_fingerprint: Some("sha256:reviewed-a-different-plan".to_string()),
                ..ApplyOptions::default()
            },
        )
        .expect("refuses the apply");

    assert_eq!(stale.result, ApplyResult::Conflict);
    assert_eq!(stale.operation_id, None);
    assert!(
        stale.message.contains("preview it again"),
        "{}",
        stale.message
    );
    assert!(stale.file_results.is_empty());
    assert_eq!(harness.read("src/app.txt"), b"after");
    assert!(harness.history().is_empty());
    assert!(
        !harness.root.join(".agentundo").exists(),
        "a refused fingerprint mismatch must not take the project lock"
    );

    let accepted = harness
        .engine
        .apply_undo(
            &plan,
            &harness.root,
            ApplyOptions {
                expected_fingerprint: Some(plan.fingerprint.to_string()),
                ..ApplyOptions::default()
            },
        )
        .expect("applies the reviewed plan");
    assert_eq!(
        accepted.result,
        ApplyResult::Applied,
        "{}",
        accepted.message
    );
    assert_eq!(harness.read("src/app.txt"), b"before");
}

#[test]
fn crash_recovery_refuses_while_the_project_is_locked() {
    let harness = Harness::new();
    harness.write("src/pending.txt", b"pending-after");
    let before_hash = harness.snapshot_state(b"pending-before", false).hash;
    let after_hash = harness.snapshot_state(b"pending-after", false).hash;

    let journal = harness.storage.recovery_journal();
    let operation = NewRecoveryOperation {
        project_id: harness.project_id,
        kind: agentundo_storage::RecoveryOperationKind::Undo,
        scope_json: "{\"kind\":\"change_set\",\"id\":1}".to_string(),
        fingerprint: "crash-lock-test".to_string(),
        target_change_set_id: None,
        redo_of: None,
    };
    let action = NewFileAction {
        path: "src/pending.txt".to_string(),
        action: RecoveryFileActionKind::Restore,
        expected_current_hash: Some(after_hash.clone()),
        target_hash: Some(before_hash.clone()),
    };
    let id = journal
        .create_operation_with_actions(operation, &[action])
        .expect("creates journal operation");
    journal
        .mark_status(id, RecoveryOperationStatus::Applying, None)
        .expect("marks applying");

    let lock = ProjectLock::acquire(&harness.root).expect("acquires the project lock");
    let error = harness
        .engine
        .crash_recover(&harness.root)
        .expect_err("crash recovery must not run beside a live operation");
    assert!(matches!(error, RecoveryError::Failed { .. }), "{error:?}");
    assert!(error.to_string().contains("locked"), "{error}");

    let untouched = journal.get_operation(id).expect("reads").expect("present");
    assert_eq!(untouched.status, RecoveryOperationStatus::Applying);
    assert_eq!(
        untouched.file_actions[0].status,
        RecoveryFileActionStatus::Pending
    );

    drop(lock);
    let recovered = harness
        .engine
        .crash_recover(&harness.root)
        .expect("runs crash recovery after the lock is released");
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].id, id);
    assert_eq!(recovered[0].status, RecoveryOperationStatus::Applying);
}

#[test]
fn a_journal_write_failure_rolls_the_batch_back() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("a/first.txt", b"first-before", b"first-after", false),
        harness.modified("b/second.txt", b"second-before", b"second-after", false),
    ];
    let id = harness.record(changes, 100);
    harness.write("a/first.txt", b"first-after");
    harness.write("b/second.txt", b"second-after");

    // Fault injection through the public database handle: a trigger makes the
    // per-file journal update of the second file fail while the first one is
    // already written to disk.
    harness
        .storage
        .database()
        .with_connection(|connection| {
            connection.execute_batch(
                "CREATE TRIGGER injected_journal_failure
                 BEFORE UPDATE ON recovery_file_actions
                 WHEN NEW.path = 'b/second.txt'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected journal failure');
                 END;",
            )?;
            Ok(())
        })
        .expect("installs the fault injection trigger");

    let plan = harness.plan_undo(&harness.selection(id));
    let outcome = harness.apply(&plan);

    assert!(
        matches!(
            outcome.result,
            ApplyResult::RolledBack | ApplyResult::Failed
        ),
        "{}",
        outcome.message
    );
    assert!(outcome.message.contains("journal"), "{}", outcome.message);
    // Both files hold their original bytes again.
    assert_eq!(harness.read("a/first.txt"), b"first-after");
    assert_eq!(harness.read("b/second.txt"), b"second-after");

    let operation = &harness.history()[0];
    assert_eq!(operation.status, RecoveryOperationStatus::RolledBack);
}

#[test]
fn empty_plan_creates_no_journal_row() {
    let harness = Harness::new();
    let plan = harness.plan_undo(&Selection::Agent {
        name: "unknown-agent".to_string(),
    });
    assert!(plan.file_actions.is_empty());

    let outcome = harness.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied);
    assert_eq!(outcome.operation_id, None);
    assert_eq!(outcome.message, "nothing to apply");
    assert!(outcome.file_results.is_empty());
    assert!(harness.history().is_empty());
    assert_eq!(
        harness
            .engine
            .status(harness.project_id)
            .expect("status")
            .total(),
        0
    );
}

#[test]
fn file_selection_normalizes_the_scope() {
    let harness = Harness::new();
    let change = harness.modified("src/a.txt", b"a-before", b"a-after", false);
    harness.record(vec![change], 100);
    harness.write("src/a.txt", b"a-after");

    let plain = harness.plan_undo(&Selection::File {
        path: "src/a.txt".to_string(),
    });
    let dotted = harness.plan_undo(&Selection::File {
        path: "./src/./a.txt".to_string(),
    });

    assert_eq!(plain.file_actions, dotted.file_actions);
    assert_eq!(plain.fingerprint, dotted.fingerprint);
    assert_eq!(
        plain.fingerprint.as_string(),
        dotted.fingerprint.as_string()
    );
    // The planned scope itself is normalized as well.
    assert_eq!(plain.selection, dotted.selection);
    assert_eq!(
        plain.selection,
        Selection::File {
            path: "src/a.txt".to_string()
        }
    );

    // The public constructor normalizes, and still rejects escaping paths.
    assert_eq!(
        Selection::file_scope("./src/a.txt").expect("normalizes"),
        Selection::File {
            path: "src/a.txt".to_string()
        }
    );
    assert!(matches!(
        Selection::file_scope("../outside.txt"),
        Err(RecoveryError::PathEscape { .. })
    ));
}
