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
//! [`AnchoredRoot`] resolves the canonical project root once, opens it as a
//! directory descriptor or handle, and derives every read, write, mode change
//! and delete from that root. The rest of the sequence is described below
//! exactly as it is implemented; it is deliberately not described as a single
//! syscall or as an atomic transaction.
//!
//! ## Operation sequence
//!
//! An atomic write performs these steps in order:
//!
//! 1. **Root identity re-verification.** The canonical root path is resolved
//!    read-only and its identity is compared with the pinned root descriptor
//!    (Unix: `st_dev` + `st_ino`; Windows: volume serial + file index). A root
//!    that was renamed and replaced fails here, before anything is created.
//! 2. **Walk and pin.** The ancestor components are walked from the root
//!    (Unix: `openat(..., O_NOFOLLOW)`; Windows: path opens plus reparse and
//!    identity checks) and the parent directory is pinned as a descriptor or
//!    handle.
//! 3. **Create the temporary file relative to the pinned parent.** Unix uses
//!    `openat(parent, temp, O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)`. Windows uses
//!    `NtCreateFile` with `RootDirectory = parent handle` and a relative
//!    `UNICODE_STRING` name, so the name is resolved against the pinned handle
//!    and never against a path again.
//! 4. **Write, flush and read back the staged bytes through that handle.** The
//!    staged content is compared with the expected hash before anything is
//!    published.
//! 5. **Pre-publish validation.** The parent is re-walked and its identity is
//!    compared with the pinned parent, and the destination is re-read (bounded
//!    by `max_file_size`) and compared with the compare-and-swap hash or with
//!    absence. A failure here removes the temporary file through the pinned
//!    parent and leaves the destination untouched.
//! 6. **Publish.** Unix: `renameat(parent, temp, parent, dest)`. Windows:
//!    `SetFileInformationByHandle(FileRenameInfo)` on the staged handle with
//!    the pinned parent as `RootDirectory`.
//! 7. **Post-publish check.** The parent and the destination are re-walked and
//!    their identities are compared with the pinned parent and the staged file.
//!    A mismatch is [`AtomicWriteError::NotStable`], a *published* failure: the
//!    engine journals the change and rolls the batch back.
//! 8. **Final mode (Unix).** The resolved bits are applied with `fchmod` on the
//!    handle that was held across the rename, and the destination directory is
//!    fsynced through its descriptor.
//!
//! Deletes follow the same shape: root verification, walk, parent identity
//! re-check, bounded content read and hash comparison, delete, post-delete
//! re-check.
//!
//! ## Destination size limit
//!
//! Every destination read is bounded by the caller's `max_file_size`: the size
//! is taken from the metadata of the already opened destination and a larger
//! destination is refused before its bytes are read. The reads are additionally
//! limited to `max_file_size + 1` bytes, so a file that grows while it is read
//! is refused by the post-read check instead of being buffered without bound —
//! this also covers [`AnchoredRoot::inspect`], which is the planning and
//! pre-write path. An oversized destination is a validation failure (a
//! `NotPublished` refusal for a write, `NotRemoved` for a delete, an inspection
//! error for a verification read), never a silent pass and never a silent
//! truncation.
//!
//! ## Root identity re-verification
//!
//! The canonical root is opened once and its identity is recorded. The *path*
//! is then re-resolved read-only before every mutating anchored operation and
//! must still name the same directory. Threat model: an attacker who can write
//! to the directory *outside* the project can rename the project root and put a
//! different directory at its old path. Without this check the pinned root would
//! keep pointing at a directory that is no longer what the project path names.
//! The check is a read-only path resolution (a `canonicalize` plus a re-open and
//! identity comparison); the actual I/O stays anchored to the pinned root and
//! never uses the re-resolved path. It covers apply, rollback and the delete
//! phase of a recovery operation, because every one of them enters through
//! [`AnchoredRoot::atomic_write`] or [`AnchoredRoot::remove`].
//!
//! ## `detect_symlinks = false`
//!
//! The opt-out does not fall back to unvalidated name based operations. When an
//! ancestor component is a symlink, its target is resolved read-only, the result
//! must stay inside the canonical project root, and the walk **restarts from the
//! root** over the resolved components (still rejecting a symlinked leaf). A
//! symlink that leaves the project is rejected with the existing "path escapes
//! the canonical project root" error. A symlinked leaf is always rejected, in
//! both modes.
//!
//! ## Residual windows
//!
//! A directory can still be swapped after the last name based check. On Unix the
//! remaining interval is the sequence of anchored calls that publish the
//! temporary file: the pre-publish identity check, the destination comparison,
//! `renameat`/`unlinkat` and the post-publish check are separate syscalls, and
//! POSIX offers no rename relative to a verified parent identity, so a swap that
//! wins the race inside that interval is detected by the post-publish check and
//! reported as `NotStable` rather than prevented. On Windows the parent handle is
//! obtained by opening a path, so the interval includes that open; the content
//! write itself is handle relative, and a retargeted destination is likewise
//! caught by the post-publish identity check.
//!
//! ## Windows
//!
//! Directories and files are opened with
//! `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT`; reparse points
//! are rejected through `FILE_ATTRIBUTE_REPARSE_POINT`; identities are compared
//! through `GetFileInformationByHandle` (volume serial + file index). The
//! temporary file is created with `NtCreateFile` relative to the pinned parent
//! handle (`RootDirectory` + relative `UNICODE_STRING`, `FILE_CREATE`,
//! `FILE_NON_DIRECTORY_FILE`, `FILE_OPEN_REPARSE_POINT`), the destination is
//! validated through a relative open of the pinned parent, publishing uses
//! `SetFileInformationByHandle(FileRenameInfo)` with the pinned parent as
//! `RootDirectory`, and deletes read and mark the file for deletion through one
//! relative handle (`FileDispositionInfo`). If a required primitive is
//! unavailable the operation is refused before any write; there is no path based
//! fallback.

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
    ///
    /// Unix only: the Windows write primitive always validates a real
    /// destination state, so the variant would be dead code there.
    #[cfg(all(test, unix))]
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

