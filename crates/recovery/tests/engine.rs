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
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

use agentundo_core::{
    ChangeSet, ChangeSetId, ContentHash, FileChange, FileState, OperationId, ProjectId,
    ProjectRepository, SessionId, SnapshotStore, Timestamp,
};
use agentundo_recovery::{
    ApplyOptions, ApplyOutcome, ApplyResult, ConflictOption, EngineConfig, FileAction,
    FileActionType, FileApplyResult, PlanFingerprint, RecoveryEngine, RecoveryError, Selection,
    UndoPlan,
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

    /// Adds a session with the P3-8A tracking context (parent and task ref).
    fn add_tracked_session(
        &self,
        agent: &str,
        parent: Option<SessionId>,
        task_ref: Option<&str>,
    ) -> (SessionId, OperationId) {
        let changes = self.storage.changes();
        let session = changes
            .record_session_with_tracking(
                self.project_id,
                Some(agent),
                None,
                parent,
                task_ref,
                Timestamp::now(),
            )
            .expect("records tracked session");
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

    /// Builds a [`FileState`] with real permission bits; `None` keeps the legacy
    /// record that carries no mode.
    fn state(&self, bytes: &[u8], executable: bool, mode_bits: Option<u32>) -> FileState {
        let stored = self
            .storage
            .snapshots()
            .expect("snapshot store")
            .store_bytes(bytes)
            .expect("stores snapshot");
        let state = FileState::new(
            stored.hash,
            u64::try_from(bytes.len()).expect("size fits"),
            executable,
        );
        match mode_bits {
            Some(mode_bits) => state.with_mode(mode_bits),
            None => state,
        }
    }

    fn modified_state(&self, path: &str, before: FileState, after: FileState) -> FileChange {
        FileChange::modified(path, before, after).expect("valid modified change")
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
    // The recorded states are legacy states without explicit bits. The file on
    // disk is 0o755, so the legacy rule keeps those bits on undo and redo.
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
    // An operation may own only one change set, so the second recording uses
    // its own session and operation.
    let (ancestor_session, ancestor_operation) = harness.add_session("codex");
    let ancestor_id = harness.record_in(
        ancestor_session,
        ancestor_operation,
        vec![ancestor_change],
        200,
    );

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
            target_mode: None,
            is_idempotent: false,
            merge: None,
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

/// Returns a copy of a plan with one file's target mode replaced, recomputing
/// the fingerprint exactly as the planner does.
fn plan_with_target_mode(plan: &UndoPlan, path: &str, mode: Option<u32>) -> UndoPlan {
    let mut copy = plan.clone();
    copy.file_actions
        .get_mut(path)
        .expect("planned action")
        .target_mode = mode;
    copy.fingerprint = PlanFingerprint::compute(&copy.selection, &copy.file_actions, copy.is_redo);
    copy
}

#[test]
fn fingerprint_binds_the_target_mode() {
    let harness = Harness::new();
    let change = harness.modified_state(
        "config/.env",
        harness.state(b"token=before", false, Some(0o600)),
        harness.state(b"token=after", false, Some(0o600)),
    );
    let id = harness.record(vec![change], 100);
    harness.write("config/.env", b"token=after");

    let plan = harness.plan_undo(&harness.selection(id));
    assert_eq!(
        plan.get_action("config/.env").expect("action").target_mode,
        Some(0o600)
    );
    let reviewed = plan.fingerprint.clone();

    // Identical plans apart from the recorded permission bits must not share a
    // fingerprint: widening 0o600 to 0o644, and dropping the mode entirely
    // (legacy record), both change the reviewed value.
    let wider = plan_with_target_mode(&plan, "config/.env", Some(0o644));
    let legacy = plan_with_target_mode(&plan, "config/.env", None);
    assert_ne!(reviewed, wider.fingerprint);
    assert_ne!(reviewed, legacy.fingerprint);
    assert_ne!(wider.fingerprint, legacy.fingerprint);
    assert_ne!(
        reviewed.as_string(),
        wider.fingerprint.as_string(),
        "the truncated display form must change too"
    );

    // Stability: the same plan content computed twice is identical.
    let stable = plan_with_target_mode(&plan, "config/.env", Some(0o600));
    assert_eq!(reviewed, stable.fingerprint);
    assert_eq!(reviewed.as_string(), stable.fingerprint.as_string());

    // Canonical encoding: the encoder masks to 0o7777, so file-type bits that
    // leak into the value cannot fork the fingerprint from its masked form.
    let masked = plan_with_target_mode(&plan, "config/.env", Some(0o600));
    let unmasked = plan_with_target_mode(&plan, "config/.env", Some(0o10_0600));
    assert_eq!(masked.fingerprint, unmasked.fingerprint);
    // A setuid bit is a real recorded permission value (0o7777 includes 0o4000)
    // and must stay distinguishable from the plain executable mode.
    assert_ne!(
        plan_with_target_mode(&plan, "config/.env", Some(0o4755)).fingerprint,
        plan_with_target_mode(&plan, "config/.env", Some(0o755)).fingerprint
    );
}

/// Returns a copy of a plan with one file's executable bit replaced, recomputing
/// the fingerprint exactly as the planner does.
fn plan_with_target_executable(plan: &UndoPlan, path: &str, executable: bool) -> UndoPlan {
    let mut copy = plan.clone();
    copy.file_actions
        .get_mut(path)
        .expect("planned action")
        .target_executable = executable;
    copy.fingerprint = PlanFingerprint::compute(&copy.selection, &copy.file_actions, copy.is_redo);
    copy
}

#[test]
fn fingerprint_binds_the_target_executable_bit() {
    let harness = Harness::new();
    let change = harness.modified_state(
        "bin/tool.sh",
        harness.state(b"#!/bin/sh\n", true, None),
        harness.state(b"#!/bin/sh\necho hi\n", true, None),
    );
    let id = harness.record(vec![change], 100);
    harness.write("bin/tool.sh", b"#!/bin/sh\necho hi\n");

    let plan = harness.plan_undo(&harness.selection(id));
    assert!(
        plan.get_action("bin/tool.sh")
            .expect("action")
            .target_executable,
        "the recorded target is executable"
    );
    let reviewed = plan.fingerprint.clone();

    // A plan that only differs in the executable bit must not share a
    // fingerprint: the approval binds the reviewed bit as well as the content.
    let plain = plan_with_target_executable(&plan, "bin/tool.sh", false);
    assert_ne!(reviewed, plain.fingerprint);
    assert_ne!(
        reviewed.as_string(),
        plain.fingerprint.as_string(),
        "the truncated display form must change too"
    );

    // Stability and canonical encoding: the same value computed twice is
    // identical, and the encoder has exactly one form per value.
    let stable = plan_with_target_executable(&plan, "bin/tool.sh", true);
    assert_eq!(reviewed, stable.fingerprint);
    assert_eq!(reviewed.as_string(), stable.fingerprint.as_string());
    assert_eq!(
        plan_with_target_executable(&plan, "bin/tool.sh", false).fingerprint,
        plain.fingerprint
    );
}

#[cfg(unix)]
#[test]
fn apply_binds_the_confirmation_to_the_target_mode() {
    let harness = Harness::new();
    let change = harness.modified_state(
        "config/.env",
        harness.state(b"token=before", false, Some(0o600)),
        harness.state(b"token=after", false, Some(0o600)),
    );
    let id = harness.record(vec![change], 100);
    harness.write("config/.env", b"token=after");

    let plan = harness.plan_undo(&harness.selection(id));
    let approved = plan.fingerprint.as_string();

    // A tampered preview that would restore wider bits re-computes a different
    // fingerprint, so the reviewed approval no longer authorises it.
    let widened = plan_with_target_mode(&plan, "config/.env", Some(0o644));
    assert_ne!(approved, widened.fingerprint.as_string());
    let refused = harness
        .engine
        .apply_undo(
            &widened,
            &harness.root,
            ApplyOptions {
                expected_fingerprint: Some(approved.clone()),
                ..ApplyOptions::default()
            },
        )
        .expect("refuses without an engine error");
    assert_eq!(refused.result, ApplyResult::Conflict);
    assert_eq!(refused.operation_id, None);
    assert_eq!(harness.read("config/.env"), b"token=after");
    assert!(harness.history().is_empty());

    // The reviewed plan still applies under its own fingerprint.
    set_mode(&harness.root.join("config/.env"), 0o644);
    let applied = harness
        .engine
        .apply_undo(
            &plan,
            &harness.root,
            ApplyOptions {
                expected_fingerprint: Some(approved),
                ..ApplyOptions::default()
            },
        )
        .expect("applies the reviewed plan");
    assert_eq!(applied.result, ApplyResult::Applied, "{}", applied.message);
    assert_eq!(harness.read("config/.env"), b"token=before");
    assert_eq!(mode(&harness.root.join("config/.env")), 0o600);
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

    // The applied file and the kept file are both journaled: the kept one as a
    // conflict, so the operation never looks like a complete undo.
    let history = harness.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].file_actions.len(), 2);
    let clean = history[0]
        .file_actions
        .iter()
        .find(|action| action.path == "src/clean.txt")
        .expect("applied action is journaled");
    assert_eq!(clean.status, RecoveryFileActionStatus::Applied);
    let kept = history[0]
        .file_actions
        .iter()
        .find(|action| action.path == conflicted)
        .expect("kept action is journaled");
    assert_eq!(kept.status, RecoveryFileActionStatus::Conflict);
    assert!(kept
        .conflict_reason
        .as_deref()
        .unwrap_or_default()
        .contains("current content kept"));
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

// ---------------------------------------------------------------------------
// M5: the recorded permission bits drive the restore, never a fixed 0o644/0o755.
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn recorded_private_mode_is_restored_without_widening() {
    let harness = Harness::new();
    let before = harness.state(b"token=before", false, Some(0o600));
    let after = harness.state(b"token=after", false, Some(0o600));
    let change = harness.modified_state("config/.env", before, after);
    let id = harness.record(vec![change], 100);
    harness.write("config/.env", b"token=after");
    // The agent (or the user) left the file readable by group/other.
    set_mode(&harness.root.join("config/.env"), 0o644);

    let plan = harness.plan_undo(&harness.selection(id));
    let action = plan.get_action("config/.env").expect("action");
    assert_eq!(action.target_mode, Some(0o600));

    let undo = harness.apply(&plan);
    assert_eq!(undo.result, ApplyResult::Applied, "{}", undo.message);
    assert_eq!(harness.read("config/.env"), b"token=before");
    assert_eq!(mode(&harness.root.join("config/.env")), 0o600);

    // Redo restores the same recorded 0o600 for the after state.
    let redo = harness.plan_redo(&harness.selection(id));
    assert_eq!(
        redo.get_action("config/.env").expect("action").target_mode,
        Some(0o600)
    );
    let redone = harness.apply_redo(&redo);
    assert_eq!(redone.result, ApplyResult::Applied, "{}", redone.message);
    assert_eq!(harness.read("config/.env"), b"token=after");
    assert_eq!(mode(&harness.root.join("config/.env")), 0o600);
}

#[cfg(unix)]
#[test]
fn recorded_executable_mode_is_applied_and_setuid_is_dropped() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified_state(
            "bin/tool.sh",
            harness.state(b"#!/bin/sh\nexit 0\n", true, Some(0o755)),
            harness.state(b"#!/bin/sh\nexit 1\n", true, Some(0o755)),
        ),
        harness.modified_state(
            "bin/privileged.sh",
            harness.state(b"#!/bin/sh\nprivileged\n", true, Some(0o4755)),
            harness.state(b"#!/bin/sh\nprivileged v2\n", true, Some(0o4755)),
        ),
    ];
    let id = harness.record(changes, 100);
    harness.write("bin/tool.sh", b"#!/bin/sh\nexit 1\n");
    harness.write("bin/privileged.sh", b"#!/bin/sh\nprivileged v2\n");
    set_mode(&harness.root.join("bin/tool.sh"), 0o644);
    set_mode(&harness.root.join("bin/privileged.sh"), 0o644);

    let plan = harness.plan_undo(&harness.selection(id));
    assert_eq!(
        plan.get_action("bin/tool.sh").expect("action").target_mode,
        Some(0o755)
    );
    assert_eq!(
        plan.get_action("bin/privileged.sh")
            .expect("action")
            .target_mode,
        Some(0o4755)
    );

    let outcome = harness.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(harness.read("bin/tool.sh"), b"#!/bin/sh\nexit 0\n");
    assert_eq!(mode(&harness.root.join("bin/tool.sh")), 0o755);
    // A recorded setuid bit is deliberately not re-created.
    assert_eq!(mode(&harness.root.join("bin/privileged.sh")), 0o755);
}

