// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: anchor_unsupported.rs
// Author: Ahmet Kiremitci
// Description: Refusal implementation of the anchored layer on unsupported hosts

//! Refusal implementation of the anchored layer.
//!
//! A platform that cannot provide anchored (descriptor or handle based)
//! filesystem guarantees must refuse recovery writes instead of falling back to
//! path based operations, which would silently reintroduce the
//! parent-directory TOCTOU. Opening the anchored root therefore already fails,
//! so no recovery write can start on such a host.

use std::io;
use std::path::Path;

use agentundo_core::ContentHash;

use super::{DestinationState, RemoveError};
use crate::fs_ops::{AtomicWriteError, CurrentContent, InspectError};

/// Placeholder root that never opens successfully.
pub(crate) struct Root;

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "anchored filesystem operations are not available on this platform; \
         recovery refuses to write instead of falling back to path based I/O",
    )
}

impl Root {
    pub(crate) fn open(project_root: &Path) -> Result<Self, InspectError> {
        Err(InspectError::io(
            "cannot guarantee anchored filesystem operations",
            project_root,
            &unsupported(),
        ))
    }

    pub(crate) fn canonical_root(&self) -> &Path {
        Path::new("")
    }

    pub(crate) fn verify_root(&self) -> io::Result<()> {
        Err(unsupported())
    }

    pub(crate) fn inspect(
        &self,
        _relative: &Path,
        _detect_symlink_ancestors: bool,
        _max_file_size: u64,
    ) -> Result<CurrentContent, InspectError> {
        Err(InspectError::io(
            "cannot inspect path",
            Path::new(""),
            &unsupported(),
        ))
    }

    // Same signature as the supported platforms; see the Unix implementation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn atomic_write(
        &self,
        _relative: &Path,
        _bytes: &[u8],
        _staged_expected: Option<&ContentHash>,
        _destination: DestinationState<'_>,
        _final_mode: Option<u32>,
        _detect_symlink_ancestors: bool,
        _max_file_size: u64,
    ) -> Result<(), AtomicWriteError> {
        Err(AtomicWriteError::NotPublished(unsupported()))
    }

    pub(crate) fn remove(
        &self,
        _relative: &Path,
        _expected: &ContentHash,
        _detect_symlink_ancestors: bool,
        _max_file_size: u64,
    ) -> Result<(), RemoveError> {
        Err(RemoveError::NotRemoved(unsupported()))
    }

    pub(crate) fn content_hash(
        &self,
        _relative: &Path,
        _detect_symlink_ancestors: bool,
        _max_file_size: u64,
    ) -> io::Result<Option<ContentHash>> {
        Err(unsupported())
    }

    pub(crate) fn entry_exists(
        &self,
        _relative: &Path,
        _detect_symlink_ancestors: bool,
    ) -> io::Result<bool> {
        Err(unsupported())
    }

    pub(crate) fn mode_of(
        &self,
        _relative: &Path,
        _detect_symlink_ancestors: bool,
    ) -> io::Result<Option<u32>> {
        Err(unsupported())
    }
}
