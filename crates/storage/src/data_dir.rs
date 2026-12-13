// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: data_dir.rs
// Author: Ahmet Kiremitci
// Description: Platform aware resolution of AgentUndo's application data directory

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{StorageError, StorageResult};
use crate::permissions::restrict_to_owner;

/// Environment variable that overrides the platform data directory.
///
/// Used by tests and by users who keep their data on a different volume.
pub const DATA_DIR_ENV_VAR: &str = "AGENTUNDO_DATA_DIR";

/// File name of the SQLite database inside the data directory.
pub const DATABASE_FILE_NAME: &str = "agentundo.sqlite3";

/// Directory name of the content-addressed snapshot blobs.
pub const BLOBS_DIR_NAME: &str = "snapshots";

/// Operating system families with different data directory conventions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// macOS: `~/Library/Application Support/AgentUndo`.
    MacOs,
    /// Windows: `%APPDATA%\AgentUndo`.
    Windows,
    /// Linux and other Unix systems: `$XDG_DATA_HOME/agentundo`.
    Linux,
}

impl Platform {
    /// Returns the platform this binary was compiled for.
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Resolved locations of everything AgentUndo persists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPaths {
    root: PathBuf,
}

impl DataPaths {
    /// Uses an explicit data directory.
    ///
    /// The path must be absolute: a relative data directory would silently move
    /// the database when the process changes its working directory.
    pub fn from_root(root: impl Into<PathBuf>) -> StorageResult<Self> {
        let root = root.into();
        if root.as_os_str().is_empty() {
            return Err(StorageError::InvalidPath {
                path: root,
                reason: "data directory must not be empty",
            });
        }
        if !root.is_absolute() {
            return Err(StorageError::InvalidPath {
                path: root,
                reason: "data directory must be absolute",
            });
        }
        Ok(Self { root })
    }

    /// Resolves the data directory from the process environment.
    pub fn resolve() -> StorageResult<Self> {
        Self::resolve_with(Platform::current(), |key| {
            std::env::var_os(key).and_then(|value| value.into_string().ok())
        })
    }

    /// Resolves the data directory for an explicit platform and environment.
    ///
    /// The environment is injected so that the resolution rules can be tested
    /// on every platform without mutating global process state.
    pub fn resolve_with(
        platform: Platform,
        env: impl Fn(&str) -> Option<String>,
    ) -> StorageResult<Self> {
        if let Some(overridden) = env(DATA_DIR_ENV_VAR).filter(|value| !value.trim().is_empty()) {
            return Self::from_root(PathBuf::from(overridden));
        }

        let root = match platform {
            Platform::MacOs => home_dir(&env)?
                .join("Library")
                .join("Application Support")
                .join("AgentUndo"),
            Platform::Windows => {
                let app_data = env("APPDATA")
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| {
                        missing_env("APPDATA", "the Windows application data directory")
                    })?;
                PathBuf::from(app_data).join("AgentUndo")
            }
            Platform::Linux => match env("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
            {
                Some(xdg_data_home) => xdg_data_home.join("agentundo"),
                None => home_dir(&env)?
                    .join(".local")
                    .join("share")
                    .join("agentundo"),
            },
        };

        Self::from_root(root)
    }

    /// Absolute root of the data directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Absolute path of the SQLite database file.
    pub fn database_path(&self) -> PathBuf {
        self.root.join(DATABASE_FILE_NAME)
    }

    /// Absolute path of the snapshot blob directory.
    pub fn blobs_dir(&self) -> PathBuf {
        self.root.join(BLOBS_DIR_NAME)
    }

    /// Creates the data directory tree with owner-only permissions.
    ///
    /// Snapshot content is a copy of user source code, so it must not be
    /// world-readable on multi-user Unix systems.
    pub fn ensure_created(&self) -> StorageResult<()> {
        create_private_dir(&self.root)?;
        create_private_dir(&self.blobs_dir())?;
        Ok(())
    }
}

fn home_dir(env: &impl Fn(&str) -> Option<String>) -> StorageResult<PathBuf> {
    env("HOME")
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| missing_env("HOME", "the user home directory"))
}

fn missing_env(variable: &'static str, purpose: &'static str) -> StorageError {
    StorageError::Unsupported {
        message: format!("{variable} is not set; cannot determine {purpose}"),
    }
}