#[cfg(unix)]
#[test]
fn legacy_record_keeps_the_existing_permission_bits() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("a/private.txt", b"private before", b"private after", false),
        harness.modified("a/shared.txt", b"shared before", b"shared after", false),
    ];
    let id = harness.record(changes, 100);
    harness.write("a/private.txt", b"private after");
    harness.write("a/shared.txt", b"shared after");
    set_mode(&harness.root.join("a/private.txt"), 0o600);
    set_mode(&harness.root.join("a/shared.txt"), 0o640);

    let plan = harness.plan_undo(&harness.selection(id));
    // Both states are legacy records without bits.
    assert_eq!(
        plan.get_action("a/private.txt")
            .expect("action")
            .target_mode,
        None
    );
    assert_eq!(
        plan.get_action("a/shared.txt").expect("action").target_mode,
        None
    );

    let outcome = harness.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    // Content is restored and the bits are neither widened nor narrowed.
    assert_eq!(harness.read("a/private.txt"), b"private before");
    assert_eq!(mode(&harness.root.join("a/private.txt")), 0o600);
    assert_eq!(harness.read("a/shared.txt"), b"shared before");
    assert_eq!(mode(&harness.root.join("a/shared.txt")), 0o640);
}

#[cfg(unix)]
#[test]
fn legacy_restore_of_an_absent_path_uses_a_private_default() {
    let harness = Harness::new();
    let changes = vec![
        harness.created("src/plain.txt", b"plain body", false),
        harness.created("src/tool.sh", b"#!/bin/sh\necho tool\n", true),
    ];
    let id = harness.record(changes, 100);
    harness.write("src/plain.txt", b"plain body");
    harness.write("src/tool.sh", b"#!/bin/sh\necho tool\n");

    // Undo removes both created files.
    let undo = harness.plan_undo(&harness.selection(id));
    assert_eq!(
        harness.apply(&undo).result,
        ApplyResult::Applied,
        "undo must remove the created files"
    );
    assert!(!harness.root.join("src/plain.txt").exists());
    assert!(!harness.root.join("src/tool.sh").exists());

    // Redo recreates them at absent paths from a legacy (bit-less) record.
    let redo = harness.plan_redo(&harness.selection(id));
    assert_eq!(
        redo.get_action("src/plain.txt")
            .expect("action")
            .target_mode,
        None
    );
    assert!(
        !redo
            .get_action("src/plain.txt")
            .expect("action")
            .target_executable
    );
    assert!(
        redo.get_action("src/tool.sh")
            .expect("action")
            .target_executable
    );

    let outcome = harness.apply_redo(&redo);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(harness.read("src/plain.txt"), b"plain body");
    assert_eq!(mode(&harness.root.join("src/plain.txt")), 0o600);
    assert_eq!(harness.read("src/tool.sh"), b"#!/bin/sh\necho tool\n");
    assert_eq!(mode(&harness.root.join("src/tool.sh")), 0o700);
}

