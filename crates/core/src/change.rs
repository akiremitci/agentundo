// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: change.rs
// Author: Ahmet Kiremitci
// Description: File change and change set domain types

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;
use crate::error::{CoreError, CoreResult};
use crate::hash::ContentHash;
use crate::id::{ChangeSetId, OperationId, ProjectId, SessionId};
use crate::path::normalize_relative;

/// State of a single file at a point in time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileState {
    /// Content hash of the file bytes.
    pub hash: ContentHash,
    /// Length of the file in bytes.
    pub size: u64,
    /// Whether the executable bit is set for the owner.
    ///
    /// This is the coarse, cross-platform view: it is the fallback recovery
    /// uses when [`FileState::mode`] is `None`, because a boolean cannot
    /// express permissions such as `0600`.
    pub executable: bool,
    /// Unix permission bits (`0..=0o7777`) as observed on disk.
    /// `None` means the permission bits were never recorded (legacy data).
    pub mode: Option<u32>,
}

impl FileState {
    /// Creates a file state value without recorded permission bits.
    ///
    /// The mode stays `None`, which marks the state as "executable bit only";
    /// call [`FileState::with_mode`] when the real permission bits are known.
    pub fn new(hash: ContentHash, size: u64, executable: bool) -> Self {
        Self {
            hash,
            size,
            executable,
            mode: None,
        }
    }

    /// Records the Unix permission bits of the file.
    ///
    /// Only the permission bits are kept (`0o7777`): the file-type bits and any
    /// platform-specific flags are not part of a file state, so a round trip
    /// through storage restores permissions instead of raw `st_mode` values.
    #[must_use]
    pub fn with_mode(mut self, mode: u32) -> Self {
        self.mode = Some(mode & 0o7777);
        self
    }

    /// Returns the recorded permission bits, when they are known.
    ///
    /// The value is already masked to `0..=0o7777` by [`FileState::with_mode`].
    pub fn recorded_mode(&self) -> Option<u32> {
        self.mode
    }
}

/// State of a tracked path at one point in time.
///
/// Unlike `Option<FileState>`, absence is an explicit variant. A draft change
/// set can therefore remember that a path did not exist before an operation and
/// detect the file as created afterwards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathState {
    /// The path did not exist.
    Absent,
    /// The path existed with this state.
    Present(FileState),
}

impl PathState {
    /// Returns the present state when the path existed.
    pub fn as_present(&self) -> Option<&FileState> {
        match self {
            Self::Absent => None,
            Self::Present(state) => Some(state),
        }
    }

    /// Consumes the state and returns it as an optional file state.
    pub fn into_option(self) -> Option<FileState> {
        match self {
            Self::Absent => None,
            Self::Present(state) => Some(state),
        }
    }

    /// Returns `true` when the path did not exist.
    pub fn is_absent(&self) -> bool {
        matches!(self, Self::Absent)
    }
}

impl From<Option<FileState>> for PathState {
    fn from(state: Option<FileState>) -> Self {
        match state {
            Some(state) => Self::Present(state),
            None => Self::Absent,
        }
    }
}

/// How a file changed inside a tracked operation.
///
/// Renames are recorded as a deletion plus a creation in Phase 1; a dedicated
/// rename variant can be added once the recovery module detects them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeKind {
    /// The file did not exist before the operation.
    Created,
    /// The file existed before and after with different content or metadata.
    Modified,
    /// The file was removed by the operation.
    Deleted,
}

impl ChangeKind {
    /// Returns the stable storage representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Modified => "modified",
            Self::Deleted => "deleted",
        }
    }
}

impl fmt::Display for ChangeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ChangeKind {
    type Err = CoreError;

    fn from_str(value: &str) -> CoreResult<Self> {
        match value {
            "created" => Ok(Self::Created),
            "modified" => Ok(Self::Modified),
            "deleted" => Ok(Self::Deleted),
            other => Err(CoreError::invalid_input(format!(
                "unknown change kind: {other}"
            ))),
        }
    }
}

/// Line-level size of one recorded change.
///
/// The values are computed from the exact before/after bytes when the change is
/// observed. They are absent for a record written without content analysis (an
/// older row or an importer that only had metadata), and an absent value is
/// reported as unknown instead of being estimated from file sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineStats {
    /// Lines present only in the after content.
    pub insertions: u32,
    /// Lines present only in the before content.
    pub deletions: u32,
}

