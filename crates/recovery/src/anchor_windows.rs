// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: anchor_windows.rs
// Author: Ahmet Kiremitci
// Description: Handle based Windows implementation of the anchored filesystem layer

//! Windows implementation of the anchored filesystem layer.
//!
//! Windows has no `openat`/`renameat`, so the layer anchors on handles:
//!
//! - directories and files are opened through `CreateFileW` (via
//!   `std::fs::OpenOptions` with `access_mode`/`custom_flags`) with
//!   `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT` and full
//!   sharing;
//! - a reparse point (symlink, junction, mount point) is detected through
//!   `FILE_ATTRIBUTE_REPARSE_POINT` from `GetFileInformationByHandle` and is
//!   rejected (the leaf always, an ancestor unless `detect_symlinks = false`);
//! - identities are compared through `GetFileInformationByHandle` (volume serial
//!   number + file index) instead of `st_dev`/`st_ino`;
//! - **the temporary file is created with `NtCreateFile` relative to the pinned
//!   parent handle** (`RootDirectory` plus a relative `UNICODE_STRING` name,
//!   `FILE_CREATE`, `FILE_NON_DIRECTORY_FILE`, `FILE_OPEN_REPARSE_POINT`). The
//!   name is resolved against the handle, so no path is consulted and the staged
//!   content cannot be spilled outside the project even if the parent directory
//!   was replaced by a junction between the walk and the create;
//! - the destination is validated through a relative open of the same pinned
//!   parent handle, so the compare-and-swap read reads the file the publish would
//!   replace instead of a path that may have been retargeted;
//! - publishing uses `NtSetInformationFile(FileRenameInformation)` with the
//!   pinned parent handle as `RootDirectory`, so the rename is relative to the
//!   validated directory handle and not to the path. The Win32 wrapper
//!   `SetFileInformationByHandle(FileRenameInfo)` cannot be used: it rejects a
//!   non-NULL `RootDirectory` with `ERROR_INVALID_PARAMETER`, which is exactly
//!   the anchored form this module depends on;
//! - deleting opens the file through the pinned parent handle with read and
//!   delete access, verifies its content through that handle, sets
//!   `FileDispositionInfo` on the *same* handle — so the verified file and the
//!   deleted file are one object, never two name resolutions — and then closes
//!   that handle before re-opening the name relative to the pinned parent. The
//!   name is unlinked when the last handle closes, so the re-check observes the
//!   result instead of the delete-pending state the verified handle would keep
//!   alive; a missing name **or** `STATUS_DELETE_PENDING` (another handle still
//!   holds the file) proves the delete is in effect, while a successful open is
//!   a `RemovedButUnverified` failure;
//! - durability uses `FlushFileBuffers` on the staged handle. Windows cannot
//!   fsync a directory, so there is deliberately no directory fsync here (the
//!   same behaviour the module had before).
//!
//! ## Root identity re-verification
//!
//! The root handle is opened once and its volume serial + file index are
//! recorded. Before every mutating operation the canonical root path is
//! re-canonicalized and reopened read-only and its identity is compared with the
//! pinned handle. A root that was renamed and replaced is therefore refused
//! before any write. The check is read-only and never performs I/O through the
//! re-resolved path.
//!
//! ## Path based residue
//!
//! A directory handle is obtained by opening its full path, because Windows
//! exposes no path-component-relative directory open that would replace
//! `CreateFileW` here (`NtCreateFile` is only used with a *file* name relative to
//! a directory handle). The guarantees therefore do not rest on the directory
//! open itself (the parent is re-walked and its identity is compared with the
//! pinned handle immediately before validating and publishing, and a mismatch
//! refuses the operation), and every content-affecting step — temp creation,
//! destination validation, publish, delete — is handle relative. The remaining
//! path based steps are the directory walk, the final mode no-op and the
//! read-only post-publish re-check; none of them writes a byte, and the
//! post-publish check reports `NotStable` if the path was retargeted. A window
//! remains in which the *walk itself* pins a directory the path no longer names;
//! it is bounded by the same shape as on Unix (separate syscalls between the
//! re-walk, the identity compare and the relative publish) and is converted into
//! a detected `NotStable` failure rather than a silent outside write.
//!
//! There is no path based fallback for publishing or deleting: the operations
//! either use the primitives above or the module is not compiled for the
//! platform (see `anchor_unsupported.rs`). A host whose `windows-sys` feature set
//! lacks a required entry point fails the build rather than silently degrading.
//!
//! Permission bits are a no-op on Windows (as before): [`CurrentContent::Present`]
//! reports `mode: None`, `final_mode` is ignored and no `chmod` equivalent is
//! attempted. Content, hashing and compare-and-swap behaviour are identical to
//! Unix.
//!
//! Every destination read is bounded by the caller's `max_file_size`: the size is
//! read from the opened handle and an oversized destination is refused before
//! its bytes are read. The reads are additionally limited to `max_file_size + 1`
//! bytes, so a file that grows while it is read is refused by the post-read
//! length check instead of being buffered without limit.

#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::ffi::{c_void, OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Component, Path, PathBuf};

use agentundo_core::ContentHash;
use windows_sys::Win32::Foundation::{
    RtlNtStatusToDosError, GENERIC_READ, GENERIC_WRITE, HANDLE, NTSTATUS, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    FileDispositionInfo, GetFileInformationByHandle, SetFileInformationByHandle,
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_RENAME_INFO,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use super::{
    classify_delete_recheck, DeleteVerification, DestinationState, RemoveError,
    ERROR_DELETE_PENDING,
};
use crate::fs_ops::{self, AtomicWriteError, CurrentContent, InspectError};

/// Upper bound for consecutive opt-out reparse-point resolutions in one walk.
const MAX_SYMLINK_RESOLUTIONS: usize = 8;

// Native create options and dispositions used by the handle-relative opens.
// They are NT-level values, so they are declared here instead of being imported
// from the (feature gated) WDK bindings.
/// `OBJ_CASE_INSENSITIVE`: normal case-insensitive Windows name matching.
const OBJ_CASE_INSENSITIVE: u32 = 0x40;
/// `FILE_CREATE`: create a new file, fail if the name already exists.
const FILE_CREATE: u32 = 2;
/// `FILE_OPEN`: open the existing file, fail if it does not exist.
const FILE_OPEN: u32 = 1;
/// `FILE_NON_DIRECTORY_FILE`: never open a directory.
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
/// `FILE_OPEN_REPARSE_POINT`: never follow a reparse point.
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
/// `FILE_SYNCHRONOUS_IO_NONALERT`: synchronous handle, required by `std::fs`.
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
/// `FileRenameInformation`: the `NtSetInformationFile` class for a rename.
const FILE_RENAME_INFORMATION: u32 = 10;
/// `STATUS_DELETE_PENDING`: the name is unlinked but another handle holds it.
const STATUS_DELETE_PENDING: NTSTATUS = 0xC000_0056_u32 as NTSTATUS;

/// Minimal `OBJECT_ATTRIBUTES` for a single relative `NtCreateFile` call.
///
/// The layout is the documented Win32 ABI (`ULONG Length`, `HANDLE
/// RootDirectory`, `PUNICODE_STRING ObjectName`, `ULONG Attributes`, then two
/// pointers); `#[repr(C)]` inserts the same padding the C declaration has.
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root_directory: HANDLE,
    object_name: *const UNICODE_STRING,
    attributes: u32,
    security_descriptor: *const c_void,
    security_quality_of_service: *const c_void,
}

