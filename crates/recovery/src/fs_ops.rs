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
//! verified and only then renamed into place, so a crash never leaves a
//! half-written file.
//!
//! The temporary file is created `0o600` and keeps exactly those bits for its
//! whole lifetime: the final mode is applied to the **destination**, after the
//! rename. A crash can therefore never leave a world-readable temporary file
//! behind, and a restore never widens permissions at any intermediate step. The
//! final bits are resolved by [`resolve_restore_mode`], which never widens a
//! legacy file and never re-creates setuid/setgid/sticky bits.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
use std::cell::RefCell;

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

/// Failure of an atomic write, split by whether the destination was replaced.
///
/// The distinction matters to the caller: before the rename the destination
/// still holds its previous content and bits, so the write can simply be
/// reported as failed. After the rename the destination already holds the new
/// content, so the engine must journal the change before reporting the error,
/// otherwise the batch rollback could not restore the previous state.
#[derive(Debug)]
pub(crate) enum AtomicWriteError {
    /// The write failed before the rename; the destination is untouched.
    NotPublished(io::Error),
    /// The rename succeeded but the final permission bits could not be applied:
    /// the destination holds the new content with the private `0o600` bits.
    ModeNotApplied(io::Error),
    /// The rename and the final bits succeeded, but fsyncing them failed: the
    /// destination holds the new content and bits, their durability is unknown.
    NotDurable(io::Error),
}

impl std::fmt::Display for AtomicWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotPublished(source) => write!(formatter, "{source}"),
            Self::ModeNotApplied(source) => {
                write!(formatter, "{source} (the destination was already replaced)")
            }
            Self::NotDurable(source) => write!(
                formatter,
                "{source} (the destination was already replaced and may not be durable)"
            ),
        }
    }
}

impl std::error::Error for AtomicWriteError {}

impl AtomicWriteError {
    /// Returns whether the destination already holds the new content.
    pub(crate) fn is_published(&self) -> bool {
        !matches!(self, Self::NotPublished(_))
    }

    /// Returns the underlying I/O error.
    pub(crate) fn into_io(self) -> io::Error {
        match self {
            Self::NotPublished(source)
            | Self::ModeNotApplied(source)
            | Self::NotDurable(source) => source,
        }
    }
}

/// Writes `bytes` to `path` atomically.
///
/// The sequence is fixed and must not be reordered:
///
/// 1. The temporary file is created `0o600` in the destination directory, the
///    bytes are written and the file is fsynced. The temporary file carries
///    exactly `0o600` for its whole lifetime: nothing ever widens it, so a
///    crash in any later window cannot leave a readable temporary file behind
///    (the crash path cannot run the in-process cleanup guard).
/// 2. The staged file is read back and compared with `expected` (or, when that
///    is `None`, with the hash of `bytes`). A mismatch aborts here, while the
///    destination is still untouched: strictly stronger than verifying after
///    the rename.
/// 3. The temporary file is renamed over `path`. From this point the
///    destination is the real file and the cleanup guard must never remove it.
/// 4. `final_mode` is applied to the destination and fsynced through the handle
///    opened in step 1, so the bits are durable even when the final mode denies
///    every later open (for example a recorded `0o000`). The directory is
///    fsynced last.
///
/// `final_mode` of `None` keeps the `0o600` bits the temporary file was created
/// with; it never widens them.
///
/// On [`AtomicWriteError::NotPublished`] the destination keeps its own content
/// and bits and the temporary file is removed. A post-rename failure is
/// reported as an error instead of being swallowed, so the caller can roll the
/// batch back.
pub(crate) fn atomic_write(
    path: &Path,
    bytes: &[u8],
    expected: Option<&ContentHash>,
    final_mode: Option<u32>,
) -> Result<(), AtomicWriteError> {
    let parent = path.parent().ok_or_else(|| {
        AtomicWriteError::NotPublished(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path has no parent directory: {}", path.display()),
        ))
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
    let mut file = options
        .open(&temp_path)
        .map_err(AtomicWriteError::NotPublished)?;
    file.write_all(bytes)
        .map_err(AtomicWriteError::NotPublished)?;
    file.flush().map_err(AtomicWriteError::NotPublished)?;
    file.sync_all().map_err(AtomicWriteError::NotPublished)?;

    // Verify the staged bytes while the temporary file is still `0o600` and
    // therefore readable: the destination is not touched on a mismatch.
    let staged = fs::read(&temp_path).map_err(AtomicWriteError::NotPublished)?;
    let expected_hash = match expected {
        Some(hash) => hash.clone(),
        None => ContentHash::from_bytes(bytes),
    };
    if ContentHash::from_bytes(&staged) != expected_hash {
        return Err(AtomicWriteError::NotPublished(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "staged content for {} does not match the expected hash",
                path.display()
            ),
        )));
    }

    // A Windows host cannot rename a file that is still open without delete
    // sharing, and permission bits are a no-op there anyway.
    #[cfg(not(unix))]
    drop(file);

    #[cfg(test)]
    if !before_rename_hook(&temp_path) {
        return Err(AtomicWriteError::NotPublished(io::Error::other(
            "the rename was aborted by the test hook",
        )));
    }

    fs::rename(&temp_path, path).map_err(AtomicWriteError::NotPublished)?;
    // The rename has happened: `path` is the real file now, so the guard must
    // never delete it, whatever happens next.
    guard.persist();

    #[cfg(unix)]
    if let Some(mode) = final_mode {
        apply_mode(path, mode).map_err(AtomicWriteError::ModeNotApplied)?;
        // The handle was opened before the chmod and still refers to the same
        // inode, so the new bits can be flushed without reopening a file that
        // may no longer grant any access.
        file.sync_all().map_err(AtomicWriteError::NotDurable)?;
    }
    #[cfg(not(unix))]
    let _ = final_mode;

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