impl LineStats {
    /// Creates line counts.
    pub fn new(insertions: u32, deletions: u32) -> Self {
        Self {
            insertions,
            deletions,
        }
    }
}

/// Before/after record for one file.
///
/// The fields are private because the before/after combination encodes the
/// change kind; [`FileChange::from_states`] is the single validating
/// constructor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    path: PathBuf,
    before: Option<FileState>,
    after: Option<FileState>,
    line_stats: Option<LineStats>,
}

impl FileChange {
    /// Builds a change from two observations.
    ///
    /// Returns `Ok(None)` when both observations are present and equal, which
    /// means the file is unchanged and must not be part of a change set.
    pub fn from_states(
        path: impl AsRef<Path>,
        before: Option<FileState>,
        after: Option<FileState>,
    ) -> CoreResult<Option<Self>> {
        let path = normalize_relative(path.as_ref())?;

        match (&before, &after) {
            (None, None) => Err(CoreError::invalid_input(format!(
                "file {} has neither a before nor an after state",
                path.display()
            ))),
            (Some(before_state), Some(after_state)) if before_state == after_state => Ok(None),
            _ => Ok(Some(Self {
                path,
                before,
                after,
                line_stats: None,
            })),
        }
    }

    /// Records a file that was created during the operation.
    pub fn created(path: impl AsRef<Path>, after: FileState) -> CoreResult<Self> {
        Self::from_states(path, None, Some(after))?
            .ok_or_else(|| CoreError::invalid_input("created file must have an after state"))
    }

    /// Records a file that was modified during the operation.
    pub fn modified(
        path: impl AsRef<Path>,
        before: FileState,
        after: FileState,
    ) -> CoreResult<Self> {
        if before == after {
            return Err(CoreError::invalid_input(format!(
                "modified file {} has identical before and after states",
                path.as_ref().display()
            )));
        }
        Self::from_states(path, Some(before), Some(after))?
            .ok_or_else(|| CoreError::invalid_input("modified file states must differ"))
    }

    /// Records a file that was deleted during the operation.
    pub fn deleted(path: impl AsRef<Path>, before: FileState) -> CoreResult<Self> {
        Self::from_states(path, Some(before), None)?
            .ok_or_else(|| CoreError::invalid_input("deleted file must have a before state"))
    }

    /// Attaches the computed line counts to this change.
    ///
    /// The counts are metadata about the recorded content, never a replacement
    /// for it: a change with unknown counts keeps working everywhere.
    pub fn with_line_stats(mut self, stats: LineStats) -> Self {
        self.line_stats = Some(stats);
        self
    }

    /// Line counts observed for this change, when they were computed.
    pub fn line_stats(&self) -> Option<LineStats> {
        self.line_stats
    }

    /// Project-relative, normalized path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// State of the file before the operation, when it existed.
    pub fn before(&self) -> Option<&FileState> {
        self.before.as_ref()
    }

    /// State of the file after the operation, when it still exists.
    pub fn after(&self) -> Option<&FileState> {
        self.after.as_ref()
    }

    /// Classifies the change; the constructor guarantees a consistent state.
    pub fn kind(&self) -> ChangeKind {
        match (&self.before, &self.after) {
            (None, Some(_)) => ChangeKind::Created,
            (Some(_), None) => ChangeKind::Deleted,
            (Some(_), Some(_)) => ChangeKind::Modified,
            (None, None) => {
                // Fields are private and `from_states` rejects this combination,
                // so reaching this arm means the invariant was violated.
                debug_assert!(false, "FileChange must have a before or an after state");
                ChangeKind::Modified
            }
        }
    }
}

/// A group of file changes belonging to one operation.
///
/// The set is created by the change tracker before persistence, so it has no
/// identifier until the storage backend records it and calls
/// [`ChangeSet::with_id`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeSet {
    id: Option<ChangeSetId>,
    project: ProjectId,
    session: SessionId,
    operation: OperationId,
    created_at: Timestamp,
    changes: Vec<FileChange>,
}

