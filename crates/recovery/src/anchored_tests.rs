// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: anchored_tests.rs
// Author: Ahmet Kiremitci
// Description: End-to-end tests for the anchored filesystem guarantees of recovery

//! M3 tests: the parent-directory TOCTOU on apply, rollback and crash recovery.
//!
//! These tests live inside the crate because they drive the test-only
//! pre-publish hook (`fs_ops::set_before_rename_hook`), which must never exist
//! in a production build. Each test moves, swaps or symlinks a directory or file
//! at the exact instant between the last name based validation and the publish,
//! and asserts that the anchored layer refuses before writing, leaves the
//! attacker's target untouched, and never writes outside the project root.
//!
//! The scenarios need POSIX rename semantics (`rename(2)` of an open directory,
//! `symlink(2)`), so the module is Unix only. The Windows layer is anchored on
//! handles and is verified by compiling it for the Windows target rather than by
//! running these races on a POSIX host.

#![cfg(all(test, unix))]

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use agentundo_core::{
    ChangeSet, ChangeSetId, FileChange, FileState, OperationId, ProjectId, ProjectRepository,
    SessionId, SnapshotStore, Timestamp,
};
use agentundo_storage::{
    DataPaths, NewFileAction, NewRecoveryOperation, RecoveryFileActionKind,
    RecoveryFileActionStatus, RecoveryOperationStatus, Storage,
};

use crate::anchor::{AnchoredRoot, DestinationState};
use crate::apply_result::{ApplyOptions, ApplyOutcome, ApplyResult};
use crate::engine::{EngineConfig, RecoveryEngine};
use crate::fs_ops::{set_after_rename_hook, set_before_rename_hook, set_root_verify_hook};
use crate::selection::Selection;
use crate::undo_plan::UndoPlan;

/// A registered project with an open storage instance, an engine and an
/// "outside" directory that must never receive a recovery write.
struct Harness {
    _temp: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
    storage: Storage,
    engine: RecoveryEngine,
    project_id: ProjectId,
    session: SessionId,
    operation: OperationId,
}

impl Harness {
    fn new() -> Self {
        Self::with_config(EngineConfig::default())
    }

    fn with_config(config: EngineConfig) -> Self {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        let outside = temp.path().join("outside");
        fs::create_dir_all(&root).expect("project root");
        fs::create_dir_all(&outside).expect("outside directory");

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
        let engine = RecoveryEngine::new(&storage)
            .expect("creates engine")
            .with_config(config);

        Self {
            _temp: temp,
            root,
            outside,
            storage,
            engine,
            project_id: project.id,
            session,
            operation,
        }
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        write_file(&self.root, path, bytes);
    }

    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.root.join(path)).expect("reads file")
    }

    fn state(&self, bytes: &[u8]) -> FileState {
        let stored = self
            .storage
            .snapshots()
            .expect("snapshot store")
            .store_bytes(bytes)
            .expect("stores snapshot");
        FileState::new(
            stored.hash,
            u64::try_from(bytes.len()).expect("size fits"),
            false,
        )
    }

    fn modified(&self, path: &str, before: &[u8], after: &[u8]) -> FileChange {
        FileChange::modified(path, self.state(before), self.state(after)).expect("valid change")
    }

    fn record(&self, changes: Vec<FileChange>) -> ChangeSetId {
        let change_set = ChangeSet::new(
            self.project_id,
            self.session,
            self.operation,
            Timestamp::from_millis(100).expect("valid timestamp"),
            changes,
        )
        .expect("valid change set");
        self.storage
            .changes()
            .record_change_set(&change_set)
            .expect("records change set")
    }

    fn plan_undo(&self, id: ChangeSetId) -> UndoPlan {
        self.engine
            .plan_undo(&Selection::ChangeSet { id: id_u64(id) }, &self.root)
            .expect("plans undo")
    }

    fn apply(&self, plan: &UndoPlan) -> ApplyOutcome {
        self.engine
            .apply_undo(plan, &self.root, ApplyOptions::default())
            .expect("applies undo")
    }
}

fn id_u64(id: ChangeSetId) -> u64 {
    u64::try_from(id.get()).expect("positive id")
}

fn write_file(root: &Path, path: &str, bytes: &[u8]) {
    let full = root.join(path);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("creates parent directory");
    }
    fs::write(&full, bytes).expect("writes file");
}

fn temp_files(directory: &Path) -> Vec<String> {
    match fs::read_dir(directory) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".agentundo-tmp-"))
            .collect(),
        Err(_) => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// 1. The parent directory is moved out of the project mid-operation.
