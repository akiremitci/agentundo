// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: path.rs
// Author: Ahmet Kiremitci
// Description: Path validation helpers shared by change tracking contracts

use std::path::{Component, Path, PathBuf};

use crate::error::{CoreError, CoreResult};

/// Validates a project-relative path and returns its normalized form.
///
/// Tracked paths are always relative to the project root, so absolute paths,
/// Windows prefixes and `..` traversal are rejected. Redundant `.` components
/// are dropped. The returned path is purely lexical; resolving symlinks is the
/// responsibility of the backend that reads the file.
pub fn normalize_relative(path: &Path) -> CoreResult<PathBuf> {
    let mut normalized = PathBuf::new();
    let mut has_component = false;

    for component in path.components() {
        match component {
            Component::Normal(part) => {
                normalized.push(part);
                has_component = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(CoreError::invalid_input(format!(
                    "path must not contain '..': {}",
                    path.display()
                )));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(CoreError::invalid_input(format!(
                    "path must be relative to the project root: {}",
                    path.display()
                )));
            }
        }
    }

    if !has_component {
        return Err(CoreError::invalid_input("path must not be empty"));
    }

    Ok(normalized)
}

/// Renders a relative path as a forward-slash separated string.
///
/// Storage always records paths in this portable form, independent of the host
/// separator, so records stay comparable across platforms.
///
/// Precondition: `path` is a normalized relative path such as the output of
/// [`normalize_relative`]. Components other than `Normal` are skipped, so an
/// unvalidated absolute path or a `..` path would lose information.
pub fn to_portable_string(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_redundant_current_directory_components() {
        assert_eq!(
            normalize_relative(Path::new("./src/./main.rs")).unwrap(),
            PathBuf::from("src/main.rs")
        );
    }

    #[test]
    fn rejects_parent_traversal() {
        assert!(normalize_relative(Path::new("src/../secret")).is_err());
    }

    #[test]
    fn rejects_absolute_paths() {
        assert!(normalize_relative(Path::new("/etc/passwd")).is_err());
    }

    #[test]
    fn rejects_empty_paths() {
        assert!(normalize_relative(Path::new("")).is_err());
        assert!(normalize_relative(Path::new(".")).is_err());
    }

    #[test]
    fn renders_portable_strings() {
        assert_eq!(
            to_portable_string(Path::new("src/nested/file.rs")),
            "src/nested/file.rs"
        );
    }
}