#[link(name = "ntdll")]
extern "system" {
    /// Creates or opens a file relative to `ObjectAttributes::root_directory`.
    ///
    /// Declared here because `windows-sys` 0.59 does not export the native file
    /// APIs in its `Win32` namespace.
    fn NtCreateFile(
        file_handle: *mut HANDLE,
        desired_access: u32,
        object_attributes: *const ObjectAttributes,
        io_status_block: *mut IO_STATUS_BLOCK,
        allocation_size: *const i64,
        file_attributes: u32,
        share_access: u32,
        create_disposition: u32,
        create_options: u32,
        ea_buffer: *const c_void,
        ea_length: u32,
    ) -> NTSTATUS;

    /// Sets file information relative to an open handle.
    ///
    /// Declared here for the same reason as [`NtCreateFile`]: the rename needs
    /// the native class, which the `windows-sys` bindings do not expose.
    fn NtSetInformationFile(
        file_handle: HANDLE,
        io_status_block: *mut IO_STATUS_BLOCK,
        file_information: *const c_void,
        length: u32,
        file_information_class: u32,
    ) -> NTSTATUS;
}

/// Device/inode equivalent on Windows: volume serial + 64-bit file index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    volume: u32,
    index: u64,
}

/// Reason why the anchored walk could not reach a component.
enum WalkError {
    NotFound,
    Symlink(PathBuf),
    NotDirectory(PathBuf),
    NotFile(PathBuf),
    OutsideRoot(PathBuf),
    Io(io::Error, PathBuf),
}

impl WalkError {
    fn inspect_error(self, relative: &Path) -> InspectError {
        match self {
            Self::NotFound => InspectError::io(
                "cannot inspect path",
                relative,
                &io::Error::from(io::ErrorKind::NotFound),
            ),
            Self::Symlink(_) => InspectError::symlink(relative),
            Self::NotDirectory(_) | Self::NotFile(_) => InspectError::not_a_file(relative),
            Self::OutsideRoot(_) => InspectError::outside_root(relative),
            Self::Io(source, path) => InspectError::io("cannot inspect path", &path, &source),
        }
    }

    fn into_io(self) -> io::Error {
        match self {
            Self::NotFound => io::Error::new(io::ErrorKind::NotFound, "path does not exist"),
            Self::Symlink(path) => io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("symlink detected at {}", path.display()),
            ),
            Self::NotDirectory(path) | Self::NotFile(path) => io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("path is not a regular file: {}", path.display()),
            ),
            Self::OutsideRoot(path) => io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "path escapes the canonical project root: {}",
                    path.display()
                ),
            ),
            Self::Io(source, _) => source,
        }
    }
}

/// The canonical project root, remembered as a path plus its identity.
///
/// Windows does not keep the root directory handle open: every mutating step
/// re-verifies the canonical path and then works through the pinned *parent*
/// handle, so a held root handle would add no guarantee the identity
/// re-verification does not already provide. The handle opened in [`Root::open`]
/// is only used to read the attributes and the identity.
pub(crate) struct Root {
    canonical: PathBuf,
    /// Identity of the root directory, recorded when it was opened.
    identity: Identity,
}