// ---------------------------------------------------------------------------

#[test]
fn a_parent_moved_out_of_the_project_is_refused_before_publishing() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after");
    let id = harness.record(vec![change]);
    harness.write("src/app.txt", b"after");
    let plan = harness.plan_undo(id);

    let root = harness.root.clone();
    let outside = harness.outside.clone();
    set_before_rename_hook(Some(Box::new(move |_staged: &Path| {
        // Move the destination's parent out of the project right before the
        // publish validation. The anchored walk must no longer find it.
        fs::rename(root.join("src"), outside.join("src")).expect("moves the parent out");
        true
    })));
    let outcome = harness.apply(&plan);
    set_before_rename_hook(None);

    // The write failed before publishing; nothing was rolled back because no
    // file of this batch was changed.
    assert_ne!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert!(outcome.message.contains("failed"), "{}", outcome.message);

    // The moved directory keeps its content, the project path lost it, and the
    // temporary file was removed through the pinned directory handle.
    assert_eq!(
        fs::read(harness.outside.join("src/app.txt")).expect("moved file"),
        b"after".to_vec()
    );
    assert!(!harness.root.join("src").exists());
    assert!(temp_files(&harness.outside.join("src")).is_empty());
    assert!(temp_files(&harness.root).is_empty());
}

// ---------------------------------------------------------------------------
// 2. The parent directory is replaced by a symlink pointing outside.
// ---------------------------------------------------------------------------

#[test]
fn a_parent_replaced_by_an_outside_symlink_is_refused_before_publishing() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after");
    let id = harness.record(vec![change]);
    harness.write("src/app.txt", b"after");
    harness.write("pinned.txt", b"placeholder");
    let plan = harness.plan_undo(id);

    let root = harness.root.clone();
    let outside = harness.outside.clone();
    set_before_rename_hook(Some(Box::new(move |_staged: &Path| {
        // Replace the parent with a symlink to a directory outside the project.
        fs::rename(root.join("src"), outside.join("src")).expect("moves the real parent");
        std::os::unix::fs::symlink(outside.join("src"), root.join("src"))
            .expect("creates the escaping symlink");
        true
    })));
    let outcome = harness.apply(&plan);
    set_before_rename_hook(None);

    assert_ne!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    // The outside directory received nothing (its file still holds the old
    // content) and no temporary file survived there.
    assert_eq!(
        fs::read(harness.outside.join("src/app.txt")).expect("outside file"),
        b"after".to_vec()
    );
    assert!(temp_files(&harness.outside.join("src")).is_empty());
    // The project path is still the attacker's symlink, unmoved and unused.
    assert!(fs::symlink_metadata(harness.root.join("src"))
        .expect("link")
        .file_type()
        .is_symlink());
}

// ---------------------------------------------------------------------------
// 3. The target file is swapped after the compare-and-swap read.
// ---------------------------------------------------------------------------

#[test]
fn a_target_file_swapped_after_the_cas_read_is_refused() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after");
    let id = harness.record(vec![change]);
    harness.write("src/app.txt", b"after");
    let plan = harness.plan_undo(id);

    let root = harness.root.clone();
    set_before_rename_hook(Some(Box::new(move |_staged: &Path| {
        // The destination no longer matches the hash the plan verified.
        fs::write(root.join("src/app.txt"), b"swapped").expect("swaps the destination");
        true
    })));
    let outcome = harness.apply(&plan);
    set_before_rename_hook(None);

    assert_ne!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert_eq!(harness.read("src/app.txt"), b"swapped");
    assert!(temp_files(&harness.root.join("src")).is_empty());
}

#[test]
fn a_target_swapped_to_a_symlink_is_refused() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after");
    let id = harness.record(vec![change]);
    harness.write("src/app.txt", b"after");
    // The outside file holds exactly the target content: if the leaf were
    // followed, the write would land on it.
    let outside_target = harness.outside.join("target.txt");
    fs::write(&outside_target, b"before").expect("writes the outside target");
    let plan = harness.plan_undo(id);

    let destination = harness.root.join("src/app.txt");
    let link_target = outside_target.clone();
    set_before_rename_hook(Some(Box::new(move |_staged: &Path| {
        fs::remove_file(&destination).expect("removes the real leaf");
        std::os::unix::fs::symlink(&link_target, &destination).expect("creates the leaf symlink");
        true
    })));
    let outcome = harness.apply(&plan);
    set_before_rename_hook(None);

    assert_ne!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    // The symlink was never followed: the outside file is untouched.
    assert_eq!(
        fs::read(&outside_target).expect("outside target"),
        b"before"
    );
    assert!(fs::symlink_metadata(harness.root.join("src/app.txt"))
        .expect("leaf")
        .file_type()
        .is_symlink());
    assert!(temp_files(&harness.root.join("src")).is_empty());
}