#[cfg(unix)]
#[test]
fn legacy_restore_to_an_absent_path_creates_private_defaults() {
    let harness = Harness::new();
    // Legacy records: no permission bits, so the absent path fallback decides.
    let changes = vec![
        harness.modified_state(
            "legacy/plain.txt",
            harness.state(b"plain", false, None),
            harness.state(b"plain after", false, None),
        ),
        harness.modified_state(
            "legacy/tool.sh",
            harness.state(b"tool", true, None),
            harness.state(b"tool after", true, None),
        ),
    ];
    let id = harness.record(changes, 100);
    // Both files were deleted outside AgentUndo: the undo target is absent while
    // its parent directory still exists.
    harness.write("legacy/plain.txt", b"plain after");
    harness.write("legacy/tool.sh", b"tool after");
    for path in ["legacy/plain.txt", "legacy/tool.sh"] {
        fs::remove_file(harness.root.join(path)).expect("deletes the file outside AgentUndo");
    }
    let plan = harness.plan_undo(&harness.selection(id));
    for path in ["legacy/plain.txt", "legacy/tool.sh"] {
        let action = plan.get_action(path).expect("action");
        assert_eq!(action.target_mode, None, "{path} stays a legacy record");
        assert!(action.has_conflict, "{path} must be reported as a conflict");
    }

    let outcome = harness
        .engine
        .apply_undo(
            &plan,
            &harness.root,
            ApplyOptions {
                overrides: BTreeMap::from([
                    (
                        "legacy/plain.txt".to_string(),
                        ConflictOption::RestoreAnyway,
                    ),
                    ("legacy/tool.sh".to_string(), ConflictOption::RestoreAnyway),
                ]),
                ..ApplyOptions::default()
            },
        )
        .expect("applies the overridden conflicts");
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);

    // The real filesystem proves the legacy default: a plain file becomes 0o600
    // and an executable one 0o700, never a world readable 0o644/0o755.
    assert_eq!(harness.read("legacy/plain.txt"), b"plain");
    assert_eq!(mode(&harness.root.join("legacy/plain.txt")), 0o600);
    assert_eq!(harness.read("legacy/tool.sh"), b"tool");
    assert_eq!(mode(&harness.root.join("legacy/tool.sh")), 0o700);
}

