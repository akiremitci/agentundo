// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: contracts.rs
// Author: Ahmet Kiremitci
// Description: Integration tests for the core contract surface

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use agentundo_core::{
    ChangeScope, ChangeSet, ChangeSetId, ChangeTracker, ContentHash, CoreError, DraftChangeSet,
    FileChange, FileState, OperationId, PathState, Project, ProjectId, ProjectName,
    ProjectRepository, SessionId, SnapshotStore, StoredSnapshot, Timestamp,
};

/// Minimal in-memory store used to prove that the traits are object safe and
/// usable from downstream modules.
struct MemorySnapshotStore {
    blobs: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl MemorySnapshotStore {
    fn new() -> Self {
        Self {
            blobs: Mutex::new(BTreeMap::new()),
        }
    }
}

impl SnapshotStore for MemorySnapshotStore {
    fn store_bytes(&self, content: &[u8]) -> agentundo_core::CoreResult<StoredSnapshot> {
        let hash = ContentHash::from_bytes(content);
        let mut blobs = self.blobs.lock().expect("lock");
        let existed = blobs
            .insert(hash.as_str().to_owned(), content.to_vec())
            .is_some();
        Ok(StoredSnapshot::new(hash, content.len() as u64, existed))
    }

    fn store_file(&self, root: &Path, path: &Path) -> agentundo_core::CoreResult<StoredSnapshot> {
        let content = std::fs::read(root.join(path))?;
        self.store_bytes(&content)
    }

    fn contains(&self, hash: &ContentHash) -> agentundo_core::CoreResult<bool> {
        Ok(self.blobs.lock().expect("lock").contains_key(hash.as_str()))
    }

    fn read(&self, hash: &ContentHash) -> agentundo_core::CoreResult<Vec<u8>> {
        self.blobs
            .lock()
            .expect("lock")
            .get(hash.as_str())
            .cloned()
            .ok_or_else(|| CoreError::not_found("snapshot", hash.as_str()))
    }
}

/// Placeholder repository proving the project contract is implementable.
struct EmptyProjectRepository;

impl ProjectRepository for EmptyProjectRepository {
    fn register(
        &self,
        _root: &Path,
        _name: Option<&ProjectName>,
    ) -> agentundo_core::CoreResult<Project> {
        Err(CoreError::unsupported("registration is not implemented"))
    }

    fn get(&self, _id: ProjectId) -> agentundo_core::CoreResult<Option<Project>> {
        Ok(None)
    }

    fn find_by_root(&self, _root: &Path) -> agentundo_core::CoreResult<Option<Project>> {
        Ok(None)
    }

    fn list(&self) -> agentundo_core::CoreResult<Vec<Project>> {
        Ok(Vec::new())
    }

    fn remove(&self, _id: ProjectId) -> agentundo_core::CoreResult<bool> {
        Ok(false)
    }
}

/// Filesystem-backed tracker that implements the two-phase contract without a
/// snapshot store; used to prove the draft type can represent every outcome.
struct RecordingTracker;

impl RecordingTracker {
    fn observe(path: &Path) -> agentundo_core::CoreResult<PathState> {
        match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_file() => {
                let content = std::fs::read(path)?;
                Ok(PathState::Present(FileState::new(
                    ContentHash::from_bytes(&content),
                    content.len() as u64,
                    false,
                )))
            }
            Ok(_) => Err(CoreError::unsupported(format!(
                "only regular files can be tracked: {}",
                path.display()
            ))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(PathState::Absent),
            Err(error) => Err(error.into()),
        }
    }
}

impl ChangeTracker for RecordingTracker {
    fn capture_before(
        &self,
        project_root: &Path,
        scope: &ChangeScope,
    ) -> agentundo_core::CoreResult<DraftChangeSet> {
        let entries = scope
            .paths()
            .iter()
            .map(|path| {
                let state = Self::observe(&project_root.join(path))?;
                Ok((path.clone(), state))
            })
            .collect::<agentundo_core::CoreResult<Vec<_>>>()?;

        DraftChangeSet::new(
            scope.project(),
            scope.session(),
            scope.operation(),
            Timestamp::now(),
            entries,
        )
    }