impl Root {
    pub(crate) fn open(project_root: &Path) -> Result<Self, InspectError> {
        let canonical = fs_ops::canonical_project_root(project_root)?;
        let dir = open_directory(&canonical)
            .map_err(|source| InspectError::io("cannot open project root", &canonical, &source))?;
        let attributes = attributes(&dir).map_err(|source| {
            InspectError::io("cannot inspect project root", &canonical, &source)
        })?;
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(InspectError::symlink(&canonical));
        }
        let identity = identity(&dir).map_err(|source| {
            InspectError::io("cannot inspect project root", &canonical, &source)
        })?;
        Ok(Self {
            canonical,
            identity,
        })
    }

    pub(crate) fn canonical_root(&self) -> &Path {
        &self.canonical
    }

    /// Re-verifies that the canonical root path still names the pinned root.
    ///
    /// The path is re-canonicalized and reopened read-only; both the resolved
    /// name and the volume serial + file index must match what was recorded at
    /// `Root::open`. A renamed-and-replaced root is refused before any write, and
    /// no I/O is ever performed through the re-resolved path.
    pub(crate) fn verify_root(&self) -> io::Result<()> {
        let resolved = std::fs::canonicalize(&self.canonical)?;
        if resolved != self.canonical {
            return Err(io::Error::other(format!(
                "the project root path now resolves to {} instead of {}",
                resolved.display(),
                self.canonical.display()
            )));
        }
        let fresh = open_directory(&self.canonical)?;
        let attributes = attributes(&fresh)?;
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other(
                "the project root path is now a reparse point",
            ));
        }
        if identity(&fresh)? != self.identity {
            return Err(io::Error::other(format!(
                "the project root at {} is no longer the directory this operation started with",
                self.canonical.display()
            )));
        }
        Ok(())
    }

    pub(crate) fn inspect(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
        max_file_size: u64,
    ) -> Result<CurrentContent, InspectError> {
        let (ancestors, leaf) = split_relative(relative).map_err(|e| e.inspect_error(relative))?;
        if let Err(error) = self.walk(&ancestors, detect_symlink_ancestors) {
            return match error {
                WalkError::NotFound => Ok(CurrentContent::Absent),
                other => Err(other.inspect_error(relative)),
            };
        }
        let file = match open_leaf(&self.full(&ancestors, &leaf)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(CurrentContent::Absent)
            }
            Err(error) => return Err(InspectError::io("cannot open file", relative, &error)),
        };
        let attributes = attributes(&file)
            .map_err(|source| InspectError::io("cannot inspect file", relative, &source))?;
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(InspectError::symlink(relative));
        }
        if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return Err(InspectError::not_a_file(relative));
        }
        let size = length(&file)
            .map_err(|source| InspectError::io("cannot inspect file", relative, &source))?;
        if size > max_file_size {
            return Err(InspectError::too_large(size, max_file_size));
        }
        let mut file = file;
        // The metadata size only reserves the buffer; the read itself is
        // bounded, so a file that grows while it is read is refused instead of
        // being buffered without limit. A read that reaches the limit plus one
        // byte means the file outgrew `max_file_size` during the read, which is
        // the same refusal as an oversized file (never a silent truncation).
        let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
        (&mut file)
            .take(max_file_size.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|source| InspectError::io("cannot read file", relative, &source))?;
        let read = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if read > max_file_size {
            return Err(InspectError::too_large(read, max_file_size));
        }
        let hash = ContentHash::from_bytes(&bytes);
        Ok(CurrentContent::Present {
            bytes,
            hash,
            mode: None,
        })
    }

    // Every argument is part of the already validated specification of one
    // atomic write; see the Unix implementation for the shared signature rule.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn atomic_write(
        &self,
        relative: &Path,
        bytes: &[u8],
        staged_expected: Option<&ContentHash>,
        destination: DestinationState<'_>,
        final_mode: Option<u32>,
        detect_symlink_ancestors: bool,
        max_file_size: u64,
    ) -> Result<(), AtomicWriteError> {
        let (ancestors, leaf) =
            split_relative(relative).map_err(|e| AtomicWriteError::NotPublished(e.into_io()))?;
        let parent = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| AtomicWriteError::NotPublished(e.into_io()))?;
        let parent_identity = identity(&parent).map_err(AtomicWriteError::NotPublished)?;

        let temp_name = OsString::from(fs_ops::next_temp_name());
        // The temporary file is created **relative to the pinned parent handle**:
        // the name is only resolved against that handle, so replacing the parent
        // directory with a junction after the walk cannot redirect the staged
        // content, and no byte is written before this call has succeeded.
        let file =
            create_temp_relative(&parent, &temp_name).map_err(AtomicWriteError::NotPublished)?;
        // The guard borrows the handle so the temporary file is always cleaned
        // up through that handle, never by name. `File` implements `Write`,
        // `Read` and `Seek` for `&File`, which keeps the borrow shared.
        let mut guard = TempGuard {
            file: &file,
            persisted: false,
        };
        // Display-only path used by the test hooks; no operation ever resolves it.
        #[cfg(test)]
        // Only the POSIX test hook needs the staged file's path; every other
        // step works through the handle, so the path is not built on Windows.
        #[cfg(all(test, unix))]
        let temp_path = self.full(&ancestors, OsStr::new(&temp_name));

        (&file)
            .write_all(bytes)
            .map_err(AtomicWriteError::NotPublished)?;
        (&file).flush().map_err(AtomicWriteError::NotPublished)?;
        file.sync_all().map_err(AtomicWriteError::NotPublished)?;

        // Read-back verification through the staged handle: the temporary file
        // is never re-opened by name before the rename.
        (&file)
            .seek(SeekFrom::Start(0))
            .map_err(AtomicWriteError::NotPublished)?;
        let mut staged = Vec::new();
        (&file)
            .read_to_end(&mut staged)
            .map_err(AtomicWriteError::NotPublished)?;
        let expected_hash = match staged_expected {
            Some(hash) => hash.clone(),
            None => ContentHash::from_bytes(bytes),
        };
        if ContentHash::from_bytes(&staged) != expected_hash {
            return Err(AtomicWriteError::NotPublished(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "staged content for {} does not match the expected hash",
                    relative.display()
                ),
            )));
        }

        // The pre-publish hook exists for the POSIX tests that inspect the
        // staged bits right before the rename; the Windows tests exercise the
        // same window through the destination validation below.
        #[cfg(all(test, unix))]
        if !fs_ops::before_rename_hook(&temp_path) {
            return Err(AtomicWriteError::NotPublished(io::Error::other(
                "the rename was aborted by the test hook",
            )));
        }

        // Pre-publish validation: the pinned parent must still be reachable
        // through the project path and the destination must still hold the
        // compare-and-swap content. The destination is read through a relative
        // open of the pinned parent handle, so the validated file is the file the
        // publish would replace.
        let fresh = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| AtomicWriteError::NotPublished(e.into_io()))?;
        if identity(&fresh).map_err(AtomicWriteError::NotPublished)? != parent_identity {
            return Err(AtomicWriteError::NotPublished(io::Error::other(format!(
                "the parent directory of {} changed before publishing",
                relative.display()
            ))));
        }
        validate_destination(&parent, &leaf, &destination, max_file_size)
            .map_err(AtomicWriteError::NotPublished)?;

        let staged_identity = identity(&file).map_err(AtomicWriteError::NotPublished)?;
        rename_into(&file, &parent, &leaf).map_err(AtomicWriteError::NotPublished)?;
        guard.persist();

        // Test-only observation point: it runs after the rename and before the
        // post-publish check, so a test can replace the published destination and
        // prove the write reports `NotStable` (a published failure).
        #[cfg(test)]
        fs_ops::after_rename_hook(&self.full(&ancestors, &leaf));

        // Post-publish validation: the destination must be the file this write
        // renamed into place, still reachable through the anchored walk.
        let fresh = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| AtomicWriteError::NotStable(e.into_io()))?;
        if identity(&fresh).map_err(AtomicWriteError::NotStable)? != parent_identity {
            return Err(AtomicWriteError::NotStable(io::Error::other(
                "the parent directory changed after publishing the file",
            )));
        }
        let published = open_leaf(&self.full(&ancestors, &leaf))
            .and_then(|file| identity(&file))
            .map_err(AtomicWriteError::NotStable)?;
        if published != staged_identity {
            return Err(AtomicWriteError::NotStable(io::Error::other(
                "the published file is not the one this write renamed into place",
            )));
        }

        // Permission bits are a no-op on Windows and a directory cannot be
        // fsynced; the content was flushed through the staged handle above.
        let _ = final_mode;
        Ok(())
    }

    pub(crate) fn remove(
        &self,
        relative: &Path,
        expected: &ContentHash,
        detect_symlink_ancestors: bool,
        max_file_size: u64,
    ) -> Result<(), RemoveError> {
        let (ancestors, leaf) = split_relative(relative)
            .map_err(|e| delete_failed("cannot resolve the file name", e.into_io()))?;
        let parent = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| delete_failed("cannot reach the parent directory", e.into_io()))?;
        let parent_identity =
            identity(&parent).map_err(|e| delete_failed("cannot identify the parent", e))?;

        let fresh = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| delete_failed("cannot re-check the parent directory", e.into_io()))?;
        if identity(&fresh).map_err(|e| delete_failed("cannot identify the parent", e))?
            != parent_identity
        {
            return Err(RemoveError::NotRemoved(io::Error::other(format!(
                "the parent directory of {} changed before deleting",
                relative.display()
            ))));
        }

        // The file is opened through the pinned parent handle with read and delete
        // access: the content check and the disposition below operate on the same
        // handle, so what was verified is exactly what is deleted.
        let reader = open_relative(
            &parent,
            &leaf,
            FILE_READ_DATA | DELETE | SYNCHRONIZE,
            FILE_OPEN,
        )
        .map_err(|e| delete_failed("cannot open the file for deletion", e))?;
        let attributes =
            attributes(&reader).map_err(|e| delete_failed("cannot inspect the file", e))?;
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(RemoveError::NotRemoved(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("symlink detected at {}", relative.display()),
            )));
        }
        if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return Err(RemoveError::NotRemoved(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("path is not a regular file: {}", relative.display()),
            )));
        }
        let bytes = read_capped(&reader, max_file_size)
            .map_err(|e| delete_failed("cannot read the file", e))?;
        if ContentHash::from_bytes(&bytes) != *expected {
            return Err(RemoveError::NotRemoved(io::Error::other(format!(
                "the content of {} changed before deleting",
                relative.display()
            ))));
        }

        delete_file(&reader).map_err(|e| delete_failed("cannot mark the file for deletion", e))?;
        // The disposition only marks the file: the name is unlinked when the
        // last handle closes. The verified handle is therefore closed *before*
        // the re-check, so the fresh open below observes the unlinked name
        // instead of the delete-pending state this very handle keeps alive.
        drop(reader);

        // The re-check must still prove that the delete is in effect: a missing
        // name, or a delete-pending name that another handle keeps alive, both
        // mean the file can no longer be opened or read. A successful open or
        // an unrelated error is never turned into a success.
        let recheck =
            open_relative(&parent, &leaf, FILE_READ_DATA | SYNCHRONIZE, FILE_OPEN).map(|_| ());
        match classify_delete_recheck(&recheck) {
            DeleteVerification::Removed => Ok(()),
            DeleteVerification::StillPresent => {
                Err(RemoveError::RemovedButUnverified(io::Error::other(
                    format!("{} still exists after the delete", relative.display()),
                )))
            }
            DeleteVerification::Unverified => Err(RemoveError::RemovedButUnverified(
                recheck.expect_err("an unverified re-check carries the I/O error"),
            )),
        }
    }

    pub(crate) fn content_hash(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
        max_file_size: u64,
    ) -> io::Result<Option<ContentHash>> {
        match self.read_leaf(relative, detect_symlink_ancestors, max_file_size)? {
            Some(bytes) => Ok(Some(ContentHash::from_bytes(&bytes))),
            None => Ok(None),
        }
    }

    pub(crate) fn entry_exists(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
    ) -> io::Result<bool> {
        let (ancestors, leaf) = split_relative(relative).map_err(WalkError::into_io)?;
        match self.walk(&ancestors, detect_symlink_ancestors) {
            Ok(_) => {}
            Err(WalkError::NotFound) => return Ok(false),
            Err(error) => return Err(error.into_io()),
        }
        match open_leaf(&self.full(&ancestors, &leaf)) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn mode_of(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
    ) -> io::Result<Option<u32>> {
        // Windows has no POSIX permission bits. The leaf is still opened and
        // verified so a symlink or directory is never reported as a file.
        let (ancestors, leaf) = split_relative(relative).map_err(WalkError::into_io)?;
        match self.walk(&ancestors, detect_symlink_ancestors) {
            Ok(_) => {}
            Err(WalkError::NotFound) => return Ok(None),
            Err(error) => return Err(error.into_io()),
        }
        match open_leaf(&self.full(&ancestors, &leaf)) {
            Ok(file) => {
                let attributes = attributes(&file)?;
                if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("symlink detected at {}", relative.display()),
                    ));
                }
                if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("path is not a regular file: {}", relative.display()),
                    ));
                }
                Ok(None)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Reads a leaf's bytes, or `None` when it (or an ancestor) is absent.
    ///
    /// The size is read from the opened handle and a file larger than
    /// `max_file_size` is refused before its bytes are read.
    fn read_leaf(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
        max_file_size: u64,
    ) -> io::Result<Option<Vec<u8>>> {
        let (ancestors, leaf) = split_relative(relative).map_err(WalkError::into_io)?;
        match self.walk(&ancestors, detect_symlink_ancestors) {
            Ok(_) => {}
            Err(WalkError::NotFound) => return Ok(None),
            Err(error) => return Err(error.into_io()),
        }
        match open_leaf(&self.full(&ancestors, &leaf)) {
            Ok(file) => {
                let attributes = attributes(&file)?;
                if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("symlink detected at {}", relative.display()),
                    ));
                }
                let bytes = read_capped(&file, max_file_size)?;
                Ok(Some(bytes))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Walks `ancestors` from the root handle, rejecting reparse points.
    ///
    /// With `detect_symlink_ancestors` a reparse point is an error. Without it,
    /// the component is resolved read-only, must stay inside the canonical root,
    /// and the walk restarts over the resolved components.
    fn walk(
        &self,
        ancestors: &[OsString],
        detect_symlink_ancestors: bool,
    ) -> Result<File, WalkError> {
        let mut queue: VecDeque<OsString> = ancestors.iter().cloned().collect();
        let mut walked: Vec<OsString> = Vec::new();
        let mut resolutions = 0;

        while let Some(name) = queue.pop_front() {
            let full = self.full(&walked, &name);
            let dir = match open_directory(&full) {
                Ok(dir) => dir,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(WalkError::NotFound)
                }
                Err(error) => return Err(WalkError::Io(error, full)),
            };
            let attributes =
                attributes(&dir).map_err(|error| WalkError::Io(error, full.clone()))?;
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                drop(dir);
                if detect_symlink_ancestors {
                    return Err(WalkError::Symlink(full));
                }
                resolutions += 1;
                if resolutions > MAX_SYMLINK_RESOLUTIONS {
                    return Err(WalkError::Symlink(full));
                }
                let resolved = self.resolve_inside(&walked, &name)?;
                queue = resolved.into_iter().chain(queue).collect();
                walked.clear();
                continue;
            }
            if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
                return Err(WalkError::NotDirectory(full));
            }
            walked.push(name);
        }

        // The last directory component is what later calls use as the pinned
        // parent; re-open it so the returned handle is the validated one.
        open_directory(&self.full(&walked, OsStr::new("")))
            .map_err(|error| WalkError::Io(error, self.full(&walked, OsStr::new(""))))
    }

    /// Resolves an opt-out reparse point read-only and inside the root.
    fn resolve_inside(
        &self,
        walked: &[OsString],
        name: &OsStr,
    ) -> Result<Vec<OsString>, WalkError> {
        let candidate = self.full(walked, name);
        let resolved = std::fs::canonicalize(&candidate)
            .map_err(|error| WalkError::Io(error, candidate.clone()))?;
        let rebuilt = strip_root(&self.canonical, &resolved)
            .ok_or_else(|| WalkError::OutsideRoot(candidate.clone()))?;
        if rebuilt.is_empty() {
            return Err(WalkError::OutsideRoot(candidate));
        }
        Ok(rebuilt)
    }

    /// Builds the absolute path of `name` below the walked components.
    fn full(&self, walked: &[OsString], name: &OsStr) -> PathBuf {
        let mut path = self.canonical.clone();
        for part in walked {
            path.push(part);
        }
        if !name.is_empty() {
            path.push(name);
        }
        path
    }
}