#[cfg(unix)]
#[test]
fn rollback_restores_the_previous_permission_bits() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("a/first.txt", b"first-before", b"first-after", false),
        harness.modified("b/second.txt", b"second-before", b"second-after", false),
    ];
    let id = harness.record(changes, 100);
    harness.write("a/first.txt", b"first-after");
    harness.write("b/second.txt", b"second-after");
    set_mode(&harness.root.join("a/first.txt"), 0o640);
    set_mode(&harness.root.join("b/second.txt"), 0o600);

    // The same fault injection as `a_journal_write_failure_rolls_the_batch_back`:
    // the first file is already rewritten when the journal update of the second
    // file fails, so the rollback must put the pre-operation bits back.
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

    assert_eq!(harness.read("a/first.txt"), b"first-after");
    assert_eq!(mode(&harness.root.join("a/first.txt")), 0o640);
    assert_eq!(harness.read("b/second.txt"), b"second-after");
    assert_eq!(mode(&harness.root.join("b/second.txt")), 0o600);
}

#[cfg(unix)]
#[test]
fn a_recorded_mode_without_owner_read_is_applied_and_still_succeeds() {
    let harness = Harness::new();
    // The recorded target mode is `0o000`: the destination becomes unreadable
    // for its own owner the moment the restore is complete.
    let change = harness.modified_state(
        "src/secret.txt",
        harness.state(b"before", false, Some(0o000)),
        harness.state(b"after", false, Some(0o600)),
    );
    let id = harness.record(vec![change], 100);
    harness.write("src/secret.txt", b"after");
    set_mode(&harness.root.join("src/secret.txt"), 0o600);

    let plan = harness.plan_undo(&harness.selection(id));
    let outcome = harness.apply(&plan);

    // A correct restore must not be reported as a verification failure just
    // because the destination can no longer be read back.
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(
        outcome.file_results.get("src/secret.txt"),
        Some(&FileApplyResult::Applied)
    );
    assert_eq!(mode(&harness.root.join("src/secret.txt")), 0o000);

    // Restore access only to prove the bytes: the content was verified before
    // the rename, while the staged file was still `0o600`.
    set_mode(&harness.root.join("src/secret.txt"), 0o600);
    assert_eq!(harness.read("src/secret.txt"), b"before");

    let operation = &harness.history()[0];
    assert_eq!(operation.status, RecoveryOperationStatus::Applied);
}

