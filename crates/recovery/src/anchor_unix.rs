// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: anchor_unix.rs
// Author: Ahmet Kiremitci
// Description: POSIX *at implementation of the anchored filesystem layer

//! Unix implementation of the anchored filesystem layer.
//!
//! Every operation is derived from a directory descriptor opened once for the
//! canonical project root. Ancestor components are walked with
//! `openat(..., O_NOFOLLOW)`, leaves are opened with `openat(..., O_NOFOLLOW)`,
//! writes are created and published relative to the pinned parent descriptor
//! (`openat`/`renameat`), deletes use `unlinkat`, statistics use
//! `fstat`/`fstatat(AT_SYMLINK_NOFOLLOW)`, the final mode is applied with
//! `fchmod` on the held descriptor and directory durability uses `fsync` on the
//! descriptor we already hold.
//!
//! The module is the only place in the crate that needs `unsafe`: the `libc`
//! calls are thin wrappers around descriptor-returning syscalls and every
//! descriptor is immediately owned by `std::os::fd::OwnedFd`, so ownership and
//! closing stay with the standard library.
//!
//! The root identity check performed before a mutating operation is the one
//! read-only, path based lookup of the layer: the canonical root path is
//! resolved and re-opened only to prove it still names the pinned descriptor.
//! The path is never used to perform the operation itself.

#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::ffi::{CString, OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use agentundo_core::ContentHash;

use super::{DestinationState, RemoveError};
use crate::fs_ops::{self, AtomicWriteError, CurrentContent, InspectError};

/// Upper bound for consecutive opt-out symlink resolutions in one walk.
///
/// A resolved walk contains no symlinks, so more than a couple of rounds means
/// the tree is being raced; refusing is the safe answer.
const MAX_SYMLINK_RESOLUTIONS: usize = 8;

/// Flags for an ancestor directory open: never follow a final symlink.
const DIRECTORY_FLAGS: libc::c_int = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW;
/// Flags for a leaf open: never follow a symlink and never block on a FIFO.
const FILE_FLAGS: libc::c_int =
    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
/// Flags for the staged temporary file: private, exclusive, readable back.
const TEMP_FLAGS: libc::c_int = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW;

/// Device/inode pair identifying one directory or file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    device: u64,
    inode: u64,
}

