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
//!
//! The temporary file is always created `0o600`: group and other can never read
//! a restored file, not even for the moment between write and rename. The final
//! bits are resolved by [`resolve_restore_mode`], which never widens a legacy
//! file and never re-creates setuid/setgid/sticky bits.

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
        /// Permission bits masked to `0o7777`, or `None` on a non-Unix host.
        mode: Option<u32>,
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

    /// Returns the current permission bits masked to `0o7777`, or `None` when
    /// the path is absent or the host is not Unix.
    pub(crate) fn mode(&self) -> Option<u32> {
        match self {
            Self::Absent => None,
            Self::Present { mode, .. } => *mode,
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

    let metadata = fs::symlink_metadata(&resolved)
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
    // The bits come from `symlink_metadata`, so a link is never followed even
    // if the canonical root check above were ever bypassed.
    let mode = permissions_mode(&metadata);

    Ok(CurrentContent::Present { bytes, hash, mode })
}

/// Resolves the permission bits a restore must apply to the destination.
///
/// The rule is deliberately asymmetric, because the two inputs have different
/// trust levels:
///
/// - `recorded` bits come from a hash-verified snapshot. When they exist they
///   win, but only `0o777` of them: setuid, setgid and sticky bits are dropped
///   on purpose, because a restore must never re-create a privilege bit.
/// - Legacy records have no bits. When the file still exists its own current
///   bits are applied unchanged, so a legacy undo neither widens a private
///   `0o600` file nor narrows a shared `0o640` one.
/// - A legacy record being restored to an absent path falls back to `0o600`, or
///   `0o700` for a recorded executable. The old `0o644`/`0o755` defaults made a
///   restored file world-readable.
///
/// The result is always masked to `0o777`.
pub(crate) fn resolve_restore_mode(
    recorded: Option<u32>,
    current: Option<u32>,
    executable: bool,
) -> u32 {
    match recorded.or(current) {
        Some(mode) => mode & 0o777,
        None if executable => 0o700,
        None => 0o600,
    }
}

/// Writes `bytes` to `path` atomically.
///
/// The temporary file is created `0o600` in the destination directory and
/// fsynced. Only when the bytes are safely on disk is the resolved final mode
/// applied to it and the file renamed over `path`, so group and other can never
/// read a restored file at any point. `final_mode` of `None` keeps the `0o600`
/// bits the temporary file was created with; it never widens them.
///
/// On any error the temporary file is removed and the destination keeps its own
/// content and bits. The caller must verify the resulting hash afterwards.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8], final_mode: Option<u32>) -> io::Result<()> {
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

    if let Some(mode) = final_mode {
        apply_mode(&temp_path, mode)?;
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

/// Returns the permission bits of `path` masked to `0o7777`.
///
/// The path is inspected with `symlink_metadata`, so a link is never followed.
/// A non-Unix host reports `None`.
pub(crate) fn current_mode(path: &Path) -> io::Result<Option<u32>> {
    let metadata = fs::symlink_metadata(path)?;
    Ok(permissions_mode(&metadata))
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
fn permissions_mode(metadata: &fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(metadata.permissions().mode() & 0o7777)
}

#[cfg(not(unix))]
fn permissions_mode(_metadata: &fs::Metadata) -> Option<u32> {
    None
}

/// Applies `mode` (masked to `0o777`) to a path; a no-op on non-Unix hosts.
#[cfg(unix)]
fn apply_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777))
}

#[cfg(not(unix))]
fn apply_mode(_path: &Path, _mode: u32) -> io::Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_restore_mode_prefers_recorded_bits() {
        // A recorded snapshot wins over whatever the file looks like now.
        assert_eq!(resolve_restore_mode(Some(0o600), Some(0o644), false), 0o600);
        assert_eq!(resolve_restore_mode(Some(0o755), Some(0o600), true), 0o755);
        assert_eq!(resolve_restore_mode(Some(0o600), None, false), 0o600);
    }

    #[test]
    fn resolve_restore_mode_drops_privilege_bits() {
        // setuid, setgid and sticky never survive a restore.
        assert_eq!(resolve_restore_mode(Some(0o4755), Some(0o644), true), 0o755);
        assert_eq!(resolve_restore_mode(Some(0o2755), None, true), 0o755);
        assert_eq!(resolve_restore_mode(Some(0o1777), None, true), 0o777);
    }

    #[test]
    fn resolve_restore_mode_never_widens_a_legacy_file() {
        // A legacy record (no bits) keeps the current bits of an existing file.
        assert_eq!(resolve_restore_mode(None, Some(0o600), false), 0o600);
        assert_eq!(resolve_restore_mode(None, Some(0o640), false), 0o640);
        assert_eq!(resolve_restore_mode(None, Some(0o600), true), 0o600);
        assert_eq!(resolve_restore_mode(None, Some(0o644), false), 0o644);
    }

    #[test]
    fn resolve_restore_mode_defaults_privately_for_an_absent_legacy_path() {
        assert_eq!(resolve_restore_mode(None, None, false), 0o600);
        assert_eq!(resolve_restore_mode(None, None, true), 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_applies_the_resolved_mode() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        atomic_write(&path, b"new", Some(0o640)).expect("writes atomically");

        assert_eq!(fs::read(&path).expect("reads"), b"new".to_vec());
        assert_eq!(current_mode(&path).expect("mode"), Some(0o640));
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_without_a_resolved_mode_keeps_the_private_temp_bits() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        atomic_write(&path, b"new", None).expect("writes atomically");

        assert_eq!(current_mode(&path).expect("mode"), Some(0o600));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_no_temporary_file_and_keeps_the_destination_bits() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        // Renaming a file over a directory always fails, after the temporary
        // file has been created: the guard must clean it up.
        let destination = temp.path().join("destination");
        fs::create_dir(&destination).expect("destination directory");
        fs::set_permissions(&destination, fs::Permissions::from_mode(0o750))
            .expect("sets the directory mode");

        atomic_write(&destination, b"bytes", Some(0o600)).expect_err("the rename must fail");
        assert!(destination.is_dir());

        let leftovers: Vec<_> = fs::read_dir(temp.path())
            .expect("reads the directory")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".agentundo-tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");
        assert_eq!(current_mode(&destination).expect("mode"), Some(0o750));
    }
}