#[cfg(unix)]
#[test]
fn a_failed_write_leaves_no_temp_file_and_keeps_the_destination_bits() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("a/first.txt", b"first-before", b"first-after", false),
        harness.modified("b/second.txt", b"second-before", b"second-after", false),
    ];
    let id = harness.record(changes, 100);
    harness.write("a/first.txt", b"first-after");
    harness.write("b/second.txt", b"second-after");
    set_mode(&harness.root.join("a/first.txt"), 0o600);
    set_mode(&harness.root.join("b/second.txt"), 0o640);

    // A read-only directory makes the atomic write of the second file fail.
    set_mode(&harness.root.join("b"), 0o500);
    let plan = harness.plan_undo(&harness.selection(id));
    let outcome = harness.apply(&plan);
    set_mode(&harness.root.join("b"), 0o755);

    assert_eq!(
        outcome.result,
        ApplyResult::RolledBack,
        "{}",
        outcome.message
    );

    for directory in ["a", "b"] {
        let leftovers: Vec<String> = fs::read_dir(harness.root.join(directory))
            .expect("reads the directory")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".agentundo-tmp-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "leftover temp files in {directory}: {leftovers:?}"
        );
    }
    // The destination that could not be written keeps its content and bits.
    assert_eq!(harness.read("b/second.txt"), b"second-after");
    assert_eq!(mode(&harness.root.join("b/second.txt")), 0o640);
    // The rolled-back file was restored to its pre-operation bits.
    assert_eq!(harness.read("a/first.txt"), b"first-after");
    assert_eq!(mode(&harness.root.join("a/first.txt")), 0o600);
}

