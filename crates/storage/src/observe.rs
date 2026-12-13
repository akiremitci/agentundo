// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: observe.rs
// Author: Ahmet Kiremitci
// Description: Safety-checked working-tree observation shared by the watcher and adapters

//! Safety-checked observation of the working tree.
//!
//! Integrations report *paths*, never file bytes. This module is the one place
//! that turns a reported path into a recorded [`FileChange`]:
//!
//! 1. no component of the path may be a symbolic link,
//! 2. the path must stay inside the project and be relative,
//! 3. a file above the size limit is skipped instead of read,
//! 4. the previous state is the newest recorded revision of the same project.
//!
//! Because the built-in watcher and every adapter go through the same reader, an
//! adapter cannot bypass the symbolic-link rule, inject content the user did not
//! write, or record a file outside the project. The reader is deliberately
//! conservative: anything suspicious is an error for the caller to report, never
//! a silently followed path.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use agentundo_core::path::to_portable_string;
use agentundo_core::{FileChange, FileState, ProjectId, SnapshotStore};

use crate::error::{StorageError, StorageResult};
use crate::storage::Storage;

/// Maximum file size an integration may snapshot.
///
/// A larger file is skipped and reported, never read into memory, so a stray
/// multi-gigabyte artifact cannot make a background integration allocate without
/// bound.
pub const MAX_OBSERVED_FILE_SIZE: u64 = 8 * 1024 * 1024;

/// Directory names no integration follows.
///
/// `node_modules`, `target` and `dist` are build output with enormous churn;
/// `.git` and `.agentundo` are internal state. Recording them would flood the
/// history with noise the user never asked for.
pub const SKIPPED_DIRECTORIES: &[&str] = &[".git", ".agentundo", "node_modules", "target", "dist"];

/// How one observed path is treated.
#[derive(Debug)]
pub enum Observation {
    /// The path does not exist any more.
    Missing,
    /// The path exists but is not a regular file that may be read.
    Skipped,
    /// A regular file that was read successfully.
    File(ObservedContent),
}

/// Content of one safely read file.
#[derive(Debug)]
pub struct ObservedContent {
    /// File bytes.
    pub bytes: Vec<u8>,
    /// Whether any executable bit is set.
    pub executable: bool,
    /// Permission bits; `None` off Unix.
    pub mode: Option<u32>,
}

/// Rejects paths inside build output and internal state directories.
pub fn is_relevant_path(path: &Path) -> bool {
    path.components().all(|component| match component {
        Component::Normal(name) => {
            let name = name.to_string_lossy();
            !SKIPPED_DIRECTORIES.contains(&name.as_ref())
        }
        _ => true,
    })
}

/// Reads one working-tree file without ever following a symbolic link.
pub fn read_observed(root: &Path, relative: &Path) -> StorageResult<Observation> {
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(StorageError::InvalidPath {
            path: relative.to_path_buf(),
            reason: "an observed path must be a normalized relative path",
        });
    }

    let mut current = root.to_path_buf();
    for (index, component) in relative.components().enumerate() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(StorageError::InvalidPath {
                        path: relative.to_path_buf(),
                        reason: "a symbolic link is never followed",
                    });
                }
                let is_last = index + 1 == relative.components().count();
                if is_last {
                    if !metadata.is_file() {
                        return Ok(Observation::Skipped);
                    }
                    if metadata.len() > MAX_OBSERVED_FILE_SIZE {
                        return Err(StorageError::InvalidInput {
                            message: format!(
                                "an observed file is larger than {} bytes: {}",
                                MAX_OBSERVED_FILE_SIZE,
                                to_portable_string(relative)
                            ),
                        });
                    }
                } else if !metadata.is_dir() {
                    return Ok(Observation::Skipped);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Observation::Missing)
            }
            Err(error) => return Err(StorageError::io("cannot inspect an observed path", error)),
        }
    }

    let metadata = fs::symlink_metadata(&current)
        .map_err(|error| StorageError::io("cannot inspect an observed path", error))?;
    let bytes = fs::read(&current)
        .map_err(|error| StorageError::io("cannot read an observed file", error))?;
    Ok(Observation::File(ObservedContent {
        bytes,
        executable: is_executable(&metadata),
        mode: file_mode(&metadata),
    }))
}

/// Computes exact inserted and deleted line counts for a recorded change.
///
/// `None` covers a missing side that was not recorded and a binary file. A
/// binary file's byte-level "lines" would be meaningless, so no count is
/// claimed for it.
fn line_stats(before: Option<&[u8]>, after: Option<&[u8]>) -> Option<agentundo_core::LineStats> {
    if before.is_none() && after.is_none() {
        return None;
    }
    if before.is_some_and(is_binary) || after.is_some_and(is_binary) {
        return None;
    }
    let before = before.unwrap_or_default();
    let after = after.unwrap_or_default();
    let hunks = agentundo_diff::generate_hunks(before, after).ok()?;
    let insertions: usize = hunks.iter().map(|hunk| hunk.after_lines.len()).sum();
    let deletions: usize = hunks.iter().map(|hunk| hunk.before_lines.len()).sum();
    Some(agentundo_core::LineStats::new(
        u32::try_from(insertions).unwrap_or(u32::MAX),
        u32::try_from(deletions).unwrap_or(u32::MAX),
    ))
}

/// Returns whether content carries a NUL byte in its leading bytes.
fn is_binary(bytes: &[u8]) -> bool {
    const PROBE: usize = 8000;
    bytes.iter().take(PROBE).any(|byte| *byte == 0)
}

