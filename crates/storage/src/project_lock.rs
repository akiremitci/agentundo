// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: project_lock.rs
// Author: Ahmet Kiremitci
// Description: Cross-process advisory project lock with stale-lock recovery

//! Cross-process project lock shared by the CLI and the desktop app.
//!
//! Recovery must never run twice for the same project: a CLI undo and a desktop
//! undo racing each other could write conflicting file states. The lock is an
//! advisory, exclusive lock file at `<project_root>/.agentundo/project.lock`.
//!
//! The implementation is dependency-free and uses an atomic `create_new` lock
//! file that records the owner pid, a creation timestamp and a random-ish owner
//! token. A lock left behind by a crashed process is taken over once it is
//! older than the configured timeout *and* its pid is no longer alive; a live
//! owner is never preempted.
//!
//! # Example
//!
//! ```no_run
//! use agentundo_storage::ProjectLock;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let lock = ProjectLock::acquire(std::path::Path::new("/path/to/project"))?;
//! // ... perform recovery exclusively ...
//! drop(lock);
//! # Ok(())
//! # }
//! ```

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::{StorageError, StorageResult};

/// Directory created inside the project root that holds the lock file.
pub const LOCK_DIR_NAME: &str = ".agentundo";
/// Lock file name inside [`LOCK_DIR_NAME`].
pub const LOCK_FILE_NAME: &str = "project.lock";
/// Default age after which a lock owned by a dead process may be taken over.
pub const DEFAULT_STALE_AFTER: Duration = Duration::from_secs(600);

/// Maximum number of create/steal attempts before giving up.
const MAX_ATTEMPTS: u32 = 4;

static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// An exclusive lock on one project root.
///
/// The lock is released when the value is dropped, but only if this process
/// still owns the file: a lock that was taken over after a stall is never
/// deleted by its former owner.
#[must_use = "the project lock is released as soon as it is dropped"]
#[derive(Debug)]
pub struct ProjectLock {
    path: PathBuf,
    token: String,
}

impl ProjectLock {
    /// Acquires the project lock with [`DEFAULT_STALE_AFTER`].
    ///
    /// The project root must exist; the `.agentundo` directory is created on
    /// demand.
    pub fn acquire(project_root: &Path) -> StorageResult<Self> {
        Self::acquire_with_stale_timeout(project_root, DEFAULT_STALE_AFTER)
    }

    /// Acquires the project lock, allowing a stale lock older than
    /// `stale_after` to be taken over.
    ///
    /// Returns [`StorageError::Conflict`] while another live process (or
    /// another thread of this process) holds the lock, and
    /// [`StorageError::NotFound`] when the project root does not exist.
    pub fn acquire_with_stale_timeout(
        project_root: &Path,
        stale_after: Duration,
    ) -> StorageResult<Self> {
        let root = canonical_project_root(project_root)?;
        let lock_dir = root.join(LOCK_DIR_NAME);
        fs::create_dir_all(&lock_dir)
            .map_err(|source| StorageError::io("create project lock directory", source))?;

        let path = lock_dir.join(LOCK_FILE_NAME);
        let token = new_token();

        for _ in 0..MAX_ATTEMPTS {
            match try_create(&path, &token) {
                Ok(()) => return Ok(Self { path, token }),
                Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {}
                Err(source) => {
                    return Err(StorageError::io("create project lock file", source));
                }
            }

            match read_lock_state(&path)? {
                LockState::Held(holder) if !holder.is_stale(stale_after) => {
                    return Err(active_lock_error(&path, &holder));
                }
                LockState::Held(holder) => {
                    // The owner is gone and the lock is old: take it over. The
                    // token is re-checked so a lock refreshed by a new owner in
                    // the meantime is never removed.
                    remove_if_token_matches(&path, &holder.token)?;
                }
                LockState::Malformed => {
                    let age = file_age(&path)?;
                    if age < stale_after {
                        return Err(StorageError::Conflict {
                            message: format!(
                                "project lock {} is held by an unidentified process",
                                path.display()
                            ),
                        });
                    }
                    remove_if_token_matches(&path, "")?;
                }
                LockState::Missing => {}
            }
        }

        Err(StorageError::Conflict {
            message: format!(
                "could not acquire project lock {} after {MAX_ATTEMPTS} attempts",
                path.display()
            ),
        })
    }