/// Removes the staged temporary file unless the write published it.
struct TempGuard<'a> {
    file: &'a File,
    persisted: bool,
}

impl TempGuard<'_> {
    fn persist(&mut self) {
        self.persisted = true;
    }
}

impl Drop for TempGuard<'_> {
    fn drop(&mut self) {
        if !self.persisted {
            // The temporary file is deleted through its own handle, not by name.
            let _ = delete_file(self.file);
        }
    }
}

/// Splits a project-relative path into ancestor components and a leaf name.
fn split_relative(relative: &Path) -> Result<(Vec<OsString>, OsString), WalkError> {
    let mut ancestors = Vec::new();
    let mut leaf: Option<OsString> = None;
    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                if let Some(previous) = leaf.take() {
                    ancestors.push(previous);
                }
                leaf = Some(part.to_os_string());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(WalkError::NotFile(relative.to_path_buf()));
            }
        }
    }
    match leaf {
        Some(leaf) => Ok((ancestors, leaf)),
        None => Err(WalkError::NotFile(relative.to_path_buf())),
    }
}

/// Returns the components of `candidate` below `root`, case-insensitively.
fn strip_root(root: &Path, candidate: &Path) -> Option<Vec<OsString>> {
    let mut root_components = root.components();
    let mut candidate_components = candidate.components();
    loop {
        match (root_components.next(), candidate_components.next()) {
            (None, None) => return Some(Vec::new()),
            (None, Some(component)) => {
                let mut rest = Vec::new();
                push_component(&mut rest, component)?;
                rest.extend(candidate_components.filter_map(|part| match part {
                    Component::Normal(part) => Some(part.to_os_string()),
                    _ => None,
                }));
                return Some(rest);
            }
            (Some(left), Some(right)) => {
                let left = left.as_os_str().to_string_lossy().to_lowercase();
                let right = right.as_os_str().to_string_lossy().to_lowercase();
                if left != right {
                    return None;
                }
            }
            (Some(_), None) => return None,
        }
    }
}