/// Reason why the anchored walk could not reach a component.
enum WalkError {
    /// A component (or the leaf) does not exist.
    NotFound,
    /// A symlink was found where a real directory or file is required.
    Symlink(PathBuf),
    /// A component exists but is not a directory.
    NotDirectory(PathBuf),
    /// The path is not a regular file usable by recovery.
    NotFile(PathBuf),
    /// An opt-out resolution left the canonical project root.
    OutsideRoot(PathBuf),
    /// The kernel reported an I/O error.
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

/// The canonical project root, held open as a directory descriptor.
pub(crate) struct Root {
    canonical: PathBuf,
    dir: OwnedFd,
    /// Identity of the root descriptor, recorded when it was opened.
    identity: Identity,
}

impl Root {
    pub(crate) fn open(project_root: &Path) -> Result<Self, InspectError> {
        let canonical = fs_ops::canonical_project_root(project_root)?;
        let name = CString::new(canonical.as_os_str().as_bytes()).map_err(|_| {
            InspectError::new(format!(
                "project root contains a NUL byte: {}",
                canonical.display()
            ))
        })?;
        let fd = unsafe { libc::open(name.as_ptr(), DIRECTORY_FLAGS | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(InspectError::io(
                "cannot open project root",
                &canonical,
                &io::Error::last_os_error(),
            ));
        }
        let dir = unsafe { OwnedFd::from_raw_fd(fd) };
        let identity = fstat(dir.as_fd())
            .map(|stat| identity(&stat))
            .map_err(|source| {
                InspectError::io("cannot inspect project root", &canonical, &source)
            })?;
        Ok(Self {
            canonical,
            dir,
            identity,
        })
    }

    pub(crate) fn canonical_root(&self) -> &Path {
        &self.canonical
    }

    /// Re-verifies that the canonical root path still names the pinned root.
    ///
    /// This is a read-only path resolution: the path must canonicalize to the
    /// same string and the directory it names must have the same `(st_dev,
    /// st_ino)` as the descriptor opened at `Root::open`. A root that was renamed
    /// and replaced (or is now a symlink) is refused. The operation itself never
    /// uses the resolved path.
    pub(crate) fn verify_root(&self) -> io::Result<()> {
        let resolved = std::fs::canonicalize(&self.canonical)?;
        if resolved != self.canonical {
            return Err(io::Error::other(format!(
                "the project root path now resolves to {} instead of {}",
                resolved.display(),
                self.canonical.display()
            )));
        }
        let name = CString::new(self.canonical.as_os_str().as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "project root contains a NUL byte",
            )
        })?;
        let fd = unsafe { libc::open(name.as_ptr(), DIRECTORY_FLAGS | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let fresh = unsafe { OwnedFd::from_raw_fd(fd) };
        let identity = fstat(fresh.as_fd()).map(|stat| identity(&stat))?;
        if identity != self.identity {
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
        let dir = match self.walk(&ancestors, detect_symlink_ancestors) {
            Ok(dir) => dir,
            Err(WalkError::NotFound) => return Ok(CurrentContent::Absent),
            Err(error) => return Err(error.inspect_error(relative)),
        };
        let fd = match open_leaf(dir.as_fd(), &leaf) {
            Ok(fd) => fd,
            Err(error) if is_missing(&error) => return Ok(CurrentContent::Absent),
            Err(error) if is_symlink_open_error(&error) || is_symlink_entry(dir.as_fd(), &leaf) => {
                return Err(InspectError::symlink(relative));
            }
            Err(error) => return Err(InspectError::io("cannot open file", relative, &error)),
        };
        let stat = fstat(fd.as_fd())
            .map_err(|source| InspectError::io("cannot inspect file", relative, &source))?;
        if !is_regular_mode(stat_mode(&stat)) {
            return Err(InspectError::not_a_file(relative));
        }
        let size = stat_size(&stat);
        if size > max_file_size {
            return Err(InspectError::too_large(size, max_file_size));
        }
        let mut file = File::from(fd);
        // The metadata size only reserves the buffer; the read itself is
        // bounded, so a file that grows while it is read is refused instead of
        // being buffered without limit. Reaching the limit plus one byte means
        // the file outgrew `max_file_size` during the read, which is the same
        // refusal as an oversized file (never a silent truncation).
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
        let mode = Some(stat_mode(&stat) & 0o7777);
        Ok(CurrentContent::Present { bytes, hash, mode })
    }

    // Every argument is part of the already validated specification of one
    // atomic write, and all three platform implementations must keep the same
    // signature so the anchored layer cannot diverge per target.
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
        let parent_identity = fstat(parent.as_fd())
            .map(|stat| identity(&stat))
            .map_err(AtomicWriteError::NotPublished)?;

        let temp_name = OsString::from(fs_ops::next_temp_name());
        let temp_fd = open_at(
            parent.as_fd(),
            &temp_name,
            TEMP_FLAGS | libc::O_CLOEXEC,
            0o600,
        )
        .map_err(AtomicWriteError::NotPublished)?;
        let mut guard = TempGuard {
            parent: parent.as_fd(),
            name: &temp_name,
            persisted: false,
        };
        let mut file = File::from(temp_fd);

        file.write_all(bytes)
            .map_err(AtomicWriteError::NotPublished)?;
        file.flush().map_err(AtomicWriteError::NotPublished)?;
        file.sync_all().map_err(AtomicWriteError::NotPublished)?;

        // Read-back verification through the staged descriptor itself: the
        // temporary file never has to be re-resolved by name, which is exactly
        // the race this layer exists to remove.
        file.seek(SeekFrom::Start(0))
            .map_err(AtomicWriteError::NotPublished)?;
        let mut staged = Vec::new();
        file.read_to_end(&mut staged)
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

        // Test-only observation point: it runs immediately before the
        // pre-publish validation, so a test can move the parent directory or
        // swap the destination and prove the operation refuses to write.
        #[cfg(test)]
        if !fs_ops::before_rename_hook(&display_path(&self.canonical, &ancestors, &temp_name)) {
            return Err(AtomicWriteError::NotPublished(io::Error::other(
                "the rename was aborted by the test hook",
            )));
        }

        // Pre-publish validation: the pinned parent must still be the directory
        // the project path names, and the destination must still hold the
        // compare-and-swap content. Both are checked before the rename, so a
        // failure leaves the destination untouched.
        let fresh = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| AtomicWriteError::NotPublished(e.into_io()))?;
        let fresh_identity = fstat(fresh.as_fd())
            .map(|stat| identity(&stat))
            .map_err(AtomicWriteError::NotPublished)?;
        if fresh_identity != parent_identity {
            return Err(AtomicWriteError::NotPublished(io::Error::other(format!(
                "the parent directory of {} changed before publishing",
                relative.display()
            ))));
        }
        validate_destination(fresh.as_fd(), &leaf, &destination, max_file_size)
            .map_err(AtomicWriteError::NotPublished)?;

        let staged_identity = fstat(file.as_fd())
            .map(|stat| identity(&stat))
            .map_err(AtomicWriteError::NotPublished)?;
        rename_at(parent.as_fd(), &temp_name, parent.as_fd(), &leaf)
            .map_err(AtomicWriteError::NotPublished)?;
        // The rename has happened: the guard must never remove the destination.
        guard.persist();

        // Test-only observation point: it runs after the rename and before the
        // post-publish check, so a test can replace the published destination and
        // prove the write reports `NotStable` (a published failure).
        #[cfg(test)]
        fs_ops::after_rename_hook(&display_path(&self.canonical, &ancestors, &leaf));

        // Post-publish validation: the destination must be the inode this write
        // renamed into place, still reachable through the anchored walk.
        self.verify_published(
            &ancestors,
            &leaf,
            parent_identity,
            staged_identity,
            detect_symlink_ancestors,
        )
        .map_err(AtomicWriteError::NotStable)?;

        if let Some(mode) = final_mode {
            fchmod(file.as_fd(), mode & 0o777).map_err(AtomicWriteError::ModeNotApplied)?;
            // The handle was opened before the chmod and still refers to the
            // same inode, so the new bits can be flushed without reopening a
            // file that may no longer grant any access.
            file.sync_all().map_err(AtomicWriteError::NotDurable)?;
        }

        fsync_directory(parent.as_fd());
        Ok(())
    }

