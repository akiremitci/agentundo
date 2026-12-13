// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: fs_ops.rs
// Author: Ahmet Kiremitci
// Description: Filesystem result types and permission rules for anchored recovery I/O

//! Filesystem result types and permission rules used by the recovery engine.
//!
//! Every filesystem operation of the recovery engine is *anchored*: it is
//! performed relative to a directory descriptor or handle opened once for the
//! canonical project root. See [`crate::anchor::AnchoredRoot`] for the platform
//! layer and the exact validation sequence. On Unix every step uses the POSIX
//! `*at` family, so no absolute path is ever re-resolved by name. On Windows a
//! directory is reached by opening its absolute path, but every content write
//! and delete is executed relative to the pinned parent handle through
//! `NtCreateFile(RootDirectory = parent)` and
//! `SetFileInformationByHandle(...RootDirectory = parent)`, and directory
//! identities (volume serial + file index) are compared before publishing.
//!
//! This module only holds the platform independent pieces: the observable
//! content state, the inspection errors, the atomic-write failure phases, the
//! permission resolution rule and the temporary file naming. It never touches
//! the filesystem itself, so it cannot be the place where a path is followed.
//!
//! Every destination read (compare-and-swap validation, delete validation and
//! rollback verification) is bounded by [`crate::EngineConfig::max_file_size`]:
//! the size is read from the metadata of the already opened file and a larger
//! destination is refused *before* its bytes are read. An oversized destination
//! is therefore a validation failure (a `NotPublished` refusal for a write, a
//! `NotRemoved` refusal for a delete), never a silent pass and never an
//! unbounded read.
//!
//! The temporary file of an atomic write is always created `0o600` and keeps
//! exactly those bits for its whole lifetime: the final mode is applied to the
//! **destination** after the rename, through the handle that was opened before
//! the rename. A crash can therefore never leave a world-readable temporary file
//! behind, and a restore never widens permissions at any intermediate step. The
//! final bits are resolved by [`resolve_restore_mode`], which never widens a
//! legacy file and never re-creates setuid/setgid/sticky bits.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
use std::cell::RefCell;

use agentundo_core::ContentHash;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Returns the name of the next temporary file of an atomic write.
///
/// The name is a single path component, so it can be passed to the anchored
/// `openat`/`renameat` calls of the directory that receives it.
pub(crate) fn next_temp_name() -> String {
    format!(
        ".agentundo-tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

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
    pub(crate) fn new(message: String) -> Self {
        Self { message }
    }

    pub(crate) fn symlink(path: &Path) -> Self {
        Self::new(format!("symlink detected at {}", path.display()))
    }

    pub(crate) fn outside_root(path: &Path) -> Self {
        Self::new(format!(
            "path escapes the canonical project root: {}",
            path.display()
        ))
    }

    pub(crate) fn not_a_file(path: &Path) -> Self {
        Self::new(format!("path is not a regular file: {}", path.display()))
    }

    pub(crate) fn too_large(size: u64, max: u64) -> Self {
        Self::new(format!(
            "file is larger than the configured limit: {size} bytes (max: {max})"
        ))
    }

    pub(crate) fn io(context: &str, path: &Path, source: &io::Error) -> Self {
        Self::new(format!("{context} {}: {source}", path.display()))
    }
}

/// Resolves the canonical project root, reporting missing roots explicitly.
///
/// This is the only name based lookup of the anchored layer: the resulting
/// canonical path is opened exactly once and every later operation is derived
/// from that handle. It is also used to validate the read-only resolution of an
/// opt-out symlinked ancestor.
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
    ///
    /// Unix only: Windows has no POSIX bits to apply after the rename.
    #[cfg(unix)]
    ModeNotApplied(io::Error),
    /// The rename and the final bits succeeded, but fsyncing them failed: the
    /// destination holds the new content and bits, their durability is unknown.
    ///
    /// Unix only: Windows flushes the staged handle before the rename and
    /// cannot fsync a directory.
    #[cfg(unix)]
    NotDurable(io::Error),
    /// The rename succeeded, but the anchored re-check could not confirm that
    /// the destination still is the file this write renamed into place (it was
    /// swapped, hidden behind a symlink, or its parent left the project). The
    /// destination state is unknown, so the caller must journal the change and
    /// let the batch rollback restore the previous state.
    NotStable(io::Error),
}