fn push_component(target: &mut Vec<OsString>, component: Component<'_>) -> Option<()> {
    match component {
        Component::Normal(part) => {
            target.push(part.to_os_string());
            Some(())
        }
        _ => None,
    }
}

/// Validates the destination immediately before publishing.
///
/// The destination is opened **relative to the pinned parent handle**, so the
/// file that is validated is the file the publish would replace. The read is
/// bounded by `max_file_size`; an oversized destination is a validation failure.
fn validate_destination(
    parent: &File,
    leaf: &OsStr,
    destination: &DestinationState<'_>,
    max_file_size: u64,
) -> io::Result<()> {
    match destination {
        DestinationState::Absent => {
            match open_relative(parent, leaf, FILE_READ_DATA | SYNCHRONIZE, FILE_OPEN) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Ok(_) => Err(io::Error::other(
                    "the destination exists but the operation expected it to be absent",
                )),
                Err(error) => Err(error),
            }
        }
        DestinationState::Hash(expected) => {
            let file = open_relative(parent, leaf, FILE_READ_DATA | SYNCHRONIZE, FILE_OPEN)?;
            let attributes = attributes(&file)?;
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::Error::other("the destination is a symlink"));
            }
            let bytes = read_capped(&file, max_file_size)?;
            if ContentHash::from_bytes(&bytes) != **expected {
                return Err(io::Error::other(
                    "the destination content changed before publishing",
                ));
            }
            Ok(())
        }
    }
}

/// Opens `name` relative to the pinned directory handle `parent`.
///
/// This is the primitive that makes the Windows write path handle relative:
/// `NtCreateFile` receives the parent as `RootDirectory` and a relative
/// `UNICODE_STRING` name, so the file system resolves the name against that
/// handle and never against a path. A failure means nothing was created or
/// opened; the caller decides whether to refuse.
fn open_relative(
    parent: &File,
    name: &OsStr,
    desired_access: u32,
    create_disposition: u32,
) -> io::Result<File> {
    // Two rights belong to the open itself, not to a caller:
    //
    // - `SYNCHRONIZE`, because the I/O manager rejects
    //   `FILE_SYNCHRONOUS_IO_NONALERT` without it (`STATUS_INVALID_PARAMETER`,
    //   reported as `ERROR_INVALID_PARAMETER`);
    // - `FILE_READ_ATTRIBUTES`, because every caller inspects the opened object
    //   through `GetFileInformationByHandle` (attributes, size, identity), and
    //   that call fails with `ERROR_ACCESS_DENIED` on a handle opened without it.
    //
    // Asking here keeps the two rules in one place instead of repeating them at
    // every call site, where forgetting one would break the operation.
    let desired_access = desired_access | SYNCHRONIZE | FILE_READ_ATTRIBUTES;
    let mut encoded: Vec<u16> = name.encode_wide().collect();
    if encoded.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty file name",
        ));
    }
    let byte_length = encoded
        .len()
        .checked_mul(2)
        .and_then(|length| u16::try_from(length).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "file name is too long"))?;
    let object_name = UNICODE_STRING {
        Length: byte_length,
        MaximumLength: byte_length,
        Buffer: encoded.as_mut_ptr(),
    };
    let object_attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: parent.as_raw_handle() as HANDLE,
        object_name: &object_name,
        attributes: OBJ_CASE_INSENSITIVE,
        security_descriptor: std::ptr::null(),
        security_quality_of_service: std::ptr::null(),
    };

    let mut handle: HANDLE = std::ptr::null_mut();
    let mut status_block: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            desired_access,
            &object_attributes,
            &mut status_block,
            std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            create_disposition,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    // `encoded` and `object_name` stay alive until the call returns; the borrow
    // held by `object_attributes` enforces that.
    if status < 0 {
        return Err(nt_error(status));
    }
    Ok(unsafe { File::from_raw_handle(handle) })
}

/// Creates the staged temporary file relative to the pinned parent handle.
///
/// `FILE_CREATE` makes the create exclusive, so an existing name is never
/// reused; no byte is written before this call succeeded.
///
/// The access mask asks for `GENERIC_WRITE`, not only `FILE_WRITE_DATA`:
/// `FlushFileBuffers` (which [`std::fs::File::sync_all`] calls before the
/// rename) requires the handle to hold the `GENERIC_WRITE` access right and
/// fails with `ERROR_ACCESS_DENIED` on a handle opened with `FILE_WRITE_DATA`
/// alone. `DELETE` is what the handle-relative rename needs afterwards.
fn create_temp_relative(parent: &File, name: &OsStr) -> io::Result<File> {
    open_relative(
        parent,
        name,
        GENERIC_READ | GENERIC_WRITE | DELETE,
        FILE_CREATE,
    )
}

/// Converts an `NTSTATUS` failure into the corresponding Win32 I/O error.
/// Names the failing step of an anchored delete.
///
/// The Windows error alone is ambiguous (`ERROR_ACCESS_DENIED` covers a sharing
/// conflict, a read-only file and a protected directory), so the step is carried
/// with it. The kind is preserved for the callers that classify the error.
fn delete_failed(step: &str, source: io::Error) -> RemoveError {
    RemoveError::NotRemoved(io::Error::new(source.kind(), format!("{step}: {source}")))
}

fn nt_error(status: NTSTATUS) -> io::Error {
    // `RtlNtStatusToDosError` folds `STATUS_DELETE_PENDING` into
    // `ERROR_ACCESS_DENIED`, which erases the one distinction the delete
    // re-check depends on: a name that is unlinked but still held open is a
    // completed delete, not a permission problem. The native status is mapped
    // back to its own Win32 error before any caller can see it.
    if status == STATUS_DELETE_PENDING {
        return io::Error::from_raw_os_error(ERROR_DELETE_PENDING);
    }
    let code = unsafe { RtlNtStatusToDosError(status) };
    io::Error::from_raw_os_error(i32::try_from(code).unwrap_or_default())
}

/// Reads a file through an already opened handle, bounded by `max_file_size`.
///
/// The size is taken from the handle metadata first, so an oversized file is
/// refused before any byte is read into memory. The read is limited to
/// `max_file_size + 1` bytes as well, so a file that grows during the read can
/// never be buffered without bound: it is refused by the post-read check.
fn read_capped(file: &File, max_file_size: u64) -> io::Result<Vec<u8>> {
    let size = length(file)?;
    if size > max_file_size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "file is larger than the configured limit: {size} bytes (max: {max_file_size})"
            ),
        ));
    }
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    let mut bounded = file.take(max_file_size.saturating_add(1));
    bounded.read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max_file_size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file grew past the configured limit while it was read",
        ));
    }
    Ok(bytes)
}