// ---------------------------------------------------------------------------
// 4. Rollback is anchored.
// ---------------------------------------------------------------------------

#[test]
fn rollback_refuses_a_parent_that_left_the_project() {
    let harness = Harness::new();
    let changes = vec![
        harness.modified("a/first.txt", b"first-before", b"first-after"),
        harness.modified("b/second.txt", b"second-before", b"second-after"),
    ];
    let id = harness.record(changes);
    harness.write("a/first.txt", b"first-after");
    harness.write("b/second.txt", b"second-after");
    let plan = harness.plan_undo(id);

    let root = harness.root.clone();
    let outside = harness.outside.clone();
    let calls = Rc::new(Cell::new(0usize));
    let seen = Rc::clone(&calls);
    set_before_rename_hook(Some(Box::new(move |_staged: &Path| {
        let call = seen.get() + 1;
        seen.set(call);
        if call == 2 {
            // The first file is already published. Move its parent out, then
            // abort this write so the batch rollback runs.
            fs::rename(root.join("a"), outside.join("a")).expect("moves the parent out");
            return false;
        }
        true
    })));
    let outcome = harness.apply(&plan);
    set_before_rename_hook(None);

    assert_eq!(calls.get(), 2, "the second write must reach the hook");
    assert_eq!(outcome.result, ApplyResult::Failed, "{}", outcome.message);
    assert!(
        outcome.message.contains("a/first.txt"),
        "the rollback must report the moved file: {}",
        outcome.message
    );

    // The rollback refused to write: the moved directory still holds exactly
    // the content the forward apply left there ("first-before"; a completed
    // rollback would have put "first-after" back), and nothing outside changed.
    assert_eq!(
        fs::read(harness.outside.join("a/first.txt")).expect("moved file"),
        b"first-before".to_vec()
    );
    assert!(temp_files(&harness.outside.join("a")).is_empty());
    assert!(temp_files(&harness.outside.join("b")).is_empty());
    // The file whose write was aborted keeps its pre-operation content.
    assert_eq!(harness.read("b/second.txt"), b"second-after");
}

#[cfg(unix)]
#[test]
fn rollback_still_restores_content_and_bits() {
    use std::os::unix::fs::PermissionsExt;

    let harness = Harness::new();
    let changes = vec![
        harness.modified("a/first.txt", b"first-before", b"first-after"),
        harness.modified("b/second.txt", b"second-before", b"second-after"),
    ];
    let id = harness.record(changes);
    harness.write("a/first.txt", b"first-after");
    harness.write("b/second.txt", b"second-after");
    fs::set_permissions(
        harness.root.join("a/first.txt"),
        fs::Permissions::from_mode(0o640),
    )
    .expect("sets the pre-operation bits");
    let plan = harness.plan_undo(id);

    let calls = Rc::new(Cell::new(0usize));
    let seen = Rc::clone(&calls);
    set_before_rename_hook(Some(Box::new(move |_staged: &Path| {
        let call = seen.get() + 1;
        seen.set(call);
        call != 2
    })));
    let outcome = harness.apply(&plan);
    set_before_rename_hook(None);

    assert_eq!(
        outcome.result,
        ApplyResult::RolledBack,
        "{}",
        outcome.message
    );
    assert_eq!(harness.read("a/first.txt"), b"first-after");
    assert_eq!(
        fs::symlink_metadata(harness.root.join("a/first.txt"))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
    assert_eq!(harness.read("b/second.txt"), b"second-after");
}

// ---------------------------------------------------------------------------
// 5. Crash recovery classifies a swapped path as a conflict.
// ---------------------------------------------------------------------------

#[test]
fn crash_recovery_treats_a_swapped_symlink_as_a_conflict() {
    let harness = Harness::new();
    harness.write("src/real.txt", b"before");

    // The outside file holds the journaled target content: if crash recovery
    // read through the symlink it would classify the row as `Applied`.
    let outside_target = harness.outside.join("decoy.txt");
    fs::write(&outside_target, b"before").expect("writes the decoy");
    fs::create_dir_all(harness.root.join("src")).expect("creates src");
    std::os::unix::fs::symlink(&outside_target, harness.root.join("src/x.txt"))
        .expect("creates the swapped leaf");

    let journal = harness.storage.recovery_journal();
    let operation = NewRecoveryOperation {
        project_id: harness.project_id,
        kind: agentundo_storage::RecoveryOperationKind::Undo,
        scope_json: "{\"kind\":\"change_set\",\"id\":1}".to_string(),
        fingerprint: "anchored-crash-test".to_string(),
        target_change_set_id: None,
        redo_of: None,
    };
    // Journal hashes reference the snapshot store, so the states are stored
    // first, exactly like the engine does.
    let action = NewFileAction {
        path: "src/x.txt".to_string(),
        action: RecoveryFileActionKind::Restore,
        expected_current_hash: Some(harness.state(b"after").hash),
        target_hash: Some(harness.state(b"before").hash),
    };
    let operation_id = journal
        .create_operation_with_actions(operation, &[action])
        .expect("creates journal operation");
    journal
        .mark_status(operation_id, RecoveryOperationStatus::Applying, None)
        .expect("marks applying");

    let recovered = harness
        .engine
        .crash_recover(&harness.root)
        .expect("runs crash recovery");
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].status, RecoveryOperationStatus::Failed);
    assert_eq!(
        recovered[0].file_actions[0].status,
        RecoveryFileActionStatus::Conflict
    );

    // No file was written and the decoy was never adopted as the file state.
    assert_eq!(fs::read(&outside_target).expect("decoy"), b"before");
    assert!(fs::symlink_metadata(harness.root.join("src/x.txt"))
        .expect("leaf")
        .file_type()
        .is_symlink());
}