impl std::fmt::Display for AtomicWriteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotPublished(source) => write!(formatter, "{source}"),
            #[cfg(unix)]
            Self::ModeNotApplied(source) => {
                write!(formatter, "{source} (the destination was already replaced)")
            }
            #[cfg(unix)]
            Self::NotDurable(source) => write!(
                formatter,
                "{source} (the destination was already replaced and may not be durable)"
            ),
            Self::NotStable(source) => write!(
                formatter,
                "{source} (the destination was already replaced but is not the published file)"
            ),
        }
    }
}

impl std::error::Error for AtomicWriteError {}

impl AtomicWriteError {
    /// Returns whether the destination may already hold the new content.
    ///
    /// Only [`AtomicWriteError::NotPublished`] guarantees that the rename has
    /// not happened.
    pub(crate) fn is_published(&self) -> bool {
        !matches!(self, Self::NotPublished(_))
    }

    /// Returns the underlying I/O error.
    pub(crate) fn into_io(self) -> io::Error {
        match self {
            Self::NotPublished(source) => source,
            #[cfg(unix)]
            Self::ModeNotApplied(source) => source,
            #[cfg(unix)]
            Self::NotDurable(source) => source,
            Self::NotStable(source) => source,
        }
    }
}

#[cfg(all(test, unix))]
type BeforeRenameHook = Box<dyn Fn(&Path) -> bool>;

#[cfg(all(test, unix))]
thread_local! {
    /// Test-only hook called with the staged file's display path immediately
    /// before the pre-publish validation and the rename. Returning `false`
    /// aborts the operation, so a test can observe the temporary file's bits or
    /// swap the destination without publishing anything.
    ///
    /// The path is only a display/observation aid: it is never used to perform
    /// the operation itself, which stays anchored to the directory handle.
    static BEFORE_RENAME_HOOK: RefCell<Option<BeforeRenameHook>> = RefCell::new(None);
}

/// Runs the installed pre-publish hook, defaulting to "proceed".
#[cfg(all(test, unix))]
pub(crate) fn before_rename_hook(path: &Path) -> bool {
    BEFORE_RENAME_HOOK.with(|slot| match slot.borrow().as_ref() {
        Some(hook) => hook(path),
        None => true,
    })
}

/// Installs or clears the pre-publish hook of the current thread.
///
/// Unix only: the Windows layer validates the destination through the pinned
/// parent handle instead, so it has no pre-publish window to instrument.
#[cfg(all(test, unix))]
pub(crate) fn set_before_rename_hook(hook: Option<BeforeRenameHook>) {
    BEFORE_RENAME_HOOK.with(|slot| *slot.borrow_mut() = hook);
}

#[cfg(test)]
type AfterRenameHook = Box<dyn Fn(&Path)>;

#[cfg(test)]
thread_local! {
    /// Test-only hook called with the published destination's display path
    /// immediately after the rename succeeded and before the post-publish
    /// identity check. It cannot abort anything: the change is already
    /// published. Its only purpose is to let a test replace the destination in
    /// that window and observe the [`AtomicWriteError::NotStable`] path.
    ///
    /// The path is only a display/observation aid: it is never used to perform
    /// the operation itself.
    static AFTER_RENAME_HOOK: RefCell<Option<AfterRenameHook>> = RefCell::new(None);
}

/// Runs the installed post-publish hook, defaulting to "do nothing".
#[cfg(test)]
pub(crate) fn after_rename_hook(path: &Path) {
    AFTER_RENAME_HOOK.with(|slot| {
        if let Some(hook) = slot.borrow().as_ref() {
            hook(path);
        }
    });
}

/// Installs or clears the post-publish hook of the current thread.
#[cfg(test)]
pub(crate) fn set_after_rename_hook(hook: Option<AfterRenameHook>) {
    AFTER_RENAME_HOOK.with(|slot| *slot.borrow_mut() = hook);
}