    /// Returns the lock file path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        // Only the owner removes the file; a lock that was taken over must
        // survive so the new owner keeps its exclusivity.
        if let Ok(LockState::Held(holder)) = read_lock_state(&self.path) {
            if holder.token == self.token {
                let _ = fs::remove_file(&self.path);
            }
        }
    }
}

/// Metadata stored inside the lock file.
#[derive(Debug)]
struct LockHolder {
    pid: u32,
    created_at_ms: u64,
    token: String,
}

impl LockHolder {
    /// Returns whether the lock may be taken over.
    ///
    /// Both conditions must hold: the lock file is older than the timeout, and
    /// its owning process is no longer alive. When liveness cannot be checked
    /// the lock is treated as live, because stealing a live lock is worse than
    /// reporting a conflict.
    fn is_stale(&self, stale_after: Duration) -> bool {
        let age = now_ms().saturating_sub(self.created_at_ms);
        age >= duration_millis(stale_after) && !process_is_alive(self.pid)
    }
}

/// State of the lock file on disk.
#[derive(Debug)]
enum LockState {
    /// No lock file exists.
    Missing,
    /// The file exists but its content could not be parsed.
    Malformed,
    /// The file describes a lock owner.
    Held(LockHolder),
}

fn try_create(path: &Path, token: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;

    let content = format!(
        "pid={}\ncreated_at_ms={}\ntoken={}\n",
        std::process::id(),
        now_ms(),
        token
    );

    if let Err(source) = file
        .write_all(content.as_bytes())
        .and_then(|()| file.sync_all())
    {
        // A lock file without content would look malformed to other processes;
        // dropping the partial file keeps the failure recoverable.
        let _ = fs::remove_file(path);
        return Err(source);
    }
    Ok(())
}

fn read_lock_state(path: &Path) -> StorageResult<LockState> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(LockState::Missing),
        Err(source) => return Err(StorageError::io("read project lock file", source)),
    };

    Ok(parse_lock_file(&content).map_or(LockState::Malformed, LockState::Held))
}

fn parse_lock_file(content: &str) -> Option<LockHolder> {
    let mut pid = None;
    let mut created_at_ms = None;
    let mut token = None;

    for line in content.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "pid" => pid = value.parse::<u32>().ok(),
            "created_at_ms" => created_at_ms = value.parse::<u64>().ok(),
            "token" => token = Some(value.to_string()),
            _ => {}
        }
    }

    Some(LockHolder {
        pid: pid?,
        created_at_ms: created_at_ms?,
        token: token?,
    })
}

/// Removes the lock file when it still belongs to `token`.
///
/// An empty token removes a malformed file unconditionally, which is only
/// reached after the file has been old for the whole stale timeout.
fn remove_if_token_matches(path: &Path, token: &str) -> StorageResult<()> {
    match read_lock_state(path)? {
        LockState::Held(holder) if holder.token != token => Ok(()),
        LockState::Missing => Ok(()),
        LockState::Held(_) | LockState::Malformed => {
            match fs::remove_file(path) {
                Ok(()) => Ok(()),
                // Another process won the takeover race; the caller retries.
                Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(source) => Err(StorageError::io("remove stale project lock", source)),
            }
        }
    }
}

fn active_lock_error(path: &Path, holder: &LockHolder) -> StorageError {
    let age_seconds = now_ms().saturating_sub(holder.created_at_ms) / 1_000;
    StorageError::Conflict {
        message: format!(
            "project lock {} is held by process {} (started {}s ago)",
            path.display(),
            holder.pid,
            age_seconds
        ),
    }
}

