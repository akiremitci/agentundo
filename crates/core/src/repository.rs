// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: repository.rs
// Author: Ahmet Kiremitci
// Description: Project registration and lookup contract

use std::path::Path;

use crate::error::CoreResult;
use crate::id::ProjectId;
use crate::project::{Project, ProjectName};

/// Persistence contract for monitored projects.
///
/// Implementations own canonicalization: [`ProjectRepository::register`] must
/// resolve the supplied root to its canonical absolute form before storing it,
/// so that one directory is registered exactly once regardless of how the path
/// was spelled by the caller.
pub trait ProjectRepository {
    /// Registers a project root.
    ///
    /// When `name` is `None` the implementation derives a name from the last
    /// component of the canonical root. Returns [`crate::CoreError::Conflict`]
    /// when the root is already registered and
    /// [`crate::CoreError::InvalidInput`] when the path does not exist or is not
    /// a directory.
    fn register(&self, root: &Path, name: Option<&ProjectName>) -> CoreResult<Project>;

    /// Looks up a project by identifier.
    fn get(&self, id: ProjectId) -> CoreResult<Option<Project>>;

    /// Looks up a project by root path.
    ///
    /// Returns `Ok(None)` when the path does not exist on disk; other I/O
    /// failures are reported as errors.
    fn find_by_root(&self, root: &Path) -> CoreResult<Option<Project>>;

    /// Lists every registered project, ordered by name and then by identifier.
    fn list(&self) -> CoreResult<Vec<Project>>;
}