#[cfg(test)]
type RootVerifyHook = Box<dyn Fn(&Path)>;

#[cfg(test)]
thread_local! {
    /// Test-only hook called with the canonical project root immediately before
    /// the root identity re-verification of a mutating operation. It lets a test
    /// swap the root path in that window and observe the refusal.
    ///
    /// The path is only a display/observation aid: it is never used to perform
    /// the operation itself.
    static ROOT_VERIFY_HOOK: RefCell<Option<RootVerifyHook>> = RefCell::new(None);
}

/// Runs the installed root-verification hook, defaulting to "do nothing".
#[cfg(test)]
pub(crate) fn run_root_verify_hook(root: &Path) {
    ROOT_VERIFY_HOOK.with(|slot| {
        if let Some(hook) = slot.borrow().as_ref() {
            hook(root);
        }
    });
}

/// Installs or clears the root-verification hook of the current thread.
#[cfg(test)]
pub(crate) fn set_root_verify_hook(hook: Option<RootVerifyHook>) {
    ROOT_VERIFY_HOOK.with(|slot| *slot.borrow_mut() = hook);
}

#[cfg(test)]
mod tests {
    use super::*;
    // The anchored write/delete fixtures are Unix only: the Windows layer is
    // covered by the `cfg(windows)` tests of `anchor_windows.rs`, and these
    // imports would be unused in a Windows test build.
    #[cfg(unix)]
    use crate::anchor::{AnchoredRoot, DestinationState, RemoveError};

    /// Limit used by the write tests: large enough for every fixture.
    #[cfg(unix)]
    const TEST_LIMIT: u64 = 10 * 1024 * 1024;

    #[cfg(unix)]
    fn root(path: &Path) -> AnchoredRoot {
        AnchoredRoot::open(path, true).expect("opens the anchored root")
    }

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
        let anchor = root(temp.path());
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        anchor
            .atomic_write(
                Path::new("restored.txt"),
                b"new",
                None,
                DestinationState::Unchecked,
                Some(0o640),
                TEST_LIMIT,
            )
            .expect("writes atomically");