// ---------------------------------------------------------------------------
// 6. `detect_symlinks = false` stays anchored and inside the project.
// ---------------------------------------------------------------------------

#[test]
fn opt_out_still_restores_through_an_inside_symlinked_ancestor() {
    let harness = Harness::with_config(EngineConfig {
        detect_symlinks: false,
        ..EngineConfig::default()
    });
    harness.write("src/real/nested.txt", b"after");
    std::os::unix::fs::symlink(
        harness.root.join("src/real"),
        harness.root.join("src/alias"),
    )
    .expect("creates the inside symlink");

    let change = harness.modified("src/alias/nested.txt", b"before", b"after");
    let id = harness.record(vec![change]);
    let plan = harness.plan_undo(id);
    assert!(!plan.has_conflicts(), "{:?}", plan.conflicts);

    let outcome = harness.apply(&plan);
    assert_eq!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    // The bytes landed in the real directory through the anchored re-walk, and
    // the symlink is still a symlink.
    assert_eq!(
        fs::read(harness.root.join("src/real/nested.txt")).expect("real file"),
        b"before".to_vec()
    );
    assert!(fs::symlink_metadata(harness.root.join("src/alias"))
        .expect("link")
        .file_type()
        .is_symlink());
}

#[test]
fn opt_out_rejects_an_outside_symlinked_ancestor_on_read_and_write() {
    let harness = Harness::with_config(EngineConfig {
        detect_symlinks: false,
        ..EngineConfig::default()
    });
    harness.write("src/keep.txt", b"keep");
    let outside_dir = harness.outside.join("escaped");
    fs::create_dir_all(&outside_dir).expect("outside directory");
    fs::write(outside_dir.join("nested.txt"), b"outside content").expect("outside file");
    std::os::unix::fs::symlink(&outside_dir, harness.root.join("src/escape"))
        .expect("creates the escaping symlink");

    let change = harness.modified("src/escape/nested.txt", b"before", b"outside content");
    let id = harness.record(vec![change]);

    // Read path: planning reports the escape instead of reading the outside
    // file, and the plan refuses to act on it.
    let plan = harness.plan_undo(id);
    assert!(plan.has_conflict_for("src/escape/nested.txt"));
    assert!(plan
        .get_action("src/escape/nested.txt")
        .expect("action")
        .conflict_reason
        .as_deref()
        .expect("reason")
        .contains("escapes the canonical project root"));
    assert_eq!(harness.apply(&plan).result, ApplyResult::Conflict);

    // Write path: the anchored write refuses the escaping walk, before any
    // write happens.
    let anchor = AnchoredRoot::open(&harness.root, false).expect("anchored root");
    let error = anchor
        .atomic_write(
            Path::new("src/escape/nested.txt"),
            b"attacker payload",
            None,
            DestinationState::Absent,
            None,
            10 * 1024 * 1024,
        )
        .expect_err("the escaping ancestor must be rejected");
    assert!(!error.is_published());
    assert!(
        error
            .to_string()
            .contains("escapes the canonical project root"),
        "{error}"
    );
    assert_eq!(
        fs::read(outside_dir.join("nested.txt")).expect("outside file"),
        b"outside content".to_vec()
    );

    // A symlinked leaf is rejected even with the opt-out.
    std::os::unix::fs::symlink(
        outside_dir.join("nested.txt"),
        harness.root.join("src/leaf.txt"),
    )
    .expect("creates the leaf symlink");
    let inspected = anchor
        .inspect(Path::new("src/leaf.txt"), 10 * 1024 * 1024)
        .expect_err("a symlinked leaf is always rejected");
    assert!(inspected.message.contains("symlink"), "{:?}", inspected);
}