/// Builds the recorded change set of a batch of observed paths.
///
/// Paths whose tracked state did not change are dropped, so a repeated
/// observation never produces an empty or duplicated change set. The caller
/// stores the result through the shared ingest path.
pub fn observe_changes(
    storage: &Storage,
    project: ProjectId,
    root: &Path,
    relatives: &BTreeSet<PathBuf>,
) -> StorageResult<Vec<FileChange>> {
    let snapshots = storage.snapshots()?;
    let mut changes = Vec::new();

    for relative in relatives {
        let previous = previous_state(storage, project, relative)?;
        let (after, after_bytes) = match read_observed(root, relative)? {
            Observation::Missing => (None, None),
            Observation::Skipped => continue,
            Observation::File(file) => {
                let stored = snapshots.store_bytes(&file.bytes)?;
                let mut state = FileState::new(stored.hash, stored.size, file.executable);
                if let Some(mode) = file.mode {
                    state = state.with_mode(mode);
                }
                (Some(state), Some(file.bytes))
            }
        };

        if same_tracked_state(&previous, &after) {
            continue;
        }
        if let Some(change) = FileChange::from_states(relative, previous, after)? {
            // Counts come from the exact recorded bytes. A missing snapshot on
            // either side (a legacy record) or a binary file leaves them
            // unknown; they are never estimated from the file size.
            let before_bytes = change
                .before()
                .and_then(|state| snapshots.read(&state.hash).ok());
            let stats = line_stats(before_bytes.as_deref(), after_bytes.as_deref());
            changes.push(match stats {
                Some(stats) => change.with_line_stats(stats),
                None => change,
            });
        }
    }

    Ok(changes)
}

/// The `after` state of the newest recorded revision of a path.
pub fn previous_state(
    storage: &Storage,
    project: ProjectId,
    relative: &Path,
) -> StorageResult<Option<FileState>> {
    let portable = to_portable_string(relative);
    let change_sets = storage
        .changes()
        .change_sets_for_file(project, relative, 1)?;
    for change_set in &change_sets {
        for change in change_set.changes() {
            if to_portable_string(change.path()) == portable {
                return Ok(change.after().cloned());
            }
        }
    }
    Ok(None)
}

/// Reports whether two tracked states are the same revision.
pub fn same_tracked_state(before: &Option<FileState>, after: &Option<FileState>) -> bool {
    match (before, after) {
        (None, None) => true,
        (Some(before), Some(after)) => {
            before.hash == after.hash
                && before.size == after.size
                && before.executable == after.executable
        }
        _ => false,
    }
}

fn is_executable(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

fn file_mode(metadata: &fs::Metadata) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(metadata.permissions().mode() & 0o7777)
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_output_directories_are_ignored() {
        assert!(is_relevant_path(Path::new("/work/src/main.rs")));
        assert!(!is_relevant_path(Path::new("/work/target/debug/app")));
        assert!(!is_relevant_path(Path::new("/work/.git/HEAD")));
        assert!(!is_relevant_path(Path::new(
            "/work/node_modules/pkg/index.js"
        )));
        assert!(!is_relevant_path(Path::new(
            "/work/.agentundo/project.lock"
        )));
    }

    #[test]
    fn same_state_compares_hash_size_and_executable() {
        let hash = agentundo_core::ContentHash::from_bytes(b"content");
        let before = Some(FileState::new(hash.clone(), 7, false));
        let after = Some(FileState::new(hash, 7, false));
        assert!(same_tracked_state(&before, &after));
        assert!(!same_tracked_state(
            &before,
            &Some(FileState::new(
                agentundo_core::ContentHash::from_bytes(b"other"),
                5,
                false
            ))
        ));
        assert!(!same_tracked_state(&None, &after));
    }

    /// Unix-only: symlink creation needs a platform primitive Windows lacks
    /// without developer mode, so the case cannot run there.
    #[cfg(unix)]
    #[test]
    fn a_symlink_leaf_is_rejected() {
        let temp = tempfile::tempdir().expect("temp dir");
        let outside = temp.path().join("outside.txt");
        fs::write(&outside, b"secret").expect("writes");
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("creates");
        let link = root.join("link.txt");
        std::os::unix::fs::symlink(&outside, &link).expect("creates link");

        let error = read_observed(&root, Path::new("link.txt")).expect_err("must reject");
        assert!(error.to_string().contains("symbolic link"), "{error}");
    }

    #[test]
    fn a_regular_file_is_read_and_missing_and_directories_are_reported() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("creates");
        fs::write(root.join("app.txt"), b"hello").expect("writes");

        match read_observed(&root, Path::new("app.txt")).expect("reads") {
            Observation::File(file) => assert_eq!(file.bytes, b"hello"),
            _ => panic!("expected a file observation"),
        }
        assert!(matches!(
            read_observed(&root, Path::new("missing.txt")).expect("reads"),
            Observation::Missing
        ));
        fs::create_dir(root.join("folder")).expect("creates");
        assert!(matches!(
            read_observed(&root, Path::new("folder")).expect("reads"),
            Observation::Skipped
        ));
    }

    #[test]
    fn absolute_and_parent_paths_are_rejected() {
        let root = Path::new("/work/project");
        assert!(read_observed(root, Path::new("/etc/passwd")).is_err());
        assert!(read_observed(root, Path::new("../outside")).is_err());
    }
}
