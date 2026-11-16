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
    /// when the root belongs to an active project and
    /// [`crate::CoreError::InvalidInput`] when the path does not exist or is not
    /// a directory.
    ///
    /// A root that was soft-removed is reactivated instead of inserted: the
    /// existing row keeps its identifier and its history, `removed_at` is
    /// cleared, `updated_at` is refreshed and the name changes only when one is
    /// supplied. The returned project therefore carries the original identifier.
    fn register(&self, root: &Path, name: Option<&ProjectName>) -> CoreResult<Project>;

    /// Looks up a project by identifier.
    ///
    /// Removed projects remain readable here so that their recorded history is
    /// still reachable; use [`ProjectRepository::list`] or
    /// [`ProjectRepository::find_by_root`] for the active registry.
    fn get(&self, id: ProjectId) -> CoreResult<Option<Project>>;

    /// Looks up an active project by root path.
    ///
    /// Returns `Ok(None)` when the path does not exist on disk or when the
    /// project registered for that root has been removed; other I/O failures
    /// are reported as errors. Hiding a removed project is what makes
    /// re-registration reactivate it and what stops project resolution from
    /// matching a removed project.
    fn find_by_root(&self, root: &Path) -> CoreResult<Option<Project>>;

    /// Lists every active project, ordered by name and then by identifier.
    fn list(&self) -> CoreResult<Vec<Project>>;

    /// Soft-removes a project from the registry.
    ///
    /// Only marks the row as removed (`removed_at`); it NEVER touches the
    /// filesystem — the project folder and its files are left exactly as they
    /// are, and historical records (sessions, change sets, operations) remain
    /// queryable. Returns `Ok(false)` when the project does not exist or is
    /// already removed. Re-registering the same root later reactivates the
    /// project with its original identifier and history.
    fn remove(&self, id: ProjectId) -> CoreResult<bool>;
}