// ---------------------------------------------------------------------------
// 7. The destination is replaced after the publish.
// ---------------------------------------------------------------------------

#[test]
fn a_destination_swapped_after_publish_is_reported_and_journaled() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after");
    let id = harness.record(vec![change]);
    harness.write("src/app.txt", b"after");
    let plan = harness.plan_undo(id);

    // The post-publish hook runs after the rename and before the identity
    // re-check: replacing the destination there must surface `NotStable`.
    set_after_rename_hook(Some(Box::new(move |published: &Path| {
        fs::remove_file(published).expect("removes the published file");
        fs::write(published, b"attacker content").expect("writes a replacement file");
    })));
    let outcome = harness.apply(&plan);
    set_after_rename_hook(None);

    // The write is reported as a published failure, the batch is not `Applied`
    // and the destination is not silently adopted as the restored file.
    assert_eq!(outcome.result, ApplyResult::Failed, "{}", outcome.message);
    assert!(
        outcome
            .message
            .contains("is no longer the file that was written"),
        "{}",
        outcome.message
    );

    // The engine journaled the operation: the row exists and records the
    // failure, so the batch rollback path ran.
    let history = harness
        .engine
        .history(harness.project_id, 10)
        .expect("reads history");
    assert_eq!(history.len(), 1, "the operation must be journaled");
    assert_eq!(history[0].status, RecoveryOperationStatus::Failed);
    assert_eq!(
        history[0].file_actions[0].status,
        RecoveryFileActionStatus::Failed
    );

    // The rollback refused to overwrite the file somebody else replaced, and
    // nothing outside the project was written.
    assert_eq!(harness.read("src/app.txt"), b"attacker content");
    assert!(temp_files(&harness.root.join("src")).is_empty());
    assert!(temp_files(&harness.outside).is_empty());
}

// ---------------------------------------------------------------------------
// 8. The project root is swapped mid-operation.
// ---------------------------------------------------------------------------

#[test]
fn a_root_swapped_mid_operation_is_refused_before_writing() {
    let harness = Harness::new();
    let change = harness.modified("src/app.txt", b"before", b"after");
    let id = harness.record(vec![change]);
    harness.write("src/app.txt", b"after");
    let plan = harness.plan_undo(id);

    let root = harness.root.clone();
    let moved = harness.outside.join("moved-root");
    let hook_root = root.clone();
    let hook_moved = moved.clone();
    set_root_verify_hook(Some(Box::new(move |_canonical_root: &Path| {
        // The attacker controls the root's parent: rename the real root away and
        // put a different directory at its original path.
        fs::rename(&hook_root, &hook_moved).expect("moves the project root out");
        fs::create_dir_all(&hook_root).expect("creates a replacement root");
    })));
    let outcome = harness.apply(&plan);
    set_root_verify_hook(None);

    // The write is refused before anything is created or written.
    assert_ne!(outcome.result, ApplyResult::Applied, "{}", outcome.message);
    assert!(
        outcome
            .message
            .contains("is no longer the directory this operation started with")
            || outcome.message.contains("project root"),
        "{}",
        outcome.message
    );

    // The real root keeps the post-change content; the replacement root received
    // nothing.
    assert_eq!(
        fs::read(moved.join("src/app.txt")).expect("moved file"),
        b"after".to_vec()
    );
    assert!(!root.join("src").exists());
    assert!(temp_files(&moved.join("src")).is_empty());
    assert!(temp_files(&root).is_empty());

    // The operation is journaled as a rolled back batch whose only file action
    // never reached the destination, so nothing has to be restored.
    let history = harness
        .engine
        .history(harness.project_id, 10)
        .expect("reads history");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, RecoveryOperationStatus::RolledBack);
    assert_eq!(
        history[0].file_actions[0].status,
        RecoveryFileActionStatus::Failed
    );
}