        assert_eq!(fs::read(&path).expect("reads"), b"new".to_vec());
        assert_eq!(mode_of(&anchor, "restored.txt"), Some(0o640));
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_without_a_resolved_mode_keeps_the_private_temp_bits() {
        let temp = tempfile::tempdir().expect("temp dir");
        let anchor = root(temp.path());
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        anchor
            .atomic_write(
                Path::new("restored.txt"),
                b"new",
                None,
                DestinationState::Unchecked,
                None,
                TEST_LIMIT,
            )
            .expect("writes atomically");

        assert_eq!(mode_of(&anchor, "restored.txt"), Some(0o600));
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_can_publish_a_file_without_any_access_bit() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        let anchor = root(temp.path());
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        // A recorded `0o000` mode must not turn a correct write into a failure:
        // the durability fsync uses the handle opened before the chmod.
        let expected = ContentHash::from_bytes(b"new");
        anchor
            .atomic_write(
                Path::new("restored.txt"),
                b"new",
                Some(&expected),
                DestinationState::Unchecked,
                Some(0o000),
                TEST_LIMIT,
            )
            .expect("writes atomically");
        assert_eq!(mode_of(&anchor, "restored.txt"), Some(0o000));

        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("restores access");
        assert_eq!(fs::read(&path).expect("reads"), b"new".to_vec());
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_refuses_to_publish_content_that_does_not_match() {
        let temp = tempfile::tempdir().expect("temp dir");
        let anchor = root(temp.path());
        let path = temp.path().join("restored.txt");
        fs::write(&path, b"old").expect("writes the old content");

        let wrong = ContentHash::from_bytes(b"something else");
        let error = anchor
            .atomic_write(
                Path::new("restored.txt"),
                b"new",
                Some(&wrong),
                DestinationState::Unchecked,
                Some(0o644),
                TEST_LIMIT,
            )
            .expect_err("the staged content must be verified");

        assert!(!error.is_published(), "the rename must not have happened");
        assert_eq!(mode_of(&anchor, "restored.txt"), Some(0o644));
        assert_eq!(fs::read(&path).expect("reads"), b"old".to_vec());
        assert!(temp_files(temp.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_refuses_a_destination_over_the_size_limit() {
        let temp = tempfile::tempdir().expect("temp dir");
        let anchor = root(temp.path());
        let path = temp.path().join("huge.txt");
        let big = vec![b'x'; 64];
        fs::write(&path, &big).expect("writes the oversized destination");

        // The compare-and-swap read is bounded: the destination is refused from
        // its metadata size, before a byte is read and before anything is
        // published.
        let expected = ContentHash::from_bytes(&big);
        let error = anchor
            .atomic_write(
                Path::new("huge.txt"),
                b"new",
                None,
                DestinationState::Hash(&expected),
                Some(0o600),
                8,
            )
            .expect_err("the oversized destination must be refused");

        assert!(!error.is_published(), "the rename must not have happened");
        assert!(
            error
                .to_string()
                .contains("larger than the configured limit"),
            "{error}"
        );
        assert_eq!(fs::read(&path).expect("reads"), big);
        assert!(temp_files(temp.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn remove_refuses_a_destination_over_the_size_limit() {
        let temp = tempfile::tempdir().expect("temp dir");
        let anchor = root(temp.path());
        let path = temp.path().join("huge.txt");
        let big = vec![b'x'; 64];
        fs::write(&path, &big).expect("writes the oversized destination");

        let expected = ContentHash::from_bytes(&big);
        let error = anchor
            .remove(Path::new("huge.txt"), &expected, 8)
            .expect_err("the oversized destination must be refused");

        // Nothing was unlinked: an oversized file is never examined and never
        // deleted.
        assert!(matches!(error, RemoveError::NotRemoved(_)));
        assert_eq!(fs::read(&path).expect("reads"), big);
    }

    #[cfg(unix)]
    #[test]
    fn the_staged_file_keeps_private_bits_until_the_rename() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        let anchor = root(temp.path());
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
            let bits = fs::symlink_metadata(staged)
                .expect("staged metadata")
                .permissions()
                .mode()
                & 0o777;
            recorder.borrow_mut().push(bits);
            false
        })));
        let error = anchor.atomic_write(
            Path::new("restored.txt"),
            b"new",
            None,
            DestinationState::Unchecked,
            Some(0o777),
            TEST_LIMIT,
        );
        set_before_rename_hook(None);

        assert!(!error
            .expect_err("the hook aborted the rename")
            .is_published());
        let observed = observed.borrow();
        assert_eq!(observed.len(), 1, "the hook must run exactly once");
        assert_eq!(
            observed[0], 0o600,
            "the staged file carried {:#o} before the rename",
            observed[0]
        );

        // Nothing was published and no temporary file was left behind.
        assert_eq!(fs::read(&path).expect("reads"), b"old".to_vec());
        assert_eq!(mode_of(&anchor, "restored.txt"), Some(0o640));
        assert!(temp_files(temp.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_no_temporary_file_and_keeps_the_destination_bits() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        let anchor = root(temp.path());
        // Renaming a file over a directory always fails, after the temporary
        // file has been created: the guard must clean it up.
        let destination = temp.path().join("destination");
        fs::create_dir(&destination).expect("destination directory");
        fs::set_permissions(&destination, fs::Permissions::from_mode(0o750))
            .expect("sets the directory mode");

        let error = anchor
            .atomic_write(
                Path::new("destination"),
                b"bytes",
                None,
                DestinationState::Unchecked,
                Some(0o600),
                TEST_LIMIT,
            )
            .expect_err("the rename must fail");
        assert!(!error.is_published());
        assert!(destination.is_dir());

        assert!(temp_files(temp.path()).is_empty());
        assert_eq!(metadata_mode(&destination), 0o750);
    }

    /// Reads the permission bits through the anchored layer.
    #[cfg(unix)]
    fn mode_of(anchor: &AnchoredRoot, relative: &str) -> Option<u32> {
        anchor.mode_of(Path::new(relative)).expect("mode")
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

    #[cfg(unix)]
    fn metadata_mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::symlink_metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    }
}
