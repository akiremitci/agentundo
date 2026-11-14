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
//! - publishing uses `SetFileInformationByHandle(FileRenameInfo)` with the
//!   pinned parent handle as `RootDirectory`, so the rename is relative to the
//!   validated directory handle and not to the path;
//! - deleting uses `SetFileInformationByHandle(FileDispositionInfo)` on a handle
//!   that was verified to be the destination, never a name based delete;
//! - durability uses `FlushFileBuffers` on the staged handle. Windows cannot
//!   fsync a directory, so there is deliberately no directory fsync here (the
//!   same behaviour the module had before).
//!
//! ## Residual window
//!
//! Windows exposes no `openat` equivalent in `windows-sys` 0.59 (a relative open
//! would require `NtCreateFile` with `RootDirectory`, which the crate does not
//! provide), so a directory handle is obtained by opening its full path. The
//! guarantees therefore rest on the identity checks rather than on the open
//! itself: the parent is re-walked and its volume serial + file index are
//! compared with the pinned handle immediately before publishing, and the
//! publish itself is handle relative. That closes the case where the path is
//! retargeted *after* the walk; a window remains in which the walk itself pins a
//! directory the path no longer names, which is bounded by the same single
//! syscall shape as on Unix but is not removable without a relative-open
//! primitive.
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

#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};

