// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: anchor.rs
// Author: Ahmet Kiremitci
// Description: Anchored (dirfd / handle based) filesystem layer for recovery writes

//! Anchored filesystem layer.
//!
//! ## Why it exists
//!
//! Inspecting a path and then writing it by name is two independent name
//! resolutions. An attacker with write access to a project subdirectory can win
//! that race: rename the parent directory out of the project, replace it with a
//! symlink pointing elsewhere, or swap the target file — and a name based write
//! would then land wherever the name resolves at that moment.
//!
//! [`AnchoredRoot`] resolves the canonical project root **once**, opens it as a
//! directory handle, and performs every read, write, mode change and delete
//! relative to handles derived from that root. The project path is never
//! re-resolved for an operation.
//!
//! ## Validation sequence (Unix)
//!
//! A write is published with `renameat(parent_fd, temp, parent_fd, dest)` where
//! `parent_fd` is the directory handle that was walked from the root with
//! `O_NOFOLLOW`:
//!
//! 1. Before publishing, the parent is re-walked from the root handle and its
//!    `(st_dev, st_ino)` identity is compared with the pinned parent handle. A
//!    moved, replaced or missing parent therefore fails *before* the rename.
//! 2. For a restore, the destination is re-read through the anchored walk and
//!    its hash is compared with the compare-and-swap hash the caller expects.
//! 3. The rename is performed relative to the pinned parent handle.
//! 4. After publishing, the destination is re-read through the anchored walk
//!    and its inode identity is compared with the staged file. A mismatch is
//!    reported as [`AtomicWriteError::NotStable`], which is a *published*
//!    failure: the engine journals the change and rolls the batch back.
//!
//! Deletes follow the same shape (re-walk, identity check, content hash check,
//! `unlinkat`, post-delete re-check). A failing pre-publish validation removes
//! the temporary file through the directory handle and leaves the destination
//! untouched.
//!
//! ## `detect_symlinks = false`
//!
//! The opt-out does not fall back to name based operations. When an ancestor
//! component is a symlink, the validation path is resolved read-only
//! (`readlinkat`/`canonicalize`), the result must start with the canonical
//! project root, and the walk **restarts from the root handle** over the
//! resolved components (still `O_NOFOLLOW`). A symlink that leaves the project
//! is rejected with the existing "path escapes the canonical project root"
//! error. A symlinked leaf is always rejected, in both modes.
//!
//! ## Residual window
//!
//! A directory can still be moved after the pre-publish identity check and
//! before the `renameat`/`unlinkat` call. That window is a single syscall wide
//! and cannot be closed by POSIX (there is no rename relative to a verified
//! parent identity); the check is placed as late as possible to keep it minimal.
//!
//! ## Windows
//!
//! The Windows layer uses handles only: directory and file handles are opened
//! with `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT`, reparse
//! points are rejected through `FILE_ATTRIBUTE_REPARSE_POINT`, identities are
//! compared through `GetFileInformationByHandle` (volume serial + file index),
//! publishing uses `SetFileInformationByHandle(FileRenameInfo)` with the pinned
//! parent as `RootDirectory`, and deletes use `FileDispositionInfo`. If a
//! required primitive is unavailable the operation is refused before any write;
//! there is no path based fallback.

use std::io;
use std::path::Path;

use agentundo_core::ContentHash;

use crate::fs_ops::{AtomicWriteError, CurrentContent, InspectError};

#[cfg(unix)]
#[path = "anchor_unix.rs"]
mod imp;
#[cfg(windows)]
#[path = "anchor_windows.rs"]
mod imp;
#[cfg(not(any(unix, windows)))]
#[path = "anchor_unsupported.rs"]
mod imp;

/// What the destination must still contain immediately before publishing.
pub(crate) enum DestinationState<'a> {
    /// The destination must not exist yet (a file is being created).
    Absent,
    /// The destination must still hold exactly this content (compare-and-swap).
    Hash(&'a ContentHash),
    /// No destination check. Only direct unit tests of the write primitive use
    /// this; every engine path passes `Absent` or `Hash`.
    #[cfg(test)]
    Unchecked,
}

