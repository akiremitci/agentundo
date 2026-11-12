// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: fs_ops.rs
// Author: Ahmet Kiremitci
// Description: Symlink-safe file inspection and atomic file writes for recovery

//! Filesystem primitives used by the recovery engine.
//!
//! Recovery must never follow a symlink: a link anywhere in the chain could
//! redirect a restore outside the project. [`inspect_current`] walks every
//! component with `symlink_metadata`, rejects a symlinked leaf unconditionally
//! and (by default) rejects symlinked ancestors too. The canonical location is
//! checked once more against the canonical project root as defence in depth.
//!
//! Writes go to a temporary file in the destination directory, are fsynced,
//! given their final permission bits and then renamed into place, so a crash
//! never leaves a half-written file.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use agentundo_core::ContentHash;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Observable state of a project file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CurrentContent {
    /// The path does not exist.
    Absent,
    /// The path exists as a regular file.
    Present {
        /// Content bytes read from disk.
        bytes: Vec<u8>,
        /// Content hash of `bytes`.
        hash: ContentHash,
        /// Whether the owner executable bit is set.
        executable: bool,
    },
}

impl CurrentContent {
    /// Returns the content hash, or `None` when the path is absent.
    pub(crate) fn hash(&self) -> Option<ContentHash> {
        match self {
            Self::Absent => None,
            Self::Present { hash, .. } => Some(hash.clone()),
        }
    }

    /// Returns the content bytes, or `None` when the path is absent.
    pub(crate) fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Absent => None,
            Self::Present { bytes, .. } => Some(bytes),
        }
    }

    /// Returns whether the file is executable, or `false` when absent.
    pub(crate) fn executable(&self) -> bool {
        match self {
            Self::Absent => false,
            Self::Present { executable, .. } => *executable,
        }
    }
}

/// Reason why a path could not be inspected safely.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InspectError {
    /// Human readable explanation.
    pub(crate) message: String,
}

impl InspectError {
    fn new(message: String) -> Self {
        Self { message }
    }

    fn symlink(path: &Path) -> Self {
        Self::new(format!("symlink detected at {}", path.display()))
    }

    fn outside_root(path: &Path) -> Self {
        Self::new(format!(
            "path escapes the canonical project root: {}",
            path.display()
        ))
    }

    fn not_a_file(path: &Path) -> Self {
        Self::new(format!("path is not a regular file: {}", path.display()))
    }

    fn too_large(size: u64, max: u64) -> Self {
        Self::new(format!(
            "file is larger than the configured limit: {size} bytes (max: {max})"
        ))
    }

    fn io(context: &str, path: &Path, source: &io::Error) -> Self {
        Self::new(format!("{context} {}: {source}", path.display()))
    }
}

/// Resolves the canonical project root, reporting missing roots explicitly.
pub(crate) fn canonical_project_root(project_root: &Path) -> Result<PathBuf, InspectError> {
    let canonical = fs::canonicalize(project_root)
        .map_err(|source| InspectError::io("cannot resolve project root", project_root, &source))?;
    let metadata = fs::metadata(&canonical)
        .map_err(|source| InspectError::io("cannot inspect project root", &canonical, &source))?;
    if !metadata.is_dir() {
        return Err(InspectError::new(format!(
            "project root is not a directory: {}",
            project_root.display()
        )));
    }
    Ok(canonical)
}