    pub(crate) fn remove(
        &self,
        relative: &Path,
        expected: &ContentHash,
        detect_symlink_ancestors: bool,
        max_file_size: u64,
    ) -> Result<(), RemoveError> {
        let (ancestors, leaf) =
            split_relative(relative).map_err(|e| RemoveError::NotRemoved(e.into_io()))?;
        let parent = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| RemoveError::NotRemoved(e.into_io()))?;
        let parent_identity = fstat(parent.as_fd())
            .map(|stat| identity(&stat))
            .map_err(RemoveError::NotRemoved)?;

        // The same identity and content validation as a write: the file must
        // still be the one the caller inspected before it is unlinked.
        let fresh = self
            .walk(&ancestors, detect_symlink_ancestors)
            .map_err(|e| RemoveError::NotRemoved(e.into_io()))?;
        let fresh_identity = fstat(fresh.as_fd())
            .map(|stat| identity(&stat))
            .map_err(RemoveError::NotRemoved)?;
        if fresh_identity != parent_identity {
            return Err(RemoveError::NotRemoved(io::Error::other(format!(
                "the parent directory of {} changed before deleting",
                relative.display()
            ))));
        }
        let bytes =
            read_leaf(fresh.as_fd(), &leaf, max_file_size).map_err(RemoveError::NotRemoved)?;
        if ContentHash::from_bytes(&bytes) != *expected {
            return Err(RemoveError::NotRemoved(io::Error::other(format!(
                "the content of {} changed before deleting",
                relative.display()
            ))));
        }

        unlink_at(parent.as_fd(), &leaf).map_err(RemoveError::NotRemoved)?;

        match fstatat(fresh.as_fd(), &leaf) {
            Err(error) if is_missing(&error) => {}
            Ok(_) => {
                return Err(RemoveError::RemovedButUnverified(io::Error::other(
                    format!("{} still exists after the delete", relative.display()),
                )))
            }
            Err(error) => return Err(RemoveError::RemovedButUnverified(error)),
        }
        fsync_directory(parent.as_fd());
        Ok(())
    }