/// Failure of an anchored delete, split by whether the file was removed.
///
/// A delete that already happened must still be recorded for the batch
/// rollback, exactly like a published write, so the two phases are reported
/// separately and never collapsed into one error.
#[derive(Debug)]
pub(crate) enum RemoveError {
    /// The file was not removed; the destination still holds its content.
    NotRemoved(io::Error),
    /// The file was removed, but the anchored re-check could not confirm it.
    /// The caller must record the removal and let the rollback re-create it.
    RemovedButUnverified(io::Error),
}

impl RemoveError {
    /// Returns the underlying I/O error.
    pub(crate) fn into_io(self) -> io::Error {
        match self {
            Self::NotRemoved(source) | Self::RemovedButUnverified(source) => source,
        }
    }
}

impl std::fmt::Display for RemoveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRemoved(source) => write!(formatter, "{source}"),
            Self::RemovedButUnverified(source) => write!(
                formatter,
                "{source} (the file was already removed but could not be verified)"
            ),
        }
    }
}

impl std::error::Error for RemoveError {}

/// A project root opened once, relative to which every operation is anchored.
///
/// The type is intentionally not `Clone`: a second instance would mean a second
/// root handle, and the point is that one handle owns the whole operation.
pub(crate) struct AnchoredRoot {
    inner: imp::Root,
    detect_symlink_ancestors: bool,
}

impl AnchoredRoot {
    /// Opens the canonical project root as a directory handle.
    ///
    /// `detect_symlink_ancestors` is the engine's [`crate::EngineConfig`]
    /// setting: when `false`, an ancestor symlink whose resolution stays inside
    /// the project is resolved read-only and re-walked from the root handle.
    pub(crate) fn open(
        project_root: &Path,
        detect_symlink_ancestors: bool,
    ) -> Result<Self, InspectError> {
        Ok(Self {
            inner: imp::Root::open(project_root)?,
            detect_symlink_ancestors,
        })
    }

    /// Returns the canonical project root this instance is anchored to.
    pub(crate) fn canonical_root(&self) -> &Path {
        self.inner.canonical_root()
    }

    /// Reads the current state of `relative` through the anchored walk.
    pub(crate) fn inspect(
        &self,
        relative: &Path,
        max_file_size: u64,
    ) -> Result<CurrentContent, InspectError> {
        self.inner
            .inspect(relative, self.detect_symlink_ancestors, max_file_size)
    }

    /// Writes `bytes` to `relative` atomically, anchored to the project root.
    ///
    /// The temporary file is created `0o600` in the destination directory, the
    /// bytes are written, fsynced and verified through the open handle, the
    /// destination is validated against `destination`, the file is published
    /// with a directory-relative rename, the published inode is re-verified,
    /// `final_mode` is applied to the destination through the held handle and
    /// the destination directory is fsynced.
    pub(crate) fn atomic_write(
        &self,
        relative: &Path,
        bytes: &[u8],
        staged_expected: Option<&ContentHash>,
        destination: DestinationState<'_>,
        final_mode: Option<u32>,
    ) -> Result<(), AtomicWriteError> {
        self.inner.atomic_write(
            relative,
            bytes,
            staged_expected,
            destination,
            final_mode,
            self.detect_symlink_ancestors,
        )
    }

    /// Removes `relative` after verifying that it still holds `expected`.
    pub(crate) fn remove(
        &self,
        relative: &Path,
        expected: &ContentHash,
    ) -> Result<(), RemoveError> {
        self.inner
            .remove(relative, expected, self.detect_symlink_ancestors)
    }

    /// Returns the content hash stored at `relative`, or `None` when absent.
    pub(crate) fn content_hash(&self, relative: &Path) -> io::Result<Option<ContentHash>> {
        self.inner
            .content_hash(relative, self.detect_symlink_ancestors)
    }

    /// Returns whether `relative` exists, without following a final symlink.
    pub(crate) fn entry_exists(&self, relative: &Path) -> io::Result<bool> {
        self.inner
            .entry_exists(relative, self.detect_symlink_ancestors)
    }

    /// Returns the permission bits of `relative` masked to `0o7777`.
    pub(crate) fn mode_of(&self, relative: &Path) -> io::Result<Option<u32>> {
        self.inner.mode_of(relative, self.detect_symlink_ancestors)
    }

    /// Verifies that `relative` currently holds exactly `expected` content.
    pub(crate) fn verify_hash(&self, relative: &Path, expected: &ContentHash) -> io::Result<bool> {
        Ok(self.content_hash(relative)?.as_ref() == Some(expected))
    }
}