/// Reads the current state of `relative` below `canonical_root`.
///
/// A missing path is reported as [`CurrentContent::Absent`]. Symlinked leaves
/// are always rejected; symlinked ancestors are rejected when
/// `detect_symlink_ancestors` is set (the safe default).
pub(crate) fn inspect_current(
    canonical_root: &Path,
    relative: &Path,
    detect_symlink_ancestors: bool,
    max_file_size: u64,
) -> Result<CurrentContent, InspectError> {
    let components: Vec<&OsStr> = relative.iter().collect();
    if components.is_empty() {
        return Err(InspectError::not_a_file(relative));
    }

    let mut current = canonical_root.to_path_buf();
    let component_count = components.len();

    for (index, component) in components.into_iter().enumerate() {
        current.push(component);
        let is_last = index + 1 == component_count;

        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(CurrentContent::Absent);
            }
            Err(source) => {
                return Err(InspectError::io("cannot inspect path", &current, &source));
            }
        };

        if metadata.file_type().is_symlink() {
            if is_last || detect_symlink_ancestors {
                return Err(InspectError::symlink(&current));
            }
            // Opt-out mode: the canonical root check below still rejects a link
            // that resolves outside the project.
        } else if (!is_last && !metadata.is_dir()) || (is_last && !metadata.is_file()) {
            return Err(InspectError::not_a_file(relative));
        }
    }

    let resolved = fs::canonicalize(&current)
        .map_err(|source| InspectError::io("cannot resolve path", &current, &source))?;
    if !resolved.starts_with(canonical_root) {
        return Err(InspectError::outside_root(relative));
    }

    let metadata = fs::metadata(&resolved)
        .map_err(|source| InspectError::io("cannot inspect file", &resolved, &source))?;
    if !metadata.is_file() {
        return Err(InspectError::not_a_file(relative));
    }
    if metadata.len() > max_file_size {
        return Err(InspectError::too_large(metadata.len(), max_file_size));
    }

    let bytes = fs::read(&resolved)
        .map_err(|source| InspectError::io("cannot read file", &resolved, &source))?;
    let hash = ContentHash::from_bytes(&bytes);

    Ok(CurrentContent::Present {
        bytes,
        hash,
        executable: is_executable(&metadata),
    })
}

/// Writes `bytes` to `path` atomically.
///
/// The temporary file is created in the destination directory, fsynced, given
/// the final permission bits and renamed over `path`. The caller must verify
/// the resulting hash after this returns.
pub(crate) fn atomic_write(
    path: &Path,
    bytes: &[u8],
    executable: bool,
    preserve_permissions: bool,
) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path has no parent directory: {}", path.display()),
        )
    })?;

    let temp_path = parent.join(format!(
        ".agentundo-tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut guard = TempFileGuard::new(&temp_path);

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp_path)?;
    file.write_all(bytes)?;
    file.flush()?;
    file.sync_all()?;
    drop(file);

    if preserve_permissions {
        set_executable(&temp_path, executable)?;
    }

    fs::rename(&temp_path, path)?;
    guard.persist();
    sync_directory(parent);
    Ok(())
}

/// Removes `path` and fsyncs its directory.
pub(crate) fn remove_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path)?;
    if let Some(parent) = path.parent() {
        sync_directory(parent);
    }
    Ok(())
}

/// Verifies that `path` currently holds exactly `expected` content.
pub(crate) fn verify_content_hash(path: &Path, expected: &ContentHash) -> io::Result<bool> {
    let bytes = fs::read(path)?;
    Ok(ContentHash::from_bytes(&bytes) == *expected)
}

/// Returns whether the owner executable bit is set for `path`.
pub(crate) fn is_executable_path(path: &Path) -> io::Result<bool> {
    let metadata = fs::metadata(path)?;
    Ok(is_executable(&metadata))
}

/// Best-effort directory fsync so a completed rename survives a crash.
pub(crate) fn sync_directory(path: &Path) {
    #[cfg(unix)]
    if let Ok(directory) = File::open(path) {
        let _ = directory.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
fn set_executable(path: &Path, executable: bool) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if executable { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path, _executable: bool) -> io::Result<()> {
    Ok(())
}

/// Removes the temporary file unless the write was published successfully.
struct TempFileGuard<'a> {
    path: &'a Path,
    persisted: bool,
}

impl<'a> TempFileGuard<'a> {
    fn new(path: &'a Path) -> Self {
        Self {
            path,
            persisted: false,
        }
    }

    fn persist(&mut self) {
        self.persisted = true;
    }
}

impl Drop for TempFileGuard<'_> {
    fn drop(&mut self) {
        if !self.persisted {
            let _ = fs::remove_file(self.path);
        }
    }
}
