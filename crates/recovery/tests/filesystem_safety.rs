// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: filesystem_safety.rs
// Author: Ahmet Kiremitci
// Description: Real-filesystem safety cases for the recovery engine

//! P3-16 filesystem safety evidence.
//!
//! Each test registers a real project in a temporary directory, records a real
//! change set in a real SQLite database and drives the real recovery engine, so
//! the assertions describe actual bytes on the disk after an apply.
//!
//! The cases here are the ones the earlier phases left implicit: a vanished
//! target, a read-only directory, a hard link, a replaced project root and a
//! file that is replaced by a symlink between planning and applying.

#[cfg(unix)]
use std::collections::BTreeMap;
use std::fs;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

use agentundo_core::{
    ChangeSet, ChangeSetId, FileChange, FileState, OperationId, ProjectId, ProjectRepository,
    SessionId, SnapshotStore, Timestamp,
};
use agentundo_recovery::{ApplyOptions, ApplyResult, RecoveryEngine, Selection, UndoPlan};
use agentundo_storage::{DataPaths, Storage};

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
        let paths = DataPaths::from_root(temp.path().join("data")).expect("data paths");
        let storage = Storage::open(paths).expect("storage");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("register project");
        let changes = storage.changes();
        let session = changes
            .record_session(project.id, Some("e2e"), None, Timestamp::now())
            .expect("session");
        let operation = changes
            .record_operation(session, "agent", "agent", None, Timestamp::now())
            .expect("operation");
        let engine = RecoveryEngine::new(&storage).expect("engine");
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

    fn state(&self, bytes: &[u8]) -> FileState {
        let stored = self
            .storage
            .snapshots()
            .expect("snapshots")
            .store_bytes(bytes)
            .expect("store snapshot");
        FileState::new(
            stored.hash,
            u64::try_from(bytes.len()).expect("size"),
            false,
        )
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let full = self.root.join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("parent dir");
        }
        fs::write(&full, bytes).expect("write file");
    }

    /// Used by the Unix-only cases below.
    #[cfg(unix)]
    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.root.join(path)).expect("read file")
    }

    fn record_modified(&self, path: &str, before: &[u8], after: &[u8]) -> ChangeSetId {
        let change = FileChange::modified(path, self.state(before), self.state(after))
            .expect("modified change");
        let change_set = ChangeSet::new(
            self.project_id,
            self.session,
            self.operation,
            Timestamp::from_millis(100).expect("timestamp"),
            vec![change],
        )
        .expect("change set");
        self.storage
            .changes()
            .record_change_set(&change_set)
            .expect("record change set")
    }

    fn plan(&self, id: ChangeSetId) -> UndoPlan {
        self.engine
            .plan_undo(
                &Selection::ChangeSet {
                    id: id.get() as u64,
                },
                &self.root,
            )
            .expect("plan")
    }

    fn apply(&self, plan: &UndoPlan) -> agentundo_recovery::ApplyOutcome {
        self.engine
            .apply_undo(plan, &self.root, ApplyOptions::default())
            .expect("apply")
    }

    /// Used by the Unix-only cases below.
    #[cfg(unix)]
    fn history_len(&self) -> usize {
        self.engine
            .history(self.project_id, 100)
            .expect("history")
            .len()
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
}

/// A target that disappeared after it was recorded is reported as a conflict and
/// is never recreated behind the user's back.
#[test]
fn a_vanished_target_is_not_recreated_by_a_modified_change() {
    let harness = Harness::new();
    let id = harness.record_modified("src/gone.rs", b"old\n", b"new\n");
    harness.write("src/gone.rs", b"new\n");
    let plan = harness.plan(id);
    assert!(!plan.has_conflicts(), "the plan starts clean");

    // The user deletes the file between planning and applying.
    fs::remove_file(harness.root.join("src/gone.rs")).expect("remove");

    let outcome = harness.apply(&plan);
    assert_ne!(
        outcome.result,
        ApplyResult::Applied,
        "a vanished target must not be reported as applied: {}",
        outcome.message
    );
    assert!(
        !harness.root.join("src/gone.rs").exists(),
        "the engine must not recreate a file the user deleted"
    );
}