/// Opens a directory with backup semantics and reparse-point reporting.
fn open_directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(GENERIC_READ)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Opens a leaf for reading, reporting (not following) a reparse point.
fn open_leaf(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(GENERIC_READ)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Renames `file` to `leaf` inside the pinned `parent` directory handle.
///
/// The rename goes through `NtSetInformationFile` because the Win32 wrapper
/// rejects a non-NULL `RootDirectory` with `ERROR_INVALID_PARAMETER`; the native
/// class accepts the same structure and keeps the rename pinned to the verified
/// parent instead of resolving a path again.
fn rename_into(file: &File, parent: &File, leaf: &OsStr) -> io::Result<()> {
    let name: Vec<u16> = leaf.encode_wide().collect();
    if name.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty file name",
        ));
    }
    let name_bytes = name.len() * 2;
    let size = size_of::<FILE_RENAME_INFO>() + name_bytes;
    let size_u32 = u32::try_from(size)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "file name is too long"))?;

    // The `FileName` field is declared as a one element array at the end of
    // `FILE_RENAME_INFO`; the allocated buffer is longer so the whole name fits.
    //
    // The buffer is allocated as `u64` words so the structure starts at the
    // alignment `FILE_RENAME_INFO` requires (a `Vec<u8>` is only byte aligned),
    // and the name is copied through the byte view of that allocation instead of
    // through the one element array, so nothing is written out of bounds of a
    // typed place.
    let words = size.div_ceil(size_of::<u64>());
    let mut buffer = vec![0u64; words];
    let base = buffer.as_mut_ptr() as *mut u8;
    let info = base as *mut FILE_RENAME_INFO;
    let name_offset = core::mem::offset_of!(FILE_RENAME_INFO, FileName);
    unsafe {
        (*info).Anonymous.ReplaceIfExists = 1;
        (*info).RootDirectory = parent.as_raw_handle() as HANDLE;
        (*info).FileNameLength = u32::try_from(name_bytes)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "file name is too long"))?;
        std::ptr::copy_nonoverlapping(name.as_ptr(), base.add(name_offset) as *mut u16, name.len());
        let mut status_block: IO_STATUS_BLOCK = std::mem::zeroed();
        let status = NtSetInformationFile(
            file.as_raw_handle() as HANDLE,
            &mut status_block,
            base as *const core::ffi::c_void,
            size_u32,
            FILE_RENAME_INFORMATION,
        );
        if status < 0 {
            return Err(nt_error(status));
        }
    }
    Ok(())
}

/// Marks `file` for deletion through its handle.
fn delete_file(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let size = u32::try_from(size_of::<FILE_DISPOSITION_INFO>())
        .map_err(|_| io::Error::other("invalid disposition size"))?;
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle() as HANDLE,
            FileDispositionInfo,
            &info as *const _ as *const core::ffi::c_void,
            size,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn file_information(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle() as HANDLE, &mut info) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}

fn identity(file: &File) -> io::Result<Identity> {
    let info = file_information(file)?;
    Ok(Identity {
        volume: info.dwVolumeSerialNumber,
        index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    })
}

fn attributes(file: &File) -> io::Result<u32> {
    Ok(file_information(file)?.dwFileAttributes)
}