    pub(crate) fn content_hash(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
        max_file_size: u64,
    ) -> io::Result<Option<ContentHash>> {
        let (ancestors, leaf) = split_relative(relative).map_err(WalkError::into_io)?;
        let dir = match self.walk(&ancestors, detect_symlink_ancestors) {
            Ok(dir) => dir,
            Err(WalkError::NotFound) => return Ok(None),
            Err(error) => return Err(error.into_io()),
        };
        match read_leaf(dir.as_fd(), &leaf, max_file_size) {
            Ok(bytes) => Ok(Some(ContentHash::from_bytes(&bytes))),
            Err(error) if is_missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn entry_exists(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
    ) -> io::Result<bool> {
        let (ancestors, leaf) = split_relative(relative).map_err(WalkError::into_io)?;
        let dir = match self.walk(&ancestors, detect_symlink_ancestors) {
            Ok(dir) => dir,
            Err(WalkError::NotFound) => return Ok(false),
            Err(error) => return Err(error.into_io()),
        };
        match fstatat(dir.as_fd(), &leaf) {
            Ok(_) => Ok(true),
            Err(error) if is_missing(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn mode_of(
        &self,
        relative: &Path,
        detect_symlink_ancestors: bool,
    ) -> io::Result<Option<u32>> {
        let (ancestors, leaf) = split_relative(relative).map_err(WalkError::into_io)?;
        let dir = match self.walk(&ancestors, detect_symlink_ancestors) {
            Ok(dir) => dir,
            Err(WalkError::NotFound) => return Ok(None),
            Err(error) => return Err(error.into_io()),
        };
        match fstatat(dir.as_fd(), &leaf) {
            Ok(stat) => {
                if !is_regular_mode(stat_mode(&stat)) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("path is not a regular file: {}", relative.display()),
                    ));
                }
                Ok(Some(stat_mode(&stat) & 0o7777))
            }
            Err(error) if is_missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Walks `ancestors` from the root descriptor, rejecting symlinks.
    ///
    /// With `detect_symlink_ancestors` the first symlinked component is an
    /// error. Without it, the component is resolved read-only, must stay inside
    /// the canonical root, and the walk restarts from the root descriptor over
    /// the resolved components (still `O_NOFOLLOW`). Every read, write and
    /// delete therefore stays relative to the root handle in both modes.
    fn walk(
        &self,
        ancestors: &[OsString],
        detect_symlink_ancestors: bool,
    ) -> Result<OwnedFd, WalkError> {
        let mut queue: VecDeque<OsString> = ancestors.iter().cloned().collect();
        let mut walked: Vec<OsString> = Vec::new();
        let mut dir = dup(self.dir.as_fd()).map_err(|e| WalkError::Io(e, PathBuf::new()))?;
        let mut resolutions = 0;

        while let Some(name) = queue.pop_front() {
            match open_at(dir.as_fd(), &name, DIRECTORY_FLAGS | libc::O_CLOEXEC, 0) {
                Ok(next) => {
                    dir = next;
                    walked.push(name);
                }
                Err(source) => {
                    let component_path = joined(&walked, &name);
                    let symlink =
                        is_symlink_open_error(&source) || is_symlink_entry(dir.as_fd(), &name);
                    if symlink {
                        if detect_symlink_ancestors {
                            return Err(WalkError::Symlink(component_path));
                        }
                        resolutions += 1;
                        if resolutions > MAX_SYMLINK_RESOLUTIONS {
                            return Err(WalkError::Symlink(component_path));
                        }
                        let resolved = self.resolve_inside(&walked, &name)?;
                        queue = resolved.into_iter().chain(queue).collect();
                        walked.clear();
                        dir =
                            dup(self.dir.as_fd()).map_err(|e| WalkError::Io(e, PathBuf::new()))?;
                        continue;
                    }
                    if is_missing(&source) {
                        return Err(WalkError::NotFound);
                    }
                    if source.raw_os_error() == Some(libc::ENOTDIR) {
                        return Err(WalkError::NotDirectory(component_path));
                    }
                    return Err(WalkError::Io(source, component_path));
                }
            }
        }

        Ok(dir)
    }

    /// Resolves an opt-out symlinked component read-only and inside the root.
    fn resolve_inside(
        &self,
        walked: &[OsString],
        name: &OsStr,
    ) -> Result<Vec<OsString>, WalkError> {
        let mut candidate = self.canonical.clone();
        for part in walked {
            candidate.push(part);
        }
        candidate.push(name);
        let resolved = std::fs::canonicalize(&candidate)
            .map_err(|source| WalkError::Io(source, candidate.clone()))?;
        let rest = resolved
            .strip_prefix(&self.canonical)
            .map_err(|_| WalkError::OutsideRoot(candidate.clone()))?;
        let rebuilt: Vec<OsString> = rest
            .components()
            .filter_map(|component| match component {
                Component::Normal(part) => Some(part.to_os_string()),
                _ => None,
            })
            .collect();
        if rebuilt.is_empty() {
            // A symlink that resolves to the project root itself would make the
            // remaining path relative to a directory that is not a file.
            return Err(WalkError::OutsideRoot(candidate));
        }
        Ok(rebuilt)
    }

    fn verify_published(
        &self,
        ancestors: &[OsString],
        leaf: &OsStr,
        parent_identity: Identity,
        staged_identity: Identity,
        detect_symlink_ancestors: bool,
    ) -> io::Result<()> {
        let fresh = self
            .walk(ancestors, detect_symlink_ancestors)
            .map_err(WalkError::into_io)?;
        let fresh_identity = fstat(fresh.as_fd()).map(|stat| identity(&stat))?;
        if fresh_identity != parent_identity {
            return Err(io::Error::other(
                "the parent directory changed after publishing the file",
            ));
        }
        let stat = fstatat(fresh.as_fd(), leaf)?;
        if identity(&stat) != staged_identity {
            return Err(io::Error::other(
                "the published file is not the one this write renamed into place",
            ));
        }
        Ok(())
    }
}

/// Removes the staged temporary file unless the write published it.
struct TempGuard<'a> {
    parent: BorrowedFd<'a>,
    name: &'a OsStr,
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
            // The temporary file is removed through the pinned directory
            // descriptor, so it is found even if the directory was moved.
            let _ = unlink_at(self.parent, self.name);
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

/// Renders the display path of a staged or published file for the test hooks.
///
/// The path is only an observation aid; no operation ever uses it.
#[cfg(test)]
fn display_path(canonical: &Path, ancestors: &[OsString], name: &OsStr) -> PathBuf {
    let mut path = canonical.to_path_buf();
    for part in ancestors {
        path.push(part);
    }
    path.push(name);
    path
}

/// Joins already-walked components with the component being opened.
fn joined(walked: &[OsString], name: &OsStr) -> PathBuf {
    let mut path = PathBuf::new();
    for part in walked {
        path.push(part);
    }
    path.push(name);
    path
}

/// Validates the destination immediately before publishing.
///
/// The compare-and-swap read is bounded by `max_file_size`: a destination larger
/// than the configured limit is a validation failure, so the write is refused as
/// `NotPublished` instead of being published over unexamined content.
fn validate_destination(
    dir: BorrowedFd<'_>,
    leaf: &OsStr,
    destination: &DestinationState<'_>,
    max_file_size: u64,
) -> io::Result<()> {
    match destination {
        #[cfg(test)]
        DestinationState::Unchecked => Ok(()),
        DestinationState::Absent => match fstatat(dir, leaf) {
            Err(error) if is_missing(&error) => Ok(()),
            Ok(_) => Err(io::Error::other(
                "the destination exists but the operation expected it to be absent",
            )),
            Err(error) => Err(error),
        },
        DestinationState::Hash(expected) => {
            let bytes = read_leaf(dir, leaf, max_file_size)?;
            if ContentHash::from_bytes(&bytes) != **expected {
                return Err(io::Error::other(
                    "the destination content changed before publishing",
                ));
            }
            Ok(())
        }
    }
}

/// Opens a leaf relative to `dir`, rejecting symlinks and blocking specials.
fn open_leaf(dir: BorrowedFd<'_>, leaf: &OsStr) -> io::Result<OwnedFd> {
    open_at(dir, leaf, FILE_FLAGS, 0)
}

/// Reads a leaf's bytes relative to `dir`, requiring a regular file.
///
/// The size is taken from the metadata of the opened descriptor and a file
/// larger than `max_file_size` is refused before a single byte is read. The read
/// is limited to `max_file_size + 1` bytes, so a file that grows during the read
/// is refused by the post-read check instead of being buffered without bound.
fn read_leaf(dir: BorrowedFd<'_>, leaf: &OsStr, max_file_size: u64) -> io::Result<Vec<u8>> {
    let fd = open_leaf(dir, leaf)?;
    let stat = fstat(fd.as_fd())?;
    if !is_regular_mode(stat_mode(&stat)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    let size = stat_size(&stat);
    if size > max_file_size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "file is larger than the configured limit: {size} bytes (max: {max_file_size})"
            ),
        ));
    }
    let mut file = File::from(fd);
    // The descriptor read stays authoritative: the size check above only bounds
    // the buffer, it does not replace reading the opened file. The read is
    // limited to the limit plus one byte, so a file that grows while it is read
    // cannot be buffered without bound and is refused by the post-read check.
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    (&mut file)
        .take(max_file_size.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max_file_size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file grew past the configured limit while it was read",
        ));
    }
    Ok(bytes)
}