#[cfg(test)]
type BeforeRenameHook = Box<dyn Fn(&Path) -> bool>;

#[cfg(test)]
thread_local! {
    /// Test-only hook called with the staged path immediately before the
    /// rename. Returning `false` aborts the rename, so a test can observe the
    /// temporary file's bits without publishing anything.
    static BEFORE_RENAME_HOOK: RefCell<Option<BeforeRenameHook>> = RefCell::new(None);
}

/// Runs the installed pre-rename hook, defaulting to "proceed".
#[cfg(test)]
fn before_rename_hook(path: &Path) -> bool {
    BEFORE_RENAME_HOOK.with(|slot| match slot.borrow().as_ref() {
        Some(hook) => hook(path),
        None => true,
    })
}

/// Installs or clears the pre-rename hook of the current thread.
#[cfg(test)]
pub(crate) fn set_before_rename_hook(hook: Option<BeforeRenameHook>) {
    BEFORE_RENAME_HOOK.with(|slot| *slot.borrow_mut() = hook);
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

        atomic_write(&path, b"new", None, Some(0o640)).expect("writes atomically");

        assert_eq!(fs::read(&path).expect("reads"), b"new".to_vec());
        assert_eq!(current_mode(&path).expect("mode"), Some(0o640));
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_without_a_resolved_mode_keeps_the_private_temp_bits() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        atomic_write(&path, b"new", None, None).expect("writes atomically");

        assert_eq!(current_mode(&path).expect("mode"), Some(0o600));
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_can_publish_a_file_without_any_access_bit() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        // A recorded `0o000` mode must not turn a correct write into a failure:
        // the durability fsync uses the handle opened before the chmod.
        let expected = ContentHash::from_bytes(b"new");
        atomic_write(&path, b"new", Some(&expected), Some(0o000)).expect("writes atomically");
        assert_eq!(current_mode(&path).expect("mode"), Some(0o000));

        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("restores access");
        assert_eq!(fs::read(&path).expect("reads"), b"new".to_vec());
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_refuses_to_publish_content_that_does_not_match() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        let wrong = ContentHash::from_bytes(b"something else");
        let error = atomic_write(&path, b"new", Some(&wrong), Some(0o644))
            .expect_err("the staged content must be verified");

        assert!(!error.is_published(), "the rename must not have happened");
        assert_eq!(current_mode(&path).expect("mode"), Some(0o644));
        assert_eq!(fs::read(&path).expect("reads"), b"old".to_vec());
        assert!(temp_files(temp.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_staged_file_keeps_private_bits_until_the_rename() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).expect("sets the old mode");

        // The hook runs at the exact instant of the rename and aborts it, so
        // the staged file can be inspected without publishing anything. If the
        // chmod ever moves back before the rename, the observed bits widen and
        // this test fails.
        let observed = std::rc::Rc::new(RefCell::new(Vec::new()));
        let recorder = std::rc::Rc::clone(&observed);
        set_before_rename_hook(Some(Box::new(move |staged: &Path| {
            recorder
                .borrow_mut()
                .push(current_mode(staged).expect("mode").expect("unix"));
            false
        })));
        let error = atomic_write(&path, b"new", None, Some(0o777));
        set_before_rename_hook(None);

        assert!(!error
            .expect_err("the hook aborted the rename")
            .is_published());
        let observed = observed.borrow();
        assert_eq!(observed.len(), 1, "the hook must run exactly once");
        assert_eq!(
            observed[0] & 0o777,
            0o600,
            "the staged file carried {:#o} before the rename",
            observed[0]
        );

        // Nothing was published and no temporary file was left behind.
        assert_eq!(fs::read(&path).expect("reads"), b"old".to_vec());
        assert_eq!(current_mode(&path).expect("mode"), Some(0o640));
        assert!(temp_files(temp.path()).is_empty());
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

        let error = atomic_write(&destination, b"bytes", None, Some(0o600))
            .expect_err("the rename must fail");
        assert!(!error.is_published());
        assert!(destination.is_dir());

        assert!(temp_files(temp.path()).is_empty());
        assert_eq!(current_mode(&destination).expect("mode"), Some(0o750));
    }

    /// Names of the leftover temporary files in `directory`.
    #[cfg(unix)]
    fn temp_files(directory: &Path) -> Vec<String> {
        fs::read_dir(directory)
            .expect("reads the directory")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".agentundo-tmp-"))
            .collect()
    }
}