fn create_private_dir(path: &Path) -> StorageResult<()> {
    fs::create_dir_all(path).map_err(|source| StorageError::io("create data directory", source))?;

    let metadata =
        fs::metadata(path).map_err(|source| StorageError::io("inspect data directory", source))?;
    if !metadata.is_dir() {
        return Err(StorageError::InvalidPath {
            path: path.to_path_buf(),
            reason: "data directory path exists but is not a directory",
        });
    }

    // Tighten on every open: a directory created by an older build or by hand
    // may still be group or world accessible.
    restrict_to_owner(path, 0o700)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        move |key| map.get(key).cloned()
    }

    /// Returns an absolute path for a simulated environment.
    ///
    /// `DataPaths` validates absoluteness with the *host* rules, so a literal
    /// POSIX path is not absolute on Windows and a drive path is relative on
    /// Unix. The resolution rules under test are host independent, so every
    /// input is built from an absolute path for the host running the test.
    fn absolute(base: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!(r"C:\{base}"))
        } else {
            PathBuf::from(format!("/{base}"))
        }
    }

    #[test]
    fn override_takes_precedence_on_every_platform() {
        let overridden = absolute("agentundo-test");
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let paths = DataPaths::resolve_with(
                platform,
                environment(&[(DATA_DIR_ENV_VAR, overridden.to_str().expect("utf-8"))]),
            )
            .expect("resolves");
            assert_eq!(paths.root(), overridden);
        }
    }

    #[test]
    fn macos_uses_application_support() {
        let home = absolute("Users/tester");
        let paths = DataPaths::resolve_with(
            Platform::MacOs,
            environment(&[("HOME", home.to_str().unwrap())]),
        )
        .expect("resolves");
        assert_eq!(
            paths.root(),
            home.join("Library")
                .join("Application Support")
                .join("AgentUndo")
        );
    }

    #[test]
    fn linux_prefers_xdg_data_home() {
        let home = absolute("home/tester");
        let xdg_data_home = absolute("data/tester");
        let paths = DataPaths::resolve_with(
            Platform::Linux,
            environment(&[
                ("HOME", home.to_str().unwrap()),
                ("XDG_DATA_HOME", xdg_data_home.to_str().unwrap()),
            ]),
        )
        .expect("resolves");
        assert_eq!(paths.root(), xdg_data_home.join("agentundo"));
    }

    #[test]
    fn linux_ignores_relative_xdg_data_home() {
        let home = absolute("home/tester");
        let paths = DataPaths::resolve_with(
            Platform::Linux,
            environment(&[
                ("HOME", home.to_str().unwrap()),
                ("XDG_DATA_HOME", "relative/data"),
            ]),
        )
        .expect("resolves");
        assert_eq!(
            paths.root(),
            home.join(".local").join("share").join("agentundo")
        );
    }

    #[test]
    fn windows_uses_appdata() {
        // The exact spelling is host dependent; the joining rule is not.
        let app_data = if cfg!(windows) {
            "C:\\Users\\tester\\AppData\\Roaming"
        } else {
            "/appdata/roaming"
        };
        let paths =
            DataPaths::resolve_with(Platform::Windows, environment(&[("APPDATA", app_data)]))
                .expect("resolves");
        assert_eq!(paths.root(), Path::new(app_data).join("AgentUndo"));
    }

    #[test]
    fn missing_home_is_reported() {
        let error = DataPaths::resolve_with(Platform::Linux, environment(&[]))
            .expect_err("HOME is required");
        assert!(error.to_string().contains("HOME"));
    }

    #[test]
    fn relative_overrides_are_rejected() {
        let error = DataPaths::resolve_with(
            Platform::Linux,
            environment(&[(DATA_DIR_ENV_VAR, "relative/path")]),
        )
        .expect_err("relative override");
        assert!(matches!(error, StorageError::InvalidPath { .. }));
    }

    #[test]
    fn blank_override_falls_back_to_platform_default() {
        let home = absolute("home/tester");
        let paths = DataPaths::resolve_with(
            Platform::Linux,
            environment(&[(DATA_DIR_ENV_VAR, "   "), ("HOME", home.to_str().unwrap())]),
        )
        .expect("resolves");
        assert_eq!(
            paths.root(),
            home.join(".local").join("share").join("agentundo")
        );
    }

    #[test]
    fn database_and_blob_paths_live_inside_the_root() {
        let root = absolute("agentundo");
        let paths = DataPaths::from_root(root.clone()).expect("valid root");
        assert_eq!(paths.database_path(), root.join(DATABASE_FILE_NAME));
        assert_eq!(paths.blobs_dir(), root.join(BLOBS_DIR_NAME));
    }

    #[test]
    fn ensure_created_builds_the_directory_tree() {
        let temp = tempfile::tempdir().expect("temp dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid root");
        paths.ensure_created().expect("creates directories");
        assert!(paths.root().is_dir());
        assert!(paths.blobs_dir().is_dir());

        // Calling it again is idempotent.
        paths.ensure_created().expect("still fine");
    }
}