/// A directory that cannot be written makes the apply fail loudly and leaves the
/// existing file byte for byte.
#[cfg(unix)]
#[test]
fn a_read_only_directory_fails_the_apply_without_partial_success() {
    let harness = Harness::new();
    let id = harness.record_modified("locked/a.rs", b"before\n", b"after\n");
    harness.write("locked/a.rs", b"after\n");
    let plan = harness.plan(id);
    let directory = harness.root.join("locked");
    set_mode(&directory, 0o555);

    let outcome = harness.apply(&plan);
    // Restore permissions before the temp dir is dropped so cleanup works.
    set_mode(&directory, 0o755);

    assert_ne!(
        outcome.result,
        ApplyResult::Applied,
        "a read-only directory must not report success: {}",
        outcome.message
    );
    assert_eq!(
        harness.read("locked/a.rs"),
        b"after\n",
        "the existing bytes stay unchanged when the write is refused"
    );
    assert!(
        !directory.join(".agentundo-tmp").exists(),
        "no temporary artifact may survive a refused write"
    );
}

/// A hard link keeps its own bytes: the restore replaces the directory entry and
/// never rewrites the shared inode content of the other link.
#[cfg(unix)]
#[test]
fn a_hard_link_is_not_rewritten_through_the_other_name() {
    let harness = Harness::new();
    let id = harness.record_modified("src/shared.txt", b"before\n", b"after\n");
    harness.write("src/shared.txt", b"after\n");
    fs::hard_link(
        harness.root.join("src/shared.txt"),
        harness.root.join("src/other-name.txt"),
    )
    .expect("hard link");
    let plan = harness.plan(id);
    let outcome = harness.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(harness.read("src/shared.txt"), b"before\n");
    assert_eq!(
        harness.read("src/other-name.txt"),
        b"after\n",
        "the other hard link keeps the content it had; a restore never writes through it"
    );
}

/// A project root that is replaced after registration is refused instead of
/// redirecting the restore into the new directory.
#[cfg(unix)]
#[test]
fn a_replaced_project_root_is_refused() {
    let harness = Harness::new();
    let id = harness.record_modified("src/a.rs", b"before\n", b"after\n");
    harness.write("src/a.rs", b"after\n");
    let plan = harness.plan(id);

    let moved = harness.root.with_file_name("project-moved");
    fs::rename(&harness.root, &moved).expect("move root");
    fs::create_dir_all(harness.root.join("src")).expect("new root");
    fs::write(harness.root.join("src/a.rs"), b"attacker\n").expect("decoy");

    let result = harness.engine.apply_undo(
        &plan,
        &harness.root,
        ApplyOptions {
            allow_restore_anyway: false,
            overrides: BTreeMap::new(),
            expected_fingerprint: Some(plan.fingerprint.as_string()),
        },
    );
    let swapped = fs::read(harness.root.join("src/a.rs")).expect("decoy read");
    assert_eq!(
        swapped, b"attacker\n",
        "the decoy root must not receive the restore"
    );
    // Either the plan is refused, or it applies against the recorded root that
    // still exists under its new name; it must never silently succeed on the
    // decoy.
    match result {
        Ok(outcome) => assert_ne!(
            outcome.result,
            ApplyResult::Applied,
            "a swapped root must not be treated as the recorded project: {}",
            outcome.message
        ),
        Err(error) => {
            let text = error.to_string();
            assert!(
                text.to_lowercase().contains("root")
                    || text.to_lowercase().contains("conflict")
                    || text.to_lowercase().contains("changed"),
                "the refusal must name the reason: {text}"
            );
        }
    }
}

/// A file that becomes a symlink between planning and applying is refused, and
/// the link target outside the project is never written.
#[cfg(unix)]
#[test]
fn a_file_replaced_by_a_symlink_before_apply_is_refused() {
    let harness = Harness::new();
    let id = harness.record_modified("src/a.rs", b"before\n", b"after\n");
    harness.write("src/a.rs", b"after\n");
    let plan = harness.plan(id);

    let outside = harness.root.with_file_name("outside.txt");
    fs::write(&outside, b"outside\n").expect("outside file");
    fs::remove_file(harness.root.join("src/a.rs")).expect("remove");
    std::os::unix::fs::symlink(&outside, harness.root.join("src/a.rs")).expect("symlink");

    let outcome = harness.apply(&plan);
    assert_ne!(
        outcome.result,
        ApplyResult::Applied,
        "a symlink must not be written through: {}",
        outcome.message
    );
    assert_eq!(
        fs::read(&outside).expect("outside read"),
        b"outside\n",
        "the link target outside the project stays untouched"
    );
    assert_eq!(
        harness.history_len(),
        0,
        "a refused apply leaves no journal row behind"
    );
}