    fn capture_after(
        &self,
        project_root: &Path,
        draft: &DraftChangeSet,
    ) -> agentundo_core::CoreResult<ChangeSet> {
        let entries = draft
            .entries()
            .iter()
            .map(|(path, _)| {
                let state = Self::observe(&project_root.join(path))?;
                Ok((path.clone(), state))
            })
            .collect::<agentundo_core::CoreResult<Vec<_>>>()?;

        draft.finalize(entries)
    }
}

fn file_state(seed: u8) -> FileState {
    FileState::new(ContentHash::from_bytes(&[seed]), u64::from(seed), false)
}

fn draft(entries: Vec<(PathBuf, PathState)>) -> DraftChangeSet {
    DraftChangeSet::new(
        ProjectId::new(1).unwrap(),
        SessionId::new(2).unwrap(),
        OperationId::new(3).unwrap(),
        Timestamp::EPOCH,
        entries,
    )
    .expect("valid draft")
}

#[test]
fn snapshot_store_is_usable_through_a_trait_object() {
    let store: Box<dyn SnapshotStore> = Box::new(MemorySnapshotStore::new());

    let first = store.store_bytes(b"hello").expect("stores");
    let second = store.store_bytes(b"hello").expect("stores again");

    assert_eq!(first.hash, second.hash);
    assert!(!first.existed);
    assert!(second.existed);
    assert!(store.contains(&first.hash).expect("contains"));
    assert_eq!(store.read(&first.hash).expect("reads"), b"hello");

    let missing = ContentHash::from_bytes(b"missing");
    assert!(store.read(&missing).expect_err("missing").is_not_found());
}

#[test]
fn project_repository_is_usable_through_a_trait_object() {
    let repository: Box<dyn ProjectRepository> = Box::new(EmptyProjectRepository);
    assert!(repository.list().expect("lists").is_empty());
    assert!(repository
        .get(ProjectId::new(1).unwrap())
        .expect("gets")
        .is_none());
    assert!(!repository
        .remove(ProjectId::new(1).unwrap())
        .expect("removes"));
}

#[test]
fn change_scope_normalizes_and_deduplicates_paths() {
    let scope = ChangeScope::new(
        ProjectId::new(1).unwrap(),
        SessionId::new(2).unwrap(),
        OperationId::new(3).unwrap(),
        vec![
            PathBuf::from("./src/lib.rs"),
            PathBuf::from("src/lib.rs"),
            PathBuf::from("README.md"),
        ],
    )
    .expect("valid scope");

    assert_eq!(
        scope.paths(),
        &[PathBuf::from("src/lib.rs"), PathBuf::from("README.md")]
    );
    assert_eq!(scope.project().get(), 1);
    assert_eq!(scope.session().get(), 2);
    assert_eq!(scope.operation().get(), 3);
}

#[test]
fn change_scope_rejects_escaping_paths_and_empty_scopes() {
    assert!(ChangeScope::new(
        ProjectId::new(1).unwrap(),
        SessionId::new(1).unwrap(),
        OperationId::new(1).unwrap(),
        vec![PathBuf::from("../outside.rs")],
    )
    .is_err());

    assert!(ChangeScope::new(
        ProjectId::new(1).unwrap(),
        SessionId::new(1).unwrap(),
        OperationId::new(1).unwrap(),
        Vec::new(),
    )
    .is_err());
}

#[test]
fn change_set_can_be_built_from_tracked_states() {
    let before = FileState::new(ContentHash::from_bytes(b"before"), 6, false);
    let after = FileState::new(ContentHash::from_bytes(b"after"), 5, false);

    let change = FileChange::modified("src/main.rs", before, after).expect("change");
    let set = ChangeSet::new(
        ProjectId::new(1).unwrap(),
        SessionId::new(1).unwrap(),
        OperationId::new(1).unwrap(),
        Timestamp::from_millis(1_700_000_000_000).unwrap(),
        vec![change],
    )
    .expect("change set");

    assert_eq!(set.modified_count(), 1);
    assert_eq!(set.changes()[0].path(), Path::new("src/main.rs"));
    assert_eq!(set.created_at().to_rfc3339(), "2023-11-14T22:13:20.000Z");
    assert_eq!(set.id(), None);

    let recorded = set.with_id(ChangeSetId::new(9).unwrap());
    assert_eq!(recorded.id(), Some(ChangeSetId::new(9).unwrap()));
}

#[test]
fn tracker_draft_detects_a_created_file() {
    let draft = draft(vec![(PathBuf::from("src/new.rs"), PathState::Absent)]);

    let set = draft
        .finalize(vec![(
            PathBuf::from("src/new.rs"),
            PathState::Present(file_state(1)),
        )])
        .expect("finalizes");

    assert_eq!(set.len(), 1);
    assert_eq!(set.created_count(), 1);
    assert_eq!(set.changes()[0].kind(), agentundo_core::ChangeKind::Created);
    assert!(set.changes()[0].before().is_none());
}

#[test]
fn tracker_draft_detects_a_deleted_file() {
    let draft = draft(vec![(
        PathBuf::from("src/old.rs"),
        PathState::Present(file_state(1)),
    )]);

    let set = draft
        .finalize(vec![(PathBuf::from("src/old.rs"), PathState::Absent)])
        .expect("finalizes");

    assert_eq!(set.len(), 1);
    assert_eq!(set.deleted_count(), 1);
    assert_eq!(set.changes()[0].kind(), agentundo_core::ChangeKind::Deleted);
    assert!(set.changes()[0].after().is_none());
}

#[test]
fn tracker_draft_detects_a_modified_file() {
    let draft = draft(vec![(
        PathBuf::from("src/lib.rs"),
        PathState::Present(file_state(1)),
    )]);

    let set = draft
        .finalize(vec![(
            PathBuf::from("src/lib.rs"),
            PathState::Present(file_state(2)),
        )])
        .expect("finalizes");

    assert_eq!(set.len(), 1);
    assert_eq!(set.modified_count(), 1);
    assert_eq!(
        set.changes()[0].kind(),
        agentundo_core::ChangeKind::Modified
    );
}

#[test]
fn tracker_draft_drops_unchanged_paths() {
    let draft = draft(vec![
        (
            PathBuf::from("src/lib.rs"),
            PathState::Present(file_state(1)),
        ),
        (PathBuf::from("src/absent.rs"), PathState::Absent),
    ]);

    let set = draft
        .finalize(vec![
            (
                PathBuf::from("src/lib.rs"),
                PathState::Present(file_state(1)),
            ),
            (PathBuf::from("src/absent.rs"), PathState::Absent),
        ])
        .expect("finalizes");

    assert!(set.is_empty());
}

#[test]
fn recording_tracker_covers_create_modify_delete_and_unchanged_paths() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    std::fs::write(root.join("modified.rs"), b"before").expect("write");
    std::fs::write(root.join("deleted.rs"), b"gone").expect("write");
    std::fs::write(root.join("unchanged.rs"), b"stable").expect("write");