impl ChangeSet {
    /// Creates a change set that has not been persisted yet.
    ///
    /// A change set describes one operation, so each file path may appear at
    /// most once.
    pub fn new(
        project: ProjectId,
        session: SessionId,
        operation: OperationId,
        created_at: Timestamp,
        changes: Vec<FileChange>,
    ) -> CoreResult<Self> {
        Self::validate_unique_paths(&changes)?;
        Ok(Self {
            id: None,
            project,
            session,
            operation,
            created_at,
            changes,
        })
    }

    /// Attaches the identifier assigned by the storage backend.
    pub fn with_id(mut self, id: ChangeSetId) -> Self {
        self.id = Some(id);
        self
    }

    /// Returns a copy of the change set with replaced changes.
    pub fn with_changes(&self, changes: Vec<FileChange>) -> CoreResult<Self> {
        let mut set = Self::new(
            self.project,
            self.session,
            self.operation,
            self.created_at,
            changes,
        )?;
        set.id = self.id;
        Ok(set)
    }

    fn validate_unique_paths(changes: &[FileChange]) -> CoreResult<()> {
        let mut seen = BTreeSet::new();
        for change in changes {
            if !seen.insert(change.path()) {
                return Err(CoreError::invalid_input(format!(
                    "duplicate path in change set: {}",
                    change.path().display()
                )));
            }
        }
        Ok(())
    }

    /// Persistent identifier, absent until the set is recorded.
    pub fn id(&self) -> Option<ChangeSetId> {
        self.id
    }

    /// Project the change set belongs to.
    pub fn project(&self) -> ProjectId {
        self.project
    }

    /// Session the change set belongs to.
    pub fn session(&self) -> SessionId {
        self.session
    }

    /// Operation the change set describes.
    pub fn operation(&self) -> OperationId {
        self.operation
    }

    /// Creation time.
    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }

    /// The recorded file changes.
    pub fn changes(&self) -> &[FileChange] {
        &self.changes
    }

    /// `true` when no file changed.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// Number of recorded changes.
    pub fn len(&self) -> usize {
        self.changes.len()
    }

    /// Number of created files.
    pub fn created_count(&self) -> usize {
        self.count_of(ChangeKind::Created)
    }

    /// Number of modified files.
    pub fn modified_count(&self) -> usize {
        self.count_of(ChangeKind::Modified)
    }

    /// Number of deleted files.
    pub fn deleted_count(&self) -> usize {
        self.count_of(ChangeKind::Deleted)
    }

    fn count_of(&self, kind: ChangeKind) -> usize {
        self.changes
            .iter()
            .filter(|change| change.kind() == kind)
            .count()
    }
}

/// Pre-operation snapshot of every path in a [`crate::ChangeScope`].
///
/// A draft records whether each path was absent or present before the
/// operation. The second tracking phase compares those states with the current
/// ones, which is the only way to detect files that an operation created
/// (absent → present) or deleted (present → absent).
///
/// Drafts carry no identifier: the storage backend assigns a [`ChangeSetId`]
/// when the finalized [`ChangeSet`] is recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftChangeSet {
    project: ProjectId,
    session: SessionId,
    operation: OperationId,
    created_at: Timestamp,
    entries: Vec<(PathBuf, PathState)>,
}

impl DraftChangeSet {
    /// Creates a draft from the observed before states.
    ///
    /// Paths are validated as project-relative, normalized and required to be
    /// unique.
    pub fn new(
        project: ProjectId,
        session: SessionId,
        operation: OperationId,
        created_at: Timestamp,
        entries: impl IntoIterator<Item = (PathBuf, PathState)>,
    ) -> CoreResult<Self> {
        let mut seen = BTreeSet::new();
        let mut normalized = Vec::new();

        for (path, state) in entries {
            let path = normalize_relative(&path)?;
            if !seen.insert(path.clone()) {
                return Err(CoreError::invalid_input(format!(
                    "duplicate path in draft change set: {}",
                    path.display()
                )));
            }
            normalized.push((path, state));
        }

        if normalized.is_empty() {
            return Err(CoreError::invalid_input(
                "draft change set must contain at least one path",
            ));
        }

        Ok(Self {
            project,
            session,
            operation,
            created_at,
            entries: normalized,
        })
    }