fn canonical_project_root(project_root: &Path) -> StorageResult<PathBuf> {
    let canonical = fs::canonicalize(project_root).map_err(|source| match source.kind() {
        io::ErrorKind::NotFound => StorageError::NotFound {
            entity: "project root",
            id: project_root.display().to_string(),
        },
        _ => StorageError::io("resolve project root for locking", source),
    })?;

    let metadata = fs::metadata(&canonical)
        .map_err(|source| StorageError::io("inspect project root for locking", source))?;
    if !metadata.is_dir() {
        return Err(StorageError::InvalidPath {
            path: project_root.to_path_buf(),
            reason: "project root is not a directory",
        });
    }

    Ok(canonical)
}

fn file_age(path: &Path) -> StorageResult<Duration> {
    let modified = fs::metadata(path)
        .map_err(|source| StorageError::io("inspect project lock file", source))?
        .modified()
        .map_err(|source| StorageError::io("read project lock timestamp", source))?;

    Ok(SystemTime::now()
        .duration_since(modified)
        .unwrap_or(Duration::ZERO))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn duration_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// A token unique to this acquisition within this process.
fn new_token() -> String {
    let counter = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}-{counter}", std::process::id())
}

/// Returns whether `pid` is a live process.
///
/// `kill -0` performs the permission and existence check without sending a
/// signal, so this stays dependency-free. Any uncertainty (spawn failure, or a
/// platform without a pid probe) is reported as alive so a live lock is never
/// stolen.
#[cfg(unix)]
fn process_is_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    match std::process::Command::new("kill")
        .arg("-0")
        .arg(pid.to_string())
        .output()
    {
        Ok(output) => output.status.success(),
        // If the probe itself fails we cannot prove the owner is dead.
        Err(_) => true,
    }
}

