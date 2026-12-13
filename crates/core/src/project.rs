// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: project.rs
// Author: Ahmet Kiremitci
// Description: Project domain value types

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::clock::Timestamp;
use crate::error::{CoreError, CoreResult};
use crate::id::ProjectId;

/// A validated display name for a registered project.
///
/// Names are trimmed, non-empty, free of control characters and limited to
/// [`ProjectName::MAX_LENGTH`] characters so that they render safely in the
/// desktop UI and in terminal output.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectName(String);

impl ProjectName {
    /// Maximum accepted name length in characters.
    pub const MAX_LENGTH: usize = 128;

    /// Validates and creates a project name.
    pub fn new(value: impl AsRef<str>) -> CoreResult<Self> {
        let trimmed = value.as_ref().trim();
        if trimmed.is_empty() {
            return Err(CoreError::invalid_input("project name must not be empty"));
        }
        if trimmed.chars().count() > Self::MAX_LENGTH {
            return Err(CoreError::invalid_input(format!(
                "project name must be at most {} characters",
                Self::MAX_LENGTH
            )));
        }
        if trimmed.chars().any(|character| character.is_control()) {
            return Err(CoreError::invalid_input(
                "project name must not contain control characters",
            ));
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// Derives a name from the last component of a project root path.
    ///
    /// Used when the user does not pass `--name` to `agentundo init`.
    pub fn derive_from_path(root: &Path) -> CoreResult<Self> {
        let file_name = root
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                CoreError::invalid_input(format!(
                    "cannot derive a project name from {}",
                    root.display()
                ))
            })?;
        Self::new(file_name)
    }

    /// Returns the name as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProjectName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ProjectName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<ProjectName> for String {
    fn from(name: ProjectName) -> Self {
        name.0
    }
}

impl TryFrom<String> for ProjectName {
    type Error = CoreError;

    fn try_from(value: String) -> CoreResult<Self> {
        Self::new(value)
    }
}

impl FromStr for ProjectName {
    type Err = CoreError;

    fn from_str(value: &str) -> CoreResult<Self> {
        Self::new(value)
    }
}

/// A project monitored by AgentUndo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// Persistent identifier.
    pub id: ProjectId,
    /// Human readable name.
    pub name: ProjectName,
    /// Absolute, canonical project root.
    pub root: PathBuf,
    /// Registration time.
    pub created_at: Timestamp,
    /// Time of the last metadata change.
    pub updated_at: Timestamp,
}

impl Project {
    /// Creates a project record.
    ///
    /// The root must be absolute; store implementations canonicalize it before
    /// calling this constructor so that one directory maps to exactly one
    /// project.
    pub fn new(
        id: ProjectId,
        name: ProjectName,
        root: PathBuf,
        created_at: Timestamp,
    ) -> CoreResult<Self> {
        if !root.is_absolute() {
            return Err(CoreError::invalid_input(format!(
                "project root must be absolute: {}",
                root.display()
            )));
        }
        Ok(Self {
            id,
            name,
            root,
            created_at,
            updated_at: created_at,
        })
    }

    /// Returns a copy of the project with a new `updated_at` timestamp.
    pub fn with_updated_at(mut self, updated_at: Timestamp) -> CoreResult<Self> {
        if updated_at < self.created_at {
            return Err(CoreError::invalid_input(
                "project updated_at must not precede created_at",
            ));
        }
        self.updated_at = updated_at;
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_validated() {
        let name = ProjectName::new("  AgentUndo  ").expect("valid name");
        assert_eq!(name.as_str(), "AgentUndo");
        assert!(ProjectName::new("   ").is_err());
        assert!(ProjectName::new("line\nbreak").is_err());
        assert!(ProjectName::new("x".repeat(ProjectName::MAX_LENGTH + 1)).is_err());
    }

    #[test]
    fn names_can_be_derived_from_paths() {
        let name = ProjectName::derive_from_path(Path::new("/work/demo-app")).unwrap();
        assert_eq!(name.as_str(), "demo-app");
        assert!(ProjectName::derive_from_path(Path::new("/")).is_err());
    }

    /// Returns a path that is absolute for the host running the test.
    ///
    /// A literal POSIX path is not absolute on Windows and a drive path is not
    /// absolute on Unix, so the fixture cannot hard-code one spelling.
    fn absolute_root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\work\demo")
        } else {
            PathBuf::from("/work/demo")
        }
    }

    #[test]
    fn projects_require_absolute_roots() {
        let id = ProjectId::new(1).unwrap();
        let name = ProjectName::new("demo").unwrap();
        assert!(Project::new(
            id,
            name.clone(),
            PathBuf::from("relative"),
            Timestamp::EPOCH
        )
        .is_err());
        assert!(Project::new(id, name, absolute_root(), Timestamp::EPOCH).is_ok());
    }

    #[test]
    fn updated_at_cannot_precede_creation() {
        let project = Project::new(
            ProjectId::new(1).unwrap(),
            ProjectName::new("demo").unwrap(),
            absolute_root(),
            Timestamp::from_millis(1_000).unwrap(),
        )
        .unwrap();
        let earlier = Timestamp::from_millis(999).unwrap();
        assert!(project.clone().with_updated_at(earlier).is_err());
        let later = Timestamp::from_millis(2_000).unwrap();
        assert_eq!(project.with_updated_at(later).unwrap().updated_at, later);
    }
}