#[cfg(unix)]
#[test]
fn undo_and_redo_leave_the_parent_directory_mode_untouched() {
    let harness = Harness::new();
    let change = harness.modified_state(
        "nested/dir/file.txt",
        harness.state(b"before", false, Some(0o600)),
        harness.state(b"after", false, Some(0o600)),
    );
    let id = harness.record(vec![change], 100);
    harness.write("nested/dir/file.txt", b"after");
    set_mode(&harness.root.join("nested/dir/file.txt"), 0o600);
    set_mode(&harness.root.join("nested/dir"), 0o750);

    let undo = harness.plan_undo(&harness.selection(id));
    assert_eq!(harness.apply(&undo).result, ApplyResult::Applied);
    assert_eq!(mode(&harness.root.join("nested/dir")), 0o750);
    assert_eq!(mode(&harness.root.join("nested/dir/file.txt")), 0o600);

    let redo = harness.plan_redo(&harness.selection(id));
    assert_eq!(harness.apply_redo(&redo).result, ApplyResult::Applied);
    assert_eq!(mode(&harness.root.join("nested/dir")), 0o750);
    assert_eq!(mode(&harness.root.join("nested/dir/file.txt")), 0o600);
}

#[cfg(unix)]
#[test]
fn disabled_permission_preservation_never_widens_the_restored_file() {
    let harness = Harness::new();
    let change = harness.modified_state(
        "src/app.txt",
        harness.state(b"before", false, Some(0o644)),
        harness.state(b"after", false, Some(0o644)),
    );
    let id = harness.record(vec![change], 100);
    harness.write("src/app.txt", b"after");
    set_mode(&harness.root.join("src/app.txt"), 0o644);

    let engine = RecoveryEngine::new(&harness.storage)
        .expect("engine")
        .with_config(EngineConfig {
            preserve_permissions: false,
            ..EngineConfig::default()
        });

    let plan = engine
        .plan_undo(&harness.selection(id), &harness.root)
        .expect("plans undo");
    let outcome = engine
        .apply_undo(&plan, &harness.root, ApplyOptions::default())
        .expect("applies undo");

    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(harness.read("src/app.txt"), b"before");
    // The temporary file is created 0o600 and its bits stay untouched.
    assert_eq!(mode(&harness.root.join("src/app.txt")), 0o600);
}

// ---------------------------------------------------------------------------
// MINOR-1: a non-empty override map is authoritative.
// ---------------------------------------------------------------------------

#[test]
fn non_empty_overrides_disable_the_global_restore_anyway_fallback() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("src/listed.txt", b"listed-before", b"listed-after", false),
        harness.modified(
            "src/unlisted.txt",
            b"unlisted-before",
            b"unlisted-after",
            false,
        ),
    ];
    let id = harness.record(changes, 100);
    harness.write("src/listed.txt", b"manual listed edit");
    harness.write("src/unlisted.txt", b"manual unlisted edit");

    let plan = harness.plan_undo(&harness.selection(id));
    assert!(plan.has_conflict_for("src/listed.txt"));
    assert!(plan.has_conflict_for("src/unlisted.txt"));

    let outcome = harness
        .engine
        .apply_undo(
            &plan,
            &harness.root,
            ApplyOptions {
                overrides: BTreeMap::from([(
                    "src/listed.txt".to_string(),
                    ConflictOption::RestoreAnyway,
                )]),
                allow_restore_anyway: true,
                ..ApplyOptions::default()
            },
        )
        .expect("applies the plan");

    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    // The listed file follows its explicit resolution ...
    assert_eq!(
        outcome.file_results.get("src/listed.txt"),
        Some(&FileApplyResult::Applied)
    );
    assert_eq!(harness.read("src/listed.txt"), b"listed-before");
    // ... while the unlisted file is kept, despite the global fallback.
    assert_eq!(
        outcome.file_results.get("src/unlisted.txt"),
        Some(&FileApplyResult::Skipped)
    );
    assert_eq!(harness.read("src/unlisted.txt"), b"manual unlisted edit");

    let history = harness.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].file_actions.len(), 2);
    let listed = history[0]
        .file_actions
        .iter()
        .find(|action| action.path == "src/listed.txt")
        .expect("applied action is journaled");
    assert_eq!(listed.status, RecoveryFileActionStatus::Applied);
    let unlisted = history[0]
        .file_actions
        .iter()
        .find(|action| action.path == "src/unlisted.txt")
        .expect("kept action is journaled");
    assert_eq!(unlisted.status, RecoveryFileActionStatus::Conflict);
}