#[cfg(not(unix))]
fn process_is_alive(_pid: u32) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    use std::thread;

    fn project_root() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        fs::create_dir_all(&root).expect("project root");
        (temp, root)
    }

    fn lock_path(root: &Path) -> PathBuf {
        // `acquire` canonicalizes the root, so the expectation must too.
        let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        root.join(LOCK_DIR_NAME).join(LOCK_FILE_NAME)
    }

    /// Writes a lock file as if another process created it.
    fn write_lock_file(root: &Path, pid: u32, created_at_ms: u64, token: &str) {
        let path = lock_path(root);
        fs::create_dir_all(path.parent().expect("lock dir")).expect("create lock dir");
        fs::write(
            &path,
            format!("pid={pid}\ncreated_at_ms={created_at_ms}\ntoken={token}\n"),
        )
        .expect("write lock file");
    }

    #[test]
    fn acquire_creates_the_lock_file_and_release_removes_it() {
        let (_temp, root) = project_root();
        {
            let lock = ProjectLock::acquire(&root).expect("acquires");
            assert_eq!(lock.path(), lock_path(&root));
            assert!(lock_path(&root).is_file());

            let content = fs::read_to_string(lock_path(&root)).expect("read lock");
            assert!(content.contains(&format!("pid={}", std::process::id())));
        }
        assert!(!lock_path(&root).exists(), "drop must release the lock");

        let _reacquired = ProjectLock::acquire(&root).expect("can acquire again after release");
    }

    #[test]
    fn a_second_acquisition_fails_while_held() {
        let (_temp, root) = project_root();
        let _held = ProjectLock::acquire(&root).expect("acquires");

        let error = ProjectLock::acquire(&root).expect_err("second acquisition conflicts");
        assert!(matches!(error, StorageError::Conflict { .. }));
        assert!(error.to_string().contains("project lock"));
    }

    #[test]
    fn a_stale_lock_from_a_dead_process_is_taken_over() {
        let (_temp, root) = project_root();
        // pid 999_999 is above the kernel pid limit on macOS and Linux.
        write_lock_file(&root, 999_999, now_ms() - 60_000, "stale-owner");

        let lock = ProjectLock::acquire_with_stale_timeout(&root, Duration::from_secs(30))
            .expect("takes over the stale lock");
        assert!(lock.path().is_file());

        let content = fs::read_to_string(lock.path()).expect("read lock");
        assert!(!content.contains("stale-owner"));
    }

    #[test]
    fn a_recent_lock_from_a_dead_process_is_not_taken_over() {
        let (_temp, root) = project_root();
        write_lock_file(&root, 999_999, now_ms(), "fresh-owner");

        let error = ProjectLock::acquire_with_stale_timeout(&root, Duration::from_secs(600))
            .expect_err("fresh lock is respected");
        assert!(matches!(error, StorageError::Conflict { .. }));
        assert!(fs::read_to_string(lock_path(&root))
            .expect("lock kept")
            .contains("fresh-owner"));
    }

    #[test]
    fn an_old_lock_owned_by_a_live_process_is_not_taken_over() {
        let (_temp, root) = project_root();
        // The current process is alive, so age alone must not allow takeover.
        write_lock_file(
            &root,
            std::process::id(),
            now_ms() - 3_600_000,
            "live-owner",
        );

        let error = ProjectLock::acquire_with_stale_timeout(&root, Duration::from_secs(1))
            .expect_err("live owner keeps the lock");
        assert!(matches!(error, StorageError::Conflict { .. }));
        assert!(fs::read_to_string(lock_path(&root))
            .expect("lock kept")
            .contains("live-owner"));
    }

    #[test]
    fn concurrent_threads_cannot_both_acquire() {
        let (_temp, root) = project_root();
        let root = Arc::new(root);
        let barrier = Arc::new(Barrier::new(8));

        let handles: Vec<_> = (0..8)
            .map(|_| {
                let root = Arc::clone(&root);
                let barrier = Arc::clone(&barrier);
                thread::spawn(move || {
                    barrier.wait();
                    ProjectLock::acquire(&root)
                })
            })
            .collect();

        // The successful lock is moved into this vector, so it stays held until
        // after every thread reported its result.
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("thread joins"))
            .collect();

        assert_eq!(
            results.iter().filter(|result| result.is_ok()).count(),
            1,
            "exactly one thread may own the lock"
        );
        assert!(results
            .iter()
            .filter_map(|result| result.as_ref().err())
            .all(|error| matches!(error, StorageError::Conflict { .. })));
    }

    #[test]
    fn drop_does_not_remove_a_lock_owned_by_another_process() {
        let (_temp, root) = project_root();
        write_lock_file(&root, std::process::id(), now_ms(), "other-owner");

        // Simulate a lock handle whose lock file was taken over meanwhile.
        let lock = ProjectLock {
            path: lock_path(&root),
            token: "my-token".to_string(),
        };
        drop(lock);

        assert!(
            lock_path(&root).is_file(),
            "a foreign lock must survive the drop"
        );
        assert!(fs::read_to_string(lock_path(&root))
            .expect("lock kept")
            .contains("other-owner"));
    }

    #[test]
    fn malformed_lock_files_are_tolerated_when_old_enough() {
        let (_temp, root) = project_root();
        let path = lock_path(&root);
        fs::create_dir_all(path.parent().expect("lock dir")).expect("create lock dir");
        fs::write(&path, b"not a lock file").expect("write");

        // A fresh malformed file cannot be attributed, so it is respected.
        let error = ProjectLock::acquire_with_stale_timeout(&root, Duration::from_secs(600))
            .expect_err("fresh malformed lock is respected");
        assert!(matches!(error, StorageError::Conflict { .. }));

        // With a zero timeout the file is old enough to be discarded.
        let _replaced = ProjectLock::acquire_with_stale_timeout(&root, Duration::ZERO)
            .expect("old malformed lock is replaced");
    }

    #[test]
    fn different_projects_have_independent_locks() {
        let temp = tempfile::tempdir().expect("temp dir");
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        fs::create_dir_all(&first).expect("first root");
        fs::create_dir_all(&second).expect("second root");

        let _first_lock = ProjectLock::acquire(&first).expect("locks first");
        let _second_lock = ProjectLock::acquire(&second).expect("locks second independently");
    }

    #[test]
    fn missing_project_roots_are_reported() {
        let temp = tempfile::tempdir().expect("temp dir");
        let error = ProjectLock::acquire(&temp.path().join("missing"))
            .expect_err("missing root must be rejected");
        assert!(matches!(error, StorageError::NotFound { .. }));
    }
}