/// Opens `name` below `dir` and owns the resulting descriptor.
fn open_at(
    dir: BorrowedFd<'_>,
    name: &OsStr,
    flags: libc::c_int,
    mode: libc::c_uint,
) -> io::Result<OwnedFd> {
    let c_name = CString::new(name.as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "path component contains a NUL byte",
        )
    })?;
    let fd = unsafe { libc::openat(dir.as_raw_fd(), c_name.as_ptr(), flags, mode) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Duplicates a descriptor with close-on-exec set.
fn dup(fd: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    let raw = unsafe { libc::dup(fd.as_raw_fd()) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    let owned = unsafe { OwnedFd::from_raw_fd(raw) };
    let flags = unsafe { libc::fcntl(owned.as_raw_fd(), libc::F_GETFD) };
    if flags < 0
        || unsafe { libc::fcntl(owned.as_raw_fd(), libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(owned)
}

/// Renames `old` to `new` within (possibly) two pinned directory descriptors.
fn rename_at(
    from_dir: BorrowedFd<'_>,
    from: &OsStr,
    to_dir: BorrowedFd<'_>,
    to: &OsStr,
) -> io::Result<()> {
    let from = CString::new(from.as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "path component contains a NUL byte",
        )
    })?;
    let to = CString::new(to.as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "path component contains a NUL byte",
        )
    })?;
    let result = unsafe {
        libc::renameat(
            from_dir.as_raw_fd(),
            from.as_ptr(),
            to_dir.as_raw_fd(),
            to.as_ptr(),
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Removes `name` from the pinned directory `dir`.
fn unlink_at(dir: BorrowedFd<'_>, name: &OsStr) -> io::Result<()> {
    let name = CString::new(name.as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "path component contains a NUL byte",
        )
    })?;
    let result = unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Applies `mode` to the held descriptor; it is the same inode as the
/// destination after the rename.
fn fchmod(fd: BorrowedFd<'_>, mode: u32) -> io::Result<()> {
    let result = unsafe { libc::fchmod(fd.as_raw_fd(), mode as libc::mode_t) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Best-effort directory fsync so the completed rename survives a crash.
fn fsync_directory(dir: BorrowedFd<'_>) {
    // The descriptor is already open, so no path is re-resolved for durability.
    let _ = unsafe { libc::fsync(dir.as_raw_fd()) };
}

fn fstat(fd: BorrowedFd<'_>) -> io::Result<libc::stat> {
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(stat)
}

fn fstatat(dir: BorrowedFd<'_>, name: &OsStr) -> io::Result<libc::stat> {
    let name = CString::new(name.as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "path component contains a NUL byte",
        )
    })?;
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            name.as_ptr(),
            &mut stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } < 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(stat)
}

/// `ino_t` and `dev_t` widths differ between Unix targets (and between the
/// LP64 and ILP32 ABIs of the same target family), so the widening casts are
/// required for portability even where clippy sees them as redundant.
#[allow(clippy::unnecessary_cast)]
fn identity(stat: &libc::stat) -> Identity {
    Identity {
        device: stat.st_dev as u64,
        inode: stat.st_ino as u64,
    }
}

fn stat_mode(stat: &libc::stat) -> u32 {
    // `mode_t` is `u16` on Darwin/BSD and `u32` on Linux. A concrete `as u32`
    // cast is a redundant-cast lint on Linux and `u32::from` is a
    // useless-conversion lint there; widening through a generic bound keeps
    // clippy quiet on every target without any allow attribute.
    fn widen<T: Into<u32>>(mode: T) -> u32 {
        mode.into()
    }
    widen(stat.st_mode)
}

fn stat_size(stat: &libc::stat) -> u64 {
    u64::try_from(stat.st_size).unwrap_or(0)
}

fn is_regular_mode(mode: u32) -> bool {
    mode & 0o170000 == 0o100000
}

fn is_symlink_mode(mode: u32) -> bool {
    mode & 0o170000 == 0o120000
}

/// Returns whether a leaf exists and is a symlink, without following it.
fn is_symlink_entry(dir: BorrowedFd<'_>, name: &OsStr) -> bool {
    fstatat(dir, name).is_ok_and(|stat| is_symlink_mode(stat_mode(&stat)))
}

fn is_symlink_open_error(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::ELOOP)
}

fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}