    /// Project the draft belongs to.
    pub fn project(&self) -> ProjectId {
        self.project
    }

    /// Session the draft belongs to.
    pub fn session(&self) -> SessionId {
        self.session
    }

    /// Operation being tracked.
    pub fn operation(&self) -> OperationId {
        self.operation
    }

    /// Time the before states were captured.
    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }

    /// Observed before state for one path.
    pub fn before_state(&self, path: &Path) -> Option<&PathState> {
        self.entries
            .iter()
            .find(|(candidate, _)| candidate == path)
            .map(|(_, state)| state)
    }

    /// All tracked paths with their before states.
    pub fn entries(&self) -> &[(PathBuf, PathState)] {
        &self.entries
    }

    /// Number of tracked paths.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when the draft tracks no paths.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Finalizes the draft with the post-operation states.
    ///
    /// Every tracked path must be reported exactly once, including paths that
    /// still exist. Paths whose before and after states are identical are
    /// dropped, so an empty result means the operation changed nothing.
    pub fn finalize(
        &self,
        after_states: impl IntoIterator<Item = (PathBuf, PathState)>,
    ) -> CoreResult<ChangeSet> {
        let mut after = BTreeMap::new();
        for (path, state) in after_states {
            let path = normalize_relative(&path)?;
            if after.insert(path.clone(), state).is_some() {
                return Err(CoreError::invalid_input(format!(
                    "duplicate after state for {}",
                    path.display()
                )));
            }
        }

        let mut changes = Vec::with_capacity(self.entries.len());
        for (path, before) in &self.entries {
            let after_state = after.remove(path).ok_or_else(|| {
                CoreError::invalid_input(format!("missing after state for {}", path.display()))
            })?;

            let before = before.clone().into_option();
            let after = after_state.into_option();

            // An absent path that stayed absent (or an identical state) is not a
            // change and must not reach `FileChange`, which rejects (None, None).
            if before == after {
                continue;
            }

            if let Some(change) = FileChange::from_states(path, before, after)? {
                changes.push(change);
            }
        }

        if let Some((path, _)) = after.into_iter().next() {
            return Err(CoreError::invalid_input(format!(
                "after state for untracked path: {}",
                path.display()
            )));
        }

        ChangeSet::new(
            self.project,
            self.session,
            self.operation,
            self.created_at,
            changes,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(seed: u8) -> FileState {
        FileState::new(ContentHash::from_bytes(&[seed]), u64::from(seed), false)
    }

    fn change_set(changes: Vec<FileChange>) -> ChangeSet {
        ChangeSet::new(
            ProjectId::new(1).unwrap(),
            SessionId::new(1).unwrap(),
            OperationId::new(1).unwrap(),
            Timestamp::EPOCH,
            changes,
        )
        .unwrap()
    }

    fn draft(entries: Vec<(PathBuf, PathState)>) -> DraftChangeSet {
        DraftChangeSet::new(
            ProjectId::new(1).unwrap(),
            SessionId::new(1).unwrap(),
            OperationId::new(1).unwrap(),
            Timestamp::EPOCH,
            entries,
        )
        .unwrap()
    }

    fn present(seed: u8) -> PathState {
        PathState::Present(state(seed))
    }

    #[test]
    fn change_kind_round_trips_through_storage_text() {
        for kind in [
            ChangeKind::Created,
            ChangeKind::Modified,
            ChangeKind::Deleted,
        ] {
            assert_eq!(kind.as_str().parse::<ChangeKind>().unwrap(), kind);
        }
        assert!("renamed".parse::<ChangeKind>().is_err());
    }

    #[test]
    fn classifies_states() {
        let created = FileChange::from_states("src/new.rs", None, Some(state(1)))
            .unwrap()
            .expect("created");
        assert_eq!(created.kind(), ChangeKind::Created);

        let deleted = FileChange::from_states("src/old.rs", Some(state(1)), None)
            .unwrap()
            .expect("deleted");
        assert_eq!(deleted.kind(), ChangeKind::Deleted);

        let modified = FileChange::from_states("src/lib.rs", Some(state(1)), Some(state(2)))
            .unwrap()
            .expect("modified");
        assert_eq!(modified.kind(), ChangeKind::Modified);
    }

    #[test]
    fn permission_modes_are_optional_and_masked() {
        let plain = FileState::new(ContentHash::from_bytes(b"x"), 1, false);
        assert_eq!(plain.recorded_mode(), None);

        // Only permission bits survive: file-type bits are dropped by the setter.
        let recorded = plain.clone().with_mode(0o100_600);
        assert_eq!(recorded.recorded_mode(), Some(0o600));
        assert!(!recorded.executable);

        // The mode participates in equality; callers that must ignore a
        // permission-only difference compare content explicitly.
        assert_ne!(recorded, plain.with_mode(0o644));
    }

    #[test]
    fn unchanged_files_are_dropped() {
        assert!(
            FileChange::from_states("src/lib.rs", Some(state(1)), Some(state(1)))
                .unwrap()
                .is_none()
        );
        assert!(FileChange::from_states("src/lib.rs", None, None).is_err());
    }

    #[test]
    fn paths_are_validated() {
        assert!(FileChange::created("../evil.rs", state(1)).is_err());
        let change = FileChange::created("./src/ok.rs", state(1)).unwrap();
        assert_eq!(change.path(), Path::new("src/ok.rs"));
    }

    #[test]
    fn modified_requires_distinct_states() {
        assert!(FileChange::modified("src/lib.rs", state(1), state(1)).is_err());
    }

    #[test]
    fn change_sets_reject_duplicate_paths() {
        let change = FileChange::created("src/new.rs", state(1)).unwrap();
        let result = ChangeSet::new(
            ProjectId::new(1).unwrap(),
            SessionId::new(1).unwrap(),
            OperationId::new(1).unwrap(),
            Timestamp::EPOCH,
            vec![change.clone(), change],
        );
        assert!(result.is_err());
    }

    #[test]
    fn change_sets_report_counts() {
        let set = change_set(vec![
            FileChange::created("a.rs", state(1)).unwrap(),
            FileChange::modified("b.rs", state(1), state(2)).unwrap(),
            FileChange::deleted("c.rs", state(3)).unwrap(),
        ]);

        assert_eq!(set.len(), 3);
        assert!(!set.is_empty());
        assert_eq!(set.created_count(), 1);
        assert_eq!(set.modified_count(), 1);
        assert_eq!(set.deleted_count(), 1);
        assert_eq!(set.id(), None);
    }

    #[test]
    fn identifiers_are_attached_after_persistence() {
        let id = ChangeSetId::new(7).unwrap();
        let set = change_set(vec![FileChange::created("a.rs", state(1)).unwrap()]).with_id(id);
        assert_eq!(set.id(), Some(id));
    }

    #[test]
    fn with_changes_preserves_metadata_and_identifier() {
        let id = ChangeSetId::new(1).unwrap();
        let set = change_set(vec![FileChange::created("a.rs", state(1)).unwrap()]).with_id(id);

        let rebuilt = set.with_changes(Vec::new()).unwrap();
        assert!(rebuilt.is_empty());
        assert_eq!(rebuilt.id(), set.id());
        assert_eq!(rebuilt.project(), set.project());
    }

    #[test]
    fn path_states_expose_presence_and_absence() {
        assert!(PathState::Absent.is_absent());
        assert!(PathState::Absent.as_present().is_none());
        assert_eq!(PathState::Absent.clone().into_option(), None);

        let present = PathState::from(Some(state(1)));
        assert!(!present.is_absent());
        assert_eq!(present.as_present(), Some(&state(1)));
        assert_eq!(present.into_option(), Some(state(1)));
    }

    #[test]
    fn draft_requires_unique_non_empty_relative_paths() {
        assert!(DraftChangeSet::new(
            ProjectId::new(1).unwrap(),
            SessionId::new(1).unwrap(),
            OperationId::new(1).unwrap(),
            Timestamp::EPOCH,
            Vec::new(),
        )
        .is_err());

        assert!(DraftChangeSet::new(
            ProjectId::new(1).unwrap(),
            SessionId::new(1).unwrap(),
            OperationId::new(1).unwrap(),
            Timestamp::EPOCH,
            vec![
                (PathBuf::from("a.rs"), PathState::Absent),
                (PathBuf::from("./a.rs"), present(1)),
            ],
        )
        .is_err());

        assert!(DraftChangeSet::new(
            ProjectId::new(1).unwrap(),
            SessionId::new(1).unwrap(),
            OperationId::new(1).unwrap(),
            Timestamp::EPOCH,
            vec![(PathBuf::from("../escape.rs"), PathState::Absent)],
        )
        .is_err());
    }

    #[test]
    fn draft_exposes_metadata_and_before_states() {
        let draft = draft(vec![
            (PathBuf::from("./src/lib.rs"), present(1)),
            (PathBuf::from("src/new.rs"), PathState::Absent),
        ]);

        assert_eq!(draft.project().get(), 1);
        assert_eq!(draft.session().get(), 1);
        assert_eq!(draft.operation().get(), 1);
        assert_eq!(draft.created_at(), Timestamp::EPOCH);
        assert_eq!(draft.len(), 2);
        assert!(!draft.is_empty());
        assert_eq!(
            draft.before_state(Path::new("src/lib.rs")),
            Some(&present(1))
        );
        assert!(draft.before_state(Path::new("src/unknown.rs")).is_none());
    }

    #[test]
    fn draft_finalize_detects_created_deleted_modified_and_unchanged_paths() {
        let draft = draft(vec![
            (PathBuf::from("src/created.rs"), PathState::Absent),
            (PathBuf::from("src/deleted.rs"), present(1)),
            (PathBuf::from("src/modified.rs"), present(2)),
            (PathBuf::from("src/unchanged.rs"), present(3)),
        ]);

        let set = draft
            .finalize(vec![
                (PathBuf::from("src/created.rs"), present(4)),
                (PathBuf::from("src/deleted.rs"), PathState::Absent),
                (PathBuf::from("src/modified.rs"), present(5)),
                (PathBuf::from("src/unchanged.rs"), present(3)),
            ])
            .expect("finalizes");

        assert_eq!(set.len(), 3);
        assert_eq!(set.created_count(), 1);
        assert_eq!(set.deleted_count(), 1);
        assert_eq!(set.modified_count(), 1);
        assert_eq!(set.id(), None);

        let created = set
            .changes()
            .iter()
            .find(|change| change.path() == Path::new("src/created.rs"))
            .expect("created change");
        assert_eq!(created.kind(), ChangeKind::Created);
        assert!(created.before().is_none());
        assert_eq!(created.after(), Some(&state(4)));

        let deleted = set
            .changes()
            .iter()
            .find(|change| change.path() == Path::new("src/deleted.rs"))
            .expect("deleted change");
        assert_eq!(deleted.kind(), ChangeKind::Deleted);
        assert_eq!(deleted.before(), Some(&state(1)));
        assert!(deleted.after().is_none());
    }

    #[test]
    fn draft_finalize_requires_a_state_for_every_path() {
        let draft = draft(vec![(PathBuf::from("src/lib.rs"), present(1))]);
        assert!(draft.finalize(Vec::new()).is_err());
    }

    #[test]
    fn draft_finalize_rejects_unknown_and_duplicate_after_states() {
        let draft = draft(vec![(PathBuf::from("src/lib.rs"), present(1))]);

        assert!(draft
            .finalize(vec![
                (PathBuf::from("src/lib.rs"), present(1)),
                (PathBuf::from("src/unknown.rs"), present(2)),
            ])
            .is_err());

        assert!(draft
            .finalize(vec![
                (PathBuf::from("src/lib.rs"), present(1)),
                (PathBuf::from("./src/lib.rs"), present(2)),
            ])
            .is_err());
    }

    #[test]
    fn draft_finalize_keeps_all_paths_unchanged_empty() {
        let draft = draft(vec![
            (PathBuf::from("src/lib.rs"), present(1)),
            (PathBuf::from("src/other.rs"), PathState::Absent),
        ]);

        let set = draft
            .finalize(vec![
                (PathBuf::from("src/lib.rs"), present(1)),
                (PathBuf::from("src/other.rs"), PathState::Absent),
            ])
            .expect("finalizes");

        assert!(set.is_empty());
    }
}