/// Converts a core identifier to the `u64` used by selections and plans.
fn as_u64(id: impl Into<i64>) -> u64 {
    u64::try_from(id.into()).expect("positive identifier")
}

#[test]
fn session_tree_scope_includes_root_and_descendant_change_sets() {
    let harness = Harness::new();
    let (root, root_operation) = harness.add_tracked_session("orchestrator", None, Some("AG-1"));
    let (child, child_operation) =
        harness.add_tracked_session("sub-agent", Some(root), Some("AG-1"));

    let root_change = harness.modified("src/root.txt", b"root-before", b"root-after", false);
    let root_change_set = harness.record_in(root, root_operation, vec![root_change], 100);
    let child_change = harness.modified("src/child.txt", b"child-before", b"child-after", false);
    let child_change_set = harness.record_in(child, child_operation, vec![child_change], 200);
    harness.write("src/root.txt", b"root-after");
    harness.write("src/child.txt", b"child-after");

    let selection = Selection::SessionTree {
        root_session_id: as_u64(root.get()),
    };
    let plan = harness.plan_undo(&selection);

    assert_eq!(plan.selection, selection);
    assert_eq!(
        plan.change_set_ids,
        vec![
            as_u64(child_change_set.get()),
            as_u64(root_change_set.get())
        ]
    );
    assert!(plan.get_action("src/root.txt").is_some());
    assert!(plan.get_action("src/child.txt").is_some());
    // The preview names the resolved scope so the UI can render it.
    assert!(plan.summary.contains("session_tree"), "{}", plan.summary);
}

#[test]
fn session_tree_scope_of_a_foreign_root_is_empty() {
    let harness = Harness::new();
    let other_root = harness._temp.path().join("other-project");
    fs::create_dir_all(&other_root).expect("other project root");
    let other_project = harness
        .storage
        .projects()
        .register(&other_root, None)
        .expect("registers other project");
    let other_session = harness
        .storage
        .changes()
        .record_session_with_tracking(
            other_project.id,
            Some("foreign-agent"),
            None,
            None,
            Some("AG-1"),
            Timestamp::now(),
        )
        .expect("records foreign session");

    // A root from another project must not resolve to this project's history.
    let plan = harness.plan_undo(&Selection::SessionTree {
        root_session_id: as_u64(other_session.get()),
    });
    assert!(plan.change_set_ids.is_empty());
    assert!(plan.file_actions.is_empty());
}

#[test]
fn task_scope_matches_only_sessions_with_that_task_reference() {
    let harness = Harness::new();
    let (task_a, operation_a) = harness.add_tracked_session("agent-a", None, Some("AG-1"));
    let (task_b, operation_b) = harness.add_tracked_session("agent-b", None, Some("AG-2"));
    // A descendant of task A that carries another task ref must not match AG-1:
    // task scoping follows the recorded task, not the session tree.
    let (task_c, operation_c) = harness.add_tracked_session("agent-c", Some(task_a), Some("AG-9"));

    let change_a = harness.modified("src/a.txt", b"a-before", b"a-after", false);
    let change_set_a = harness.record_in(task_a, operation_a, vec![change_a], 100);
    let change_b = harness.modified("src/b.txt", b"b-before", b"b-after", false);
    let _change_set_b = harness.record_in(task_b, operation_b, vec![change_b], 200);
    let change_c = harness.modified("src/c.txt", b"c-before", b"c-after", false);
    let _change_set_c = harness.record_in(task_c, operation_c, vec![change_c], 300);
    harness.write("src/a.txt", b"a-after");
    harness.write("src/b.txt", b"b-after");
    harness.write("src/c.txt", b"c-after");

    let selection = Selection::Task {
        task_ref: "AG-1".to_string(),
    };
    let plan = harness.plan_undo(&selection);

    assert_eq!(plan.selection, selection);
    assert_eq!(plan.change_set_ids, vec![as_u64(change_set_a.get())]);
    assert!(plan.get_action("src/a.txt").is_some());
    assert!(plan.get_action("src/b.txt").is_none());
    assert!(plan.get_action("src/c.txt").is_none());
    assert!(plan.summary.contains("task"), "{}", plan.summary);
}