fn length(file: &File) -> io::Result<u64> {
    let info = file_information(file)?;
    Ok((u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    use super::*;
    use crate::anchor::AnchoredRoot;
    #[cfg(unix)]
    use crate::fs_ops::set_before_rename_hook;
    use crate::fs_ops::{set_after_rename_hook, set_root_verify_hook};

    /// Size limit used by the tests; every test file is far below it.
    const TEST_LIMIT: u64 = 10 * 1024 * 1024;

    /// `CREATE_NO_WINDOW`: keeps the `mklink` helper from flashing a console.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Creates a real directory junction with `mklink /J`.
    ///
    /// Junctions are used rather than symbolic links because creating a symlink
    /// needs developer mode or `SeCreateSymbolicLinkPrivilege`, while a junction
    /// only needs write access to the parent directory — exactly the attacker
    /// capability the anchored layer defends against.
    fn create_junction(link: &Path, target: &Path) {
        let status = Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .expect("runs cmd /C mklink /J");
        assert!(
            status.success(),
            "mklink /J {} {} failed",
            link.display(),
            target.display()
        );
    }

    /// The handle-relative primitives the anchored layer relies on work on the
    /// host filesystem, in the order a publish uses them.
    ///
    /// Regression: the Windows layer shipped without a successful round trip.
    /// Every earlier test refused the operation, so a broken publish (wrong
    /// access mask for `FlushFileBuffers`, unsupported native argument) was
    /// invisible until the desktop suite ran on a Windows host.
    #[test]
    fn the_handle_relative_primitives_publish_and_delete() {
        let temp = tempfile::tempdir().expect("temp dir");
        let dir = temp.path().join("dir");
        fs::create_dir(&dir).expect("creates the directory");
        fs::write(dir.join("app.txt"), b"content").expect("writes the destination");

        let parent = open_directory(&dir).expect("opens the directory");

        // Reading through the pinned handle observes the destination content.
        let mut reader = open_relative(&parent, OsStr::new("app.txt"), FILE_READ_DATA, FILE_OPEN)
            .expect("reads a file relative to the pinned handle");
        let mut content = Vec::new();
        reader
            .read_to_end(&mut content)
            .expect("reads the destination");
        assert_eq!(content, b"content");
        drop(reader);

        // A staged file is created, written and flushed through its handle.
        let mut staged = create_temp_relative(&parent, OsStr::new("staged.tmp"))
            .expect("creates the staged file relative to the pinned handle");
        staged
            .write_all(b"published")
            .expect("writes the staged bytes");
        staged.sync_all().expect("flushes the staged bytes");

        // The staged file is published by a rename inside the pinned directory.
        rename_into(&staged, &parent, OsStr::new("app.txt"))
            .expect("publishes the staged file through the pinned handle");
        assert_eq!(
            fs::read(dir.join("app.txt")).expect("reads the published file"),
            b"published".to_vec(),
            "the rename must publish the staged bytes"
        );
        // The renamed handle still holds the name open; a delete only unlinks it
        // once every handle is closed.
        drop(staged);
        assert!(!dir.join("staged.tmp").exists(), "the staged name is gone");

        // Deleting verifies and unlinks the same object through one handle.
        let handle = open_relative(
            &parent,
            OsStr::new("app.txt"),
            FILE_READ_DATA | DELETE,
            FILE_OPEN,
        )
        .expect("opens the file for deletion");
        delete_file(&handle).expect("marks the file for deletion");
        drop(handle);
        assert!(
            !dir.join("app.txt").exists(),
            "the name must be gone once its handle closed"
        );
    }

    /// Lists the staged temporary file names present in `directory`.
    fn temp_entries(directory: &Path) -> Vec<String> {
        match fs::read_dir(directory) {
            Ok(entries) => entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(".agentundo-tmp-"))
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// The pinned parent is renamed away and replaced by a junction after the
    /// staged bytes were written and before the pre-publish validation.
    ///
    /// Unix only: Windows refuses to rename a directory while a handle beneath
    /// it is open (`ERROR_ACCESS_DENIED`), so the precondition cannot be built
    /// there. The same protection is still covered on Windows by
    /// `a_root_replaced_by_a_junction_is_refused_before_writing` (the root name
    /// is retargeted and refused) and by every handle-relative primitive test.
    #[cfg(unix)]
    #[test]
    fn a_parent_replaced_by_a_junction_mid_operation_is_refused() {
        let temp = tempfile::tempdir().expect("temp dir");
        let project = temp.path().join("project");
        let src = project.join("src");
        let outside = temp.path().join("outside");
        let moved = outside.join("moved-src");
        let decoy = outside.join("decoy");
        fs::create_dir_all(&src).expect("creates the source directory");
        fs::create_dir_all(&decoy).expect("creates the decoy directory");
        fs::write(decoy.join("app.txt"), b"decoy content").expect("writes the decoy file");
        let anchor = AnchoredRoot::open(&project, true).expect("opens the root");

        let hook_src = src.clone();
        let hook_moved = moved.clone();
        let hook_decoy = decoy.clone();
        set_before_rename_hook(Some(Box::new(move |_staged: &Path| {
            fs::rename(&hook_src, &hook_moved).expect("moves the pinned parent out of the project");
            create_junction(&hook_src, &hook_decoy);
            true
        })));
        let result = anchor.atomic_write(
            Path::new("src/app.txt"),
            b"restored",
            None,
            DestinationState::Absent,
            None,
            TEST_LIMIT,
        );
        set_before_rename_hook(None);

        let error = result.expect_err("a retargeted parent must refuse the write");
        assert!(
            matches!(error, AtomicWriteError::NotPublished(_)),
            "the write must fail before publishing: {error}"
        );
        assert!(error.to_string().contains("symlink"), "{error}");

        // Nothing was written through the junction and the staged file was
        // removed through the pinned handle, not by the retargeted name.
        assert_eq!(
            fs::read(decoy.join("app.txt")).expect("reads the decoy file"),
            b"decoy content".to_vec()
        );
        assert!(temp_entries(&decoy).is_empty());
        assert!(temp_entries(&moved).is_empty());
        assert!(!moved.join("app.txt").exists());
    }

    /// The project root itself is renamed away and replaced by a junction in the
    /// window between the root verification and the anchored operations.
    #[test]
    fn a_root_replaced_by_a_junction_is_refused_before_writing() {
        let temp = tempfile::tempdir().expect("temp dir");
        let project = temp.path().join("project");
        let src = project.join("src");
        let outside = temp.path().join("outside");
        let moved = outside.join("moved-root");
        let decoy = outside.join("decoy-root");
        fs::create_dir_all(&src).expect("creates the source directory");
        fs::create_dir_all(&decoy).expect("creates the decoy root");
        let anchor = AnchoredRoot::open(&project, true).expect("opens the root");

        let hook_project = project.clone();
        let hook_moved = moved.clone();
        let hook_decoy = decoy.clone();
        set_root_verify_hook(Some(Box::new(move |_canonical_root: &Path| {
            fs::rename(&hook_project, &hook_moved).expect("moves the project root out");
            create_junction(&hook_project, &hook_decoy);
        })));
        let result = anchor.atomic_write(
            Path::new("src/app.txt"),
            b"restored",
            None,
            DestinationState::Absent,
            None,
            TEST_LIMIT,
        );
        set_root_verify_hook(None);

        let error = result.expect_err("a retargeted root must refuse the write");
        assert!(
            matches!(error, AtomicWriteError::NotPublished(_)),
            "the write must fail before publishing: {error}"
        );
        assert!(error.to_string().contains("now resolves to"), "{error}");

        // Neither the replacement root nor the moved root received anything.
        assert!(!decoy.join("src").exists());
        assert!(!moved.join("src/app.txt").exists());
        assert!(temp_entries(&moved.join("src")).is_empty());
        assert!(temp_entries(&decoy).is_empty());
    }

    /// The staged file is created relative to the pinned parent *handle*, so a
    /// name that was retargeted after the walk cannot redirect it.
    #[test]
    fn a_staged_file_is_created_beneath_the_pinned_parent_handle() {
        let temp = tempfile::tempdir().expect("temp dir");
        let project = temp.path().join("project");
        let src = project.join("src");
        let outside = temp.path().join("outside");
        let moved = outside.join("moved-src");
        let decoy = outside.join("decoy");
        fs::create_dir_all(&src).expect("creates the source directory");
        fs::create_dir_all(&outside).expect("creates the outside directory");
        fs::create_dir_all(&decoy).expect("creates the decoy directory");

        let root = Root::open(&project).expect("opens the root");
        let parent = root
            .walk(&[OsString::from("src")], true)
            .unwrap_or_else(|_| panic!("pins the parent directory"));

        // Retarget the parent's name after the handle was pinned. The handle
        // still names the original directory object, so the create must land
        // there and never in the junction target.
        //
        // Windows refuses to rename a directory while a handle beneath it is
        // open, so the retarget either succeeds (Unix, and the junction must be
        // ignored) or is refused by the operating system (Windows, and the name
        // still points at the pinned directory). A stale handle would land in
        // neither case in the decoy.
        let landed = match fs::rename(&src, &moved) {
            Ok(()) => {
                create_junction(&src, &decoy);
                moved.clone()
            }
            Err(error) => {
                assert_eq!(
                    error.kind(),
                    io::ErrorKind::PermissionDenied,
                    "an unexpected reason kept the pinned parent in place: {error}"
                );
                src.clone()
            }
        };

        let staged = create_temp_relative(&parent, OsStr::new("staged.tmp"))
            .expect("creates the staged file relative to the pinned handle");
        drop(staged);

        assert!(landed.join("staged.tmp").exists());
        assert!(!decoy.join("staged.tmp").exists());

        // `FILE_CREATE` is exclusive: an existing staged name is never reused.
        let error = create_temp_relative(&parent, OsStr::new("staged.tmp"))
            .expect_err("the staged name must never be reused");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    /// A successful atomic write publishes the new content over an existing
    /// file through the handle-relative rename.
    ///
    /// Windows had no successful-write coverage before this test: every case
    /// either refused the operation or only created a staged temporary file, so
    /// the publish path (`NtCreateFile` create plus
    /// `SetFileInformationByHandle(FileRenameInfo)`) was never exercised.
    #[test]
    fn a_successful_overwrite_publishes_the_new_content() {
        let temp = tempfile::tempdir().expect("temp dir");
        let project = temp.path().join("project");
        let src = project.join("src");
        fs::create_dir_all(&src).expect("creates the source directory");
        let path = src.join("app.txt");
        fs::write(&path, b"before").expect("writes the original content");

        let anchor = AnchoredRoot::open(&project, true).expect("opens the root");
        let destination = ContentHash::from_bytes(b"before");
        let staged = ContentHash::from_bytes(b"after");
        anchor
            .atomic_write(
                Path::new("src/app.txt"),
                b"after",
                Some(&staged),
                DestinationState::Hash(&destination),
                None,
                TEST_LIMIT,
            )
            .expect("publishes the new content");

        assert_eq!(fs::read(&path).expect("reads"), b"after".to_vec());
        assert!(
            temp_entries(&src).is_empty(),
            "a published write must not leave a temporary file behind"
        );
    }

    /// A successful atomic write creates a file that did not exist.
    #[test]
    fn a_successful_create_publishes_a_new_file() {
        let temp = tempfile::tempdir().expect("temp dir");
        let project = temp.path().join("project");
        let src = project.join("src");
        fs::create_dir_all(&src).expect("creates the source directory");

        let anchor = AnchoredRoot::open(&project, true).expect("opens the root");
        let staged = ContentHash::from_bytes(b"created");
        anchor
            .atomic_write(
                Path::new("src/new.txt"),
                b"created",
                Some(&staged),
                DestinationState::Absent,
                None,
                TEST_LIMIT,
            )
            .expect("publishes the new file");

        assert_eq!(
            fs::read(src.join("new.txt")).expect("reads"),
            b"created".to_vec()
        );
        assert!(temp_entries(&src).is_empty());
    }

    /// A destination swapped immediately after the publish is reported as a
    /// *published* failure instead of a success.
    ///
    /// The rewritten name is not the staged file any more, so the caller must
    /// journal the change and roll the batch back; reporting success would hide
    /// that the new content is gone.
    #[test]
    fn a_destination_swapped_after_the_publish_is_not_stable() {
        let temp = tempfile::tempdir().expect("temp dir");
        let project = temp.path().join("project");
        let src = project.join("src");
        fs::create_dir_all(&src).expect("creates the source directory");
        let path = src.join("app.txt");
        fs::write(&path, b"before").expect("writes the original content");
        let moved = temp.path().join("published-away");

        let hook_path = path.clone();
        let hook_target = moved.clone();
        set_after_rename_hook(Some(Box::new(move |_published: &Path| {
            fs::rename(&hook_path, &hook_target).expect("moves the published file away");
            fs::write(&hook_path, b"replaced").expect("writes a replacement file");
        })));
        let anchor = AnchoredRoot::open(&project, true).expect("opens the root");
        let destination = ContentHash::from_bytes(b"before");
        let staged = ContentHash::from_bytes(b"after");
        let error = anchor
            .atomic_write(
                Path::new("src/app.txt"),
                b"after",
                Some(&staged),
                DestinationState::Hash(&destination),
                None,
                TEST_LIMIT,
            )
            .expect_err("a swapped destination is not a successful publish");
        set_after_rename_hook(None);

        assert!(error.is_published(), "the rename already happened: {error}");
        assert!(
            error.to_string().contains("not the published file"),
            "{error}"
        );
        assert_eq!(
            fs::read(&moved).expect("reads the moved file"),
            b"after".to_vec(),
            "the write did publish its bytes before the swap"
        );
        assert_eq!(fs::read(&path).expect("reads"), b"replaced".to_vec());
        assert!(temp_entries(&src).is_empty());
    }

    /// Creates `project/src/app.txt` with `bytes` and opens the anchored root.
    fn delete_fixture(temp: &Path, bytes: &[u8]) -> (AnchoredRoot, PathBuf) {
        let project = temp.join("project");
        let src = project.join("src");
        fs::create_dir_all(&src).expect("creates the source directory");
        let path = src.join("app.txt");
        fs::write(&path, bytes).expect("writes the file to delete");
        (
            AnchoredRoot::open(&project, true).expect("opens the root"),
            path,
        )
    }

    /// A verified delete of an ordinary file reports **success**.
    ///
    /// Regression: the existence re-check used to run while the
    /// disposition-setting handle was still open, so the fresh open failed with
    /// `STATUS_DELETE_PENDING`, the `Ok`/`NotFound` success arm was unreachable
    /// and *every* successful delete was reported as `RemovedButUnverified`.
    #[test]
    fn removing_a_verified_file_reports_success() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (anchor, path) = delete_fixture(temp.path(), b"created by the agent");

        let expected = ContentHash::from_bytes(b"created by the agent");
        anchor
            .remove(Path::new("src/app.txt"), &expected, TEST_LIMIT)
            .expect("a verified delete must report success");
        assert!(!path.exists(), "the name must be gone after the delete");
    }

    /// A file that another handle keeps open *without* sharing delete access
    /// blocks the delete: the anchored open with `DELETE` access fails, nothing
    /// is removed and the outcome is an error, never a success.
    #[test]
    fn removing_a_file_with_an_unshared_open_handle_is_reported_as_an_error() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (anchor, path) = delete_fixture(temp.path(), b"created by the agent");
        let blocker = OpenOptions::new()
            .access_mode(GENERIC_READ)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&path)
            .expect("opens the blocking handle");

        let expected = ContentHash::from_bytes(b"created by the agent");
        let error = anchor
            .remove(Path::new("src/app.txt"), &expected, TEST_LIMIT)
            .expect_err("a blocked delete must never report success");
        // The delete never took effect: the file still holds its content, so
        // the engine must not record it for the batch rollback.
        assert!(
            matches!(error, RemoveError::NotRemoved(_)),
            "a blocked delete is NotRemoved: {error}"
        );
        assert_eq!(
            fs::read(&path).expect("reads the blocked file"),
            b"created by the agent".to_vec()
        );

        // Once the blocker is gone the delete succeeds, which proves the
        // failure above came from the sharing handle and not from the fixture.
        drop(blocker);
        anchor
            .remove(Path::new("src/app.txt"), &expected, TEST_LIMIT)
            .expect("the delete succeeds after the blocker closed");
        assert!(!path.exists());
    }

    /// A file that another handle keeps open *with* delete sharing is deleted
    /// successfully: the disposition takes effect immediately, the name stays
    /// delete-pending until that handle closes, and the re-check must classify
    /// `STATUS_DELETE_PENDING` as removed instead of reporting a failure.
    #[test]
    fn removing_a_file_kept_open_with_delete_sharing_reports_removed() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (anchor, path) = delete_fixture(temp.path(), b"created by the agent");
        let blocker = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(&path)
            .expect("opens the sharing handle");

        let expected = ContentHash::from_bytes(b"created by the agent");
        anchor
            .remove(Path::new("src/app.txt"), &expected, TEST_LIMIT)
            .expect("a delete-pending name is a completed delete");

        // The delete is in effect: the file can no longer be opened, and the
        // name disappears as soon as the last handle closes.
        assert!(
            fs::read(&path).is_err(),
            "a delete-pending file must not be readable"
        );
        drop(blocker);
        assert!(
            !path.exists(),
            "the name must be unlinked on the last close"
        );
    }

    /// A read-only file cannot be dispositioned: the delete fails after the
    /// content was verified, so it is reported as `NotRemoved` and the file is
    /// left exactly as it was.
    #[test]
    fn removing_a_read_only_file_is_reported_as_not_removed() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (anchor, path) = delete_fixture(temp.path(), b"created by the agent");
        let mut permissions = fs::metadata(&path).expect("reads metadata").permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).expect("marks the file read-only");

        let expected = ContentHash::from_bytes(b"created by the agent");
        let error = anchor
            .remove(Path::new("src/app.txt"), &expected, TEST_LIMIT)
            .expect_err("a read-only file must not be deleted");
        assert!(
            matches!(error, RemoveError::NotRemoved(_)),
            "a refused disposition is NotRemoved: {error}"
        );
        assert_eq!(
            fs::read(&path).expect("reads the read-only file"),
            b"created by the agent".to_vec()
        );

        // The fixture is restorable, so a later successful delete proves the
        // failure came from the read-only attribute. The lint below warns about
        // POSIX world-writable semantics; this test only clears
        // `FILE_ATTRIBUTE_READONLY` on Windows.
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let mut permissions = fs::metadata(&path).expect("reads metadata").permissions();
            permissions.set_readonly(false);
            fs::set_permissions(&path, permissions).expect("clears the read-only bit");
        }
        anchor
            .remove(Path::new("src/app.txt"), &expected, TEST_LIMIT)
            .expect("the delete succeeds once the attribute is cleared");
    }

    /// The compare-and-swap check runs before the disposition: content that no
    /// longer matches the verified hash is refused without deleting anything.
    #[test]
    fn removing_a_file_whose_content_changed_is_refused_without_deleting() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (anchor, path) = delete_fixture(temp.path(), b"changed by someone else");

        let expected = ContentHash::from_bytes(b"the content the caller verified");
        let error = anchor
            .remove(Path::new("src/app.txt"), &expected, TEST_LIMIT)
            .expect_err("a content mismatch must refuse the delete");
        assert!(
            matches!(error, RemoveError::NotRemoved(_)),
            "a compare-and-swap mismatch is NotRemoved: {error}"
        );
        assert_eq!(
            fs::read(&path).expect("reads the file"),
            b"changed by someone else".to_vec()
        );
    }
}