    let scope = ChangeScope::new(
        ProjectId::new(1).unwrap(),
        SessionId::new(2).unwrap(),
        OperationId::new(3).unwrap(),
        vec![
            PathBuf::from("modified.rs"),
            PathBuf::from("deleted.rs"),
            PathBuf::from("unchanged.rs"),
            PathBuf::from("created.rs"),
        ],
    )
    .expect("scope");

    let tracker: Box<dyn ChangeTracker> = Box::new(RecordingTracker);
    let draft = tracker
        .capture_before(root, &scope)
        .expect("captures before");
    assert_eq!(draft.len(), 4);

    std::fs::write(root.join("modified.rs"), b"after").expect("write");
    std::fs::remove_file(root.join("deleted.rs")).expect("delete");
    std::fs::write(root.join("created.rs"), b"new").expect("write");

    let set = tracker.capture_after(root, &draft).expect("captures after");

    assert_eq!(set.created_count(), 1);
    assert_eq!(set.modified_count(), 1);
    assert_eq!(set.deleted_count(), 1);
    assert_eq!(set.len(), 3);
    assert!(set
        .changes()
        .iter()
        .all(|change| change.path() != Path::new("unchanged.rs")));
}

#[test]
fn change_tracker_contract_enforces_two_phases() {
    struct NoopTracker;

    impl ChangeTracker for NoopTracker {
        fn capture_before(
            &self,
            _project_root: &Path,
            _scope: &ChangeScope,
        ) -> agentundo_core::CoreResult<DraftChangeSet> {
            Err(CoreError::unsupported("not implemented"))
        }

        fn capture_after(
            &self,
            _project_root: &Path,
            _draft: &DraftChangeSet,
        ) -> agentundo_core::CoreResult<ChangeSet> {
            Err(CoreError::unsupported("not implemented"))
        }
    }

    let tracker: Box<dyn ChangeTracker> = Box::new(NoopTracker);
    let scope = ChangeScope::new(
        ProjectId::new(1).unwrap(),
        SessionId::new(1).unwrap(),
        OperationId::new(1).unwrap(),
        vec![PathBuf::from("src/lib.rs")],
    )
    .unwrap();

    let error = tracker
        .capture_before(Path::new("/work/demo"), &scope)
        .expect_err("unimplemented");
    assert!(matches!(error, CoreError::Unsupported { .. }));
}