/// How the post-delete existence re-check is interpreted.
///
/// Windows cannot observe the absence of the name directly after
/// `FileDispositionInfo`: the name is unlinked when the last handle closes, and
/// while any other handle is still open a fresh open fails with
/// `STATUS_DELETE_PENDING` instead of `STATUS_OBJECT_NAME_NOT_FOUND`. The
/// decision is therefore kept platform neutral and unit tested on every host,
/// not only where the handle based delete runs.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeleteVerification {
    /// The name is gone or delete-pending: the delete took effect.
    Removed,
    /// The name is still resolvable: the delete did not take effect.
    StillPresent,
    /// The re-check failed for an unrelated reason, so the state is unknown.
    Unverified,
}

/// `ERROR_DELETE_PENDING` (`STATUS_DELETE_PENDING`): the name is still present
/// only because another handle keeps the file open. It cannot be opened for any
/// access and disappears when that handle closes, so the delete is in effect.
#[cfg(any(windows, test))]
pub(crate) const ERROR_DELETE_PENDING: i32 = 303;

/// Classifies a fresh relative open performed after the disposition was set.
///
/// Only a missing name or a delete-pending name prove that the delete took
/// effect: a successful open means the file is still there, and any other error
/// leaves the state unknown. The mapping never turns an unknown outcome into a
/// success, so a silently failed delete can never be reported as removed.
#[cfg(any(windows, test))]
pub(crate) fn classify_delete_recheck(recheck: &io::Result<()>) -> DeleteVerification {
    match recheck {
        Ok(()) => DeleteVerification::StillPresent,
        Err(error) if error.kind() == io::ErrorKind::NotFound => DeleteVerification::Removed,
        Err(error) if error.raw_os_error() == Some(ERROR_DELETE_PENDING) => {
            DeleteVerification::Removed
        }
        Err(_) => DeleteVerification::Unverified,
    }
}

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

    /// Re-verifies that the canonical root path still names the pinned root.
    ///
    /// The path is resolved read-only and its identity is compared with the
    /// descriptor/handle recorded at [`AnchoredRoot::open`]. It is called before
    /// every mutating operation, so a root that was renamed and replaced outside
    /// the project is refused before any write. See the module documentation for
    /// the threat model and the residual windows.
    fn verify_root(&self) -> io::Result<()> {
        #[cfg(test)]
        crate::fs_ops::run_root_verify_hook(self.inner.canonical_root());
        self.inner.verify_root()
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
    /// The temporary file is created `0o600` next to the destination relative to
    /// the pinned parent (never by resolving a path again), the bytes are
    /// written, fsynced and verified through the open handle, the destination is
    /// validated against `destination` (bounded by `max_file_size`), the file is
    /// published, the published inode is re-verified, `final_mode` is applied to
    /// the destination through the held handle and the destination directory is
    /// fsynced.
    ///
    /// The root identity is re-verified first; a root path that no longer names
    /// the pinned root is refused as `NotPublished`.
    pub(crate) fn atomic_write(
        &self,
        relative: &Path,
        bytes: &[u8],
        staged_expected: Option<&ContentHash>,
        destination: DestinationState<'_>,
        final_mode: Option<u32>,
        max_file_size: u64,
    ) -> Result<(), AtomicWriteError> {
        self.verify_root().map_err(AtomicWriteError::NotPublished)?;
        self.inner.atomic_write(
            relative,
            bytes,
            staged_expected,
            destination,
            final_mode,
            self.detect_symlink_ancestors,
            max_file_size,
        )
    }

    /// Removes `relative` after verifying that it still holds `expected`.
    ///
    /// The content read is bounded by `max_file_size`; an oversized destination
    /// is refused as `NotRemoved`. The root identity is re-verified first.
    pub(crate) fn remove(
        &self,
        relative: &Path,
        expected: &ContentHash,
        max_file_size: u64,
    ) -> Result<(), RemoveError> {
        self.verify_root().map_err(RemoveError::NotRemoved)?;
        self.inner.remove(
            relative,
            expected,
            self.detect_symlink_ancestors,
            max_file_size,
        )
    }

    /// Returns the content hash stored at `relative`, or `None` when absent.
    ///
    /// The read is bounded by `max_file_size`; an oversized file yields an error
    /// instead of being read into memory.
    pub(crate) fn content_hash(
        &self,
        relative: &Path,
        max_file_size: u64,
    ) -> io::Result<Option<ContentHash>> {
        self.inner
            .content_hash(relative, self.detect_symlink_ancestors, max_file_size)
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
    ///
    /// The read is bounded by `max_file_size` like any other destination read.
    pub(crate) fn verify_hash(
        &self,
        relative: &Path,
        expected: &ContentHash,
        max_file_size: u64,
    ) -> io::Result<bool> {
        Ok(self.content_hash(relative, max_file_size)?.as_ref() == Some(expected))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A successful re-open means the name still exists: the delete did not
    /// take effect and must never be reported as removed.
    #[test]
    fn a_successful_post_delete_open_is_still_present() {
        assert_eq!(
            classify_delete_recheck(&Ok(())),
            DeleteVerification::StillPresent
        );
    }

    /// A missing name is the normal evidence of a completed delete.
    #[test]
    fn a_missing_post_delete_name_is_removed() {
        let missing = Err(io::Error::from(io::ErrorKind::NotFound));
        assert_eq!(
            classify_delete_recheck(&missing),
            DeleteVerification::Removed
        );
    }

    /// `ERROR_DELETE_PENDING` (303) is the Windows evidence that the disposition
    /// took effect while another handle keeps the name alive; Rust does not map
    /// it to `NotFound`, so it needs its own arm.
    #[test]
    fn a_delete_pending_post_delete_open_is_removed() {
        let pending = Err(io::Error::from_raw_os_error(ERROR_DELETE_PENDING));
        assert_eq!(
            classify_delete_recheck(&pending),
            DeleteVerification::Removed
        );
    }

    /// Any other error leaves the outcome unknown: it must stay a
    /// `RemovedButUnverified` failure, never a success.
    #[test]
    fn an_unrelated_post_delete_error_is_unverified() {
        // 32 = ERROR_SHARING_VIOLATION, 5 = ERROR_ACCESS_DENIED.
        for raw in [32, 5] {
            let error = Err(io::Error::from_raw_os_error(raw));
            assert_eq!(
                classify_delete_recheck(&error),
                DeleteVerification::Unverified,
                "raw OS error {raw} must not be classified as removed"
            );
        }
        let denied = Err(io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(
            classify_delete_recheck(&denied),
            DeleteVerification::Unverified
        );
    }
}