use agentundo_core::ContentHash;
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{
    FileDispositionInfo, FileRenameInfo, GetFileInformationByHandle, SetFileInformationByHandle,
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

use super::{DestinationState, RemoveError};
use crate::fs_ops::{self, AtomicWriteError, CurrentContent, InspectError};

/// Upper bound for consecutive opt-out reparse-point resolutions in one walk.
const MAX_SYMLINK_RESOLUTIONS: usize = 8;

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

/// The canonical project root, held open as a directory handle.
pub(crate) struct Root {
    canonical: PathBuf,
    dir: File,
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
        Ok(Self { canonical, dir })
    }

    pub(crate) fn canonical_root(&self) -> &Path {
        &self.canonical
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
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|source| InspectError::io("cannot read file", relative, &source))?;
        let hash = ContentHash::from_bytes(&bytes);
        Ok(CurrentContent::Present {
            bytes,
            hash,
            mode: None,
        })
    }

    pub(crate) fn atomic_write(
        &self,
        relative: &Path,
        bytes: &[u8],
        staged_expected: Option<&ContentHash>,
        destination: DestinationState<'_>,
        final_mode: Option<u32>,
        detect_symlink_ancestors: bool,
    ) -> Result<(), AtomicWriteError> {
        let (ancestors, leaf) =
            split_relative(relative).map_err(|e| AtomicWriteError::NotPublished(e.into_io()))?;
        let parent = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| AtomicWriteError::NotPublished(e.into_io()))?;
        let parent_identity = identity(&parent).map_err(AtomicWriteError::NotPublished)?;

        let temp_name = OsString::from(fs_ops::next_temp_name());
        let temp_path = self
            .full(&ancestors, OsStr::new(&temp_name))
            .into_os_string();
        let temp_path = PathBuf::from(temp_path);
        let file = open_temp(&temp_path).map_err(AtomicWriteError::NotPublished)?;
        // The guard borrows the handle so the temporary file is always cleaned
        // up through that handle, never by name. `File` implements `Write`,
        // `Read` and `Seek` for `&File`, which keeps the borrow shared.
        let mut guard = TempGuard {
            file: &file,
            persisted: false,
        };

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

        #[cfg(test)]
        if !fs_ops::before_rename_hook(&temp_path) {
            return Err(AtomicWriteError::NotPublished(io::Error::other(
                "the rename was aborted by the test hook",
            )));
        }

        // Pre-publish validation: the pinned parent must still be reachable
        // through the project path and the destination must still hold the
        // compare-and-swap content.
        let fresh = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| AtomicWriteError::NotPublished(e.into_io()))?;
        if identity(&fresh).map_err(AtomicWriteError::NotPublished)? != parent_identity {
            return Err(AtomicWriteError::NotPublished(io::Error::other(format!(
                "the parent directory of {} changed before publishing",
                relative.display()
            ))));
        }
        validate_destination(&self.full(&ancestors, &leaf), &destination)
            .map_err(AtomicWriteError::NotPublished)?;

        let staged_identity = identity(&file).map_err(AtomicWriteError::NotPublished)?;
        rename_into(&file, &parent, &leaf).map_err(AtomicWriteError::NotPublished)?;
        guard.persist();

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
    ) -> Result<(), RemoveError> {
        let (ancestors, leaf) =
            split_relative(relative).map_err(|e| RemoveError::NotRemoved(e.into_io()))?;
        let parent = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| RemoveError::NotRemoved(e.into_io()))?;
        let parent_identity = identity(&parent).map_err(RemoveError::NotRemoved)?;

        let fresh = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| RemoveError::NotRemoved(e.into_io()))?;
        if identity(&fresh).map_err(RemoveError::NotRemoved)? != parent_identity {
            return Err(RemoveError::NotRemoved(io::Error::other(format!(
                "the parent directory of {} changed before deleting",
                relative.display()
            ))));
        }

        let full = self.full(&ancestors, &leaf);
        let reader = open_leaf(&full).map_err(RemoveError::NotRemoved)?;
        let attributes = attributes(&reader).map_err(RemoveError::NotRemoved)?;
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(RemoveError::NotRemoved(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("symlink detected at {}", relative.display()),
            )));
        }
        let mut reader = reader;
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .map_err(RemoveError::NotRemoved)?;
        if ContentHash::from_bytes(&bytes) != *expected {
            return Err(RemoveError::NotRemoved(io::Error::other(format!(
                "the content of {} changed before deleting",
                relative.display()
            ))));
        }

        // The delete handle is verified to be the same file the content check
        // read, so a swapped name can never delete something else.
        let reader_identity = identity(&reader).map_err(RemoveError::NotRemoved)?;
        let deleter = open_for_delete(&full).map_err(RemoveError::NotRemoved)?;
        if identity(&deleter).map_err(RemoveError::NotRemoved)? != reader_identity {
            return Err(RemoveError::NotRemoved(io::Error::other(format!(
                "the destination {} changed before deleting",
                relative.display()
            ))));
        }
        delete_file(&deleter).map_err(RemoveError::NotRemoved)?;

        match open_leaf(&full) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Ok(_) => Err(RemoveError::RemovedButUnverified(io::Error::other(
                format!("{} still exists after the delete", relative.display()),
            ))),
            Err(error) => Err(RemoveError::RemovedButUnverified(error)),
        }
    }

    pub(crate) fn content_hash(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
    ) -> io::Result<Option<ContentHash>> {
        match self.read_leaf(relative, detect_symlink_ancestors)? {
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
        match self.read_leaf(relative, detect_symlink_ancestors)? {
            Some(_) => Ok(None),
            None => Ok(None),
        }
    }

    /// Reads a leaf's bytes, or `None` when it (or an ancestor) is absent.
    fn read_leaf(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        let (ancestors, leaf) = split_relative(relative).map_err(WalkError::into_io)?;
        match self.walk(&ancestors, detect_symlink_ancestors) {
            Ok(_) => {}
            Err(WalkError::NotFound) => return Ok(None),
            Err(error) => return Err(error.into_io()),
        }
        match open_leaf(&self.full(&ancestors, &leaf)) {
            Ok(mut file) => {
                let attributes = attributes(&file)?;
                if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("symlink detected at {}", relative.display()),
                    ));
                }
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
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
fn validate_destination(path: &Path, destination: &DestinationState<'_>) -> io::Result<()> {
    match destination {
        #[cfg(test)]
        DestinationState::Unchecked => Ok(()),
        DestinationState::Absent => match open_leaf(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Ok(_) => Err(io::Error::other(
                "the destination exists but the operation expected it to be absent",
            )),
            Err(error) => Err(error),
        },
        DestinationState::Hash(expected) => {
            let mut file = open_leaf(path)?;
            let attributes = attributes(&file)?;
            if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::Error::other("the destination is a symlink"));
            }
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            if ContentHash::from_bytes(&bytes) != **expected {
                return Err(io::Error::other(
                    "the destination content changed before publishing",
                ));
            }
            Ok(())
        }
    }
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

/// Creates the staged file exclusively with read/write/delete access.
fn open_temp(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Opens a destination with delete access so its disposition can be set.
fn open_for_delete(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(DELETE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Renames `file` to `leaf` inside the pinned `parent` directory handle.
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
    let mut buffer = vec![0u8; size];
    let info = buffer.as_mut_ptr() as *mut FILE_RENAME_INFO;
    unsafe {
        (*info).Anonymous.ReplaceIfExists = 1;
        (*info).RootDirectory = parent.as_raw_handle() as HANDLE;
        (*info).FileNameLength = u32::try_from(name_bytes)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "file name is too long"))?;
        std::ptr::copy_nonoverlapping(name.as_ptr(), (*info).FileName.as_mut_ptr(), name.len());
        let ok = SetFileInformationByHandle(
            file.as_raw_handle() as HANDLE,
            FileRenameInfo,
            buffer.as_ptr() as *const core::ffi::c_void,
            size_u32,
        );
        if ok == 0 {
            return Err(io::Error::last_os_error());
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