#[test]
fn task_scope_never_crosses_project_boundaries() {
    let harness = Harness::new();
    let (own_session, own_operation) = harness.add_tracked_session("agent", None, Some("AG-1"));
    let own_change = harness.modified("src/own.txt", b"own-before", b"own-after", false);
    let own_change_set = harness.record_in(own_session, own_operation, vec![own_change], 100);

    // The same task reference exists in another project.
    let other_root = harness._temp.path().join("other-project");
    fs::create_dir_all(&other_root).expect("other project root");
    let other_project = harness
        .storage
        .projects()
        .register(&other_root, None)
        .expect("registers other project");
    let changes = harness.storage.changes();
    let foreign_session = changes
        .record_session_with_tracking(
            other_project.id,
            Some("foreign-agent"),
            None,
            None,
            Some("AG-1"),
            Timestamp::now(),
        )
        .expect("records foreign session");
    let foreign_operation = changes
        .record_operation(foreign_session, "agent", "agent", None, Timestamp::now())
        .expect("records foreign operation");
    let foreign_change = harness.modified(
        "src/foreign.txt",
        b"foreign-before",
        b"foreign-after",
        false,
    );
    let foreign_change_set = ChangeSet::new(
        other_project.id,
        foreign_session,
        foreign_operation,
        Timestamp::from_millis(200).expect("valid timestamp"),
        vec![foreign_change],
    )
    .expect("valid foreign change set");
    let foreign_id = changes
        .record_change_set(&foreign_change_set)
        .expect("records foreign change set");

    let plan = harness.plan_undo(&Selection::Task {
        task_ref: "AG-1".to_string(),
    });

    assert_eq!(plan.change_set_ids, vec![as_u64(own_change_set.get())]);
    assert!(!plan.change_set_ids.contains(&as_u64(foreign_id.get())));
    assert!(plan.get_action("src/foreign.txt").is_none());
}

#[test]
fn session_tree_and_task_scopes_detect_conflicts() {
    let harness = Harness::new();
    let (root, root_operation) = harness.add_tracked_session("orchestrator", None, Some("AG-1"));
    let (child, child_operation) =
        harness.add_tracked_session("sub-agent", Some(root), Some("AG-1"));

    let clean = harness.modified("src/clean.txt", b"clean-before", b"clean-after", false);
    harness.record_in(root, root_operation, vec![clean], 100);
    let conflicted = harness.modified("src/conflict.txt", b"v1", b"v2", false);
    harness.record_in(child, child_operation, vec![conflicted], 200);

    harness.write("src/clean.txt", b"clean-after");
    harness.write("src/conflict.txt", b"manual edit");

    let selections = [
        Selection::SessionTree {
            root_session_id: as_u64(root.get()),
        },
        Selection::Task {
            task_ref: "AG-1".to_string(),
        },
    ];

    for selection in selections {
        let plan = harness.plan_undo(&selection);
        assert!(
            plan.has_conflict_for("src/conflict.txt"),
            "{selection:?} must report the manual edit"
        );
        assert!(
            !plan.has_conflict_for("src/clean.txt"),
            "{selection:?} must not conflict on the untouched file"
        );
        let action = plan
            .get_action("src/conflict.txt")
            .expect("conflicted file is planned");
        assert_eq!(action.action, FileActionType::Restore);
        assert_eq!(
            action.expected_hash,
            Some(ContentHash::from_bytes(b"v2").to_string())
        );
        assert!(action
            .conflict_reason
            .as_deref()
            .expect("reason")
            .contains("modified outside AgentUndo"));
        let conflict = plan
            .conflicts
            .iter()
            .find(|conflict| conflict.path == "src/conflict.txt")
            .expect("conflict entry");
        assert!(conflict.options.contains(&ConflictOption::RestoreAnyway));
    }
}

#[test]
fn empty_task_reference_is_rejected() {
    let harness = Harness::new();
    let error = harness
        .engine
        .plan_undo(
            &Selection::Task {
                task_ref: "   ".to_string(),
            },
            &harness.root,
        )
        .expect_err("an empty task reference must not resolve a scope");
    assert!(error.to_string().contains("task reference"), "{error}");
}
