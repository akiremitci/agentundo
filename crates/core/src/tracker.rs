// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: tracker.rs
// Author: Ahmet Kiremitci
// Description: Change tracking contract between recovery and storage modules

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::change::{ChangeSet, DraftChangeSet};
use crate::error::{CoreError, CoreResult};
use crate::id::{OperationId, ProjectId, SessionId};
use crate::path::normalize_relative;

/// The files an operation is allowed to touch and the identifiers it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeScope {
    project: ProjectId,
    session: SessionId,
    operation: OperationId,
    paths: Vec<PathBuf>,
}

impl ChangeScope {
    /// Creates a scope from raw paths.
    ///
    /// Paths are validated as project-relative, normalized and de-duplicated.
    pub fn new(
        project: ProjectId,
        session: SessionId,
        operation: OperationId,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> CoreResult<Self> {
        let mut seen = BTreeSet::new();
        let mut normalized = Vec::new();

        for path in paths {
            let path = normalize_relative(&path)?;
            if seen.insert(path.clone()) {
                normalized.push(path);
            }
        }

        if normalized.is_empty() {
            return Err(CoreError::invalid_input(
                "change scope must contain at least one path",
            ));
        }

        Ok(Self {
            project,
            session,
            operation,
            paths: normalized,
        })
    }

    /// Project the scope belongs to.
    pub fn project(&self) -> ProjectId {
        self.project
    }

    /// Session the scope belongs to.
    pub fn session(&self) -> SessionId {
        self.session
    }

    /// Operation being tracked.
    pub fn operation(&self) -> OperationId {
        self.operation
    }

    /// Validated, normalized and de-duplicated paths under the project root.
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

/// Two-phase change tracking contract.
///
/// A tracker snapshots the pre-operation state of a scope before an agent runs,
/// then computes the post-operation state afterwards. Both phases store content
/// through a [`crate::SnapshotStore`], which keeps change sets independent of
/// file paths and lets identical content be deduplicated.
///
/// The first phase returns a [`DraftChangeSet`] that explicitly remembers which
/// paths were absent, so files created by the operation are detected instead of
/// silently disappearing from the result.
pub trait ChangeTracker {
    /// Captures the current state of every path in `scope`.
    ///
    /// The returned draft records each path as absent or present together with
    /// its content hash. Paths that do not exist are recorded as
    /// [`crate::PathState::Absent`].
    fn capture_before(
        &self,
        project_root: &Path,
        scope: &ChangeScope,
    ) -> CoreResult<DraftChangeSet>;

    /// Captures the post-operation state and returns the finalized change set.
    ///
    /// Every path tracked by the draft must be reported exactly once. Files
    /// whose before and after states are identical are dropped from the result,
    /// so an empty change set means the operation changed nothing.
    fn capture_after(&self, project_root: &Path, draft: &DraftChangeSet) -> CoreResult<ChangeSet>;
}
