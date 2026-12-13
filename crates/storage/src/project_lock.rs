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
//! token.
//!
//! # Stale lock recovery
//!
//! A lock is taken over in exactly two cases:
//!
//! 1. Its owning pid is *provably dead*, regardless of the lock age. This is
//!    the common crash case and must not cost a user ten minutes of waiting.
//! 2. Its age exceeds the configured stale timeout and its owner liveness is
//!    *unknown* (non-Unix platforms, a failed `kill` probe, or an inconclusive
//!    probe result). This is the conservative fallback.
//!
//! A live owner, and an owner whose liveness cannot be established, is never
//! preempted early. A malformed lock file cannot be attributed to any process,
//! so it is only discarded once it is older than the stale timeout; that age
//! gate protects against a concurrent writer whose file is still being written.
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
                    // The owner is provably dead, or the lock is old enough and
                    // its owner cannot be probed: take it over. The token is
                    // re-checked so a lock refreshed by a new owner in the
                    // meantime is never removed.
                    remove_if_token_matches(&path, &holder.token)?;
                }
                LockState::Malformed => {
                    // Content that cannot be attributed to a process is never
                    // stolen while it is fresh: it may be a file that a
                    // concurrent owner is still writing.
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
    /// A provably dead owner makes the lock stale immediately: waiting for the
    /// age timeout after a crash would block the next recovery for up to
    /// [`DEFAULT_STALE_AFTER`] without protecting anything. The age rule is
    /// kept only as the fallback for owners whose liveness cannot be
    /// determined, because stealing a live lock is worse than reporting a
    /// conflict.
    fn is_stale(&self, stale_after: Duration) -> bool {
        is_stale_after(self.liveness(), self.age(), stale_after)
    }

    /// Liveness of the recorded owner, as probed by [`process_liveness`].
    fn liveness(&self) -> Liveness {
        process_liveness(self.pid)
    }

    /// Age of the lock according to its `created_at_ms` stamp.
    fn age(&self) -> Duration {
        Duration::from_millis(now_ms().saturating_sub(self.created_at_ms))
    }
}

/// Single stale rule shared by [`ProjectLock::acquire_with_stale_timeout`] and
/// [`inspect`].
///
/// Keeping the classification and the age fallback in one function is what makes
/// the status report trustworthy: `inspect` can never claim a lock is stale when
/// `acquire` would refuse to take it over.
fn is_stale_after(liveness: Liveness, age: Duration, stale_after: Duration) -> bool {
    match liveness {
        Liveness::Dead => true,
        Liveness::Alive => false,
        Liveness::Unknown => age >= stale_after,
    }
}

/// Result of probing whether a pid is still running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Liveness {
    /// The process exists and the probe proved it.
    Alive,
    /// The process provably does not exist.
    Dead,
    /// The probe could not decide; callers must treat this as alive.
    Unknown,
}

/// Liveness of a lock owner, as reported to callers.
///
/// This mirrors the internal [`Liveness`] probe result so diagnostics can show
/// whether a recorded lock is provably abandoned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockLiveness {
    /// The owning process exists.
    Alive,
    /// The owning process provably no longer exists.
    Dead,
    /// The probe could not decide (non-Unix, a failed probe or an inconclusive
    /// `kill` result).
    Unknown,
}

impl From<Liveness> for LockLiveness {
    fn from(liveness: Liveness) -> Self {
        match liveness {
            Liveness::Alive => Self::Alive,
            Liveness::Dead => Self::Dead,
            Liveness::Unknown => Self::Unknown,
        }
    }
}

/// Describes the process that currently holds a project lock.
///
/// Produced by [`inspect`] for diagnostics such as `agentundo changes status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockHolderInfo {
    /// Pid recorded by the lock owner.
    pub pid: u32,
    /// Owner-provided creation timestamp in Unix milliseconds.
    pub created_at_ms: u64,
    /// Age derived from `created_at_ms`.
    pub age: Duration,
    /// Whether the recorded pid is this very process.
    ///
    /// Pid equality is a heuristic: after a pivot or a pid wrap-around an
    /// unrelated process could share the pid. It is only used for reporting,
    /// never to grant or deny ownership.
    pub owns_lock_by_this_process: bool,
    /// Liveness of the recorded owner.
    pub liveness: LockLiveness,
    /// Whether [`ProjectLock::acquire`] would take this lock over.
    ///
    /// Computed with the same rule `acquire` uses, including
    /// [`DEFAULT_STALE_AFTER`] as the age fallback for [`LockLiveness::Unknown`]
    /// owners, so reporting and takeover can never disagree.
    pub stale: bool,
}

/// Inspects the project lock without acquiring or modifying it.
///
/// Returns `None` when no lock file exists, the parsed holder when one exists,
/// and [`StorageError::Corrupted`] when the file content is not a valid lock
/// record: an unparseable lock cannot be attributed to any process and is
/// therefore reported instead of being guessed at. I/O failures while reading
/// the file are reported as [`StorageError::Io`].
///
/// The returned [`LockHolderInfo`] carries the probed [`LockLiveness`] and the
/// `stale` decision computed with the same rule
/// [`ProjectLock::acquire_with_stale_timeout`] applies, using
/// [`DEFAULT_STALE_AFTER`] as the age fallback for an owner that cannot be
/// probed. Diagnostics can therefore say "this lock will be taken over" without
/// guessing.
///
/// The project root does not have to exist; a missing lock file is simply
/// absent.
pub fn inspect(project_root: &Path) -> StorageResult<Option<LockHolderInfo>> {
    let path = project_root.join(LOCK_DIR_NAME).join(LOCK_FILE_NAME);
    match read_lock_state(&path)? {
        LockState::Missing => Ok(None),
        LockState::Malformed => Err(StorageError::Corrupted {
            message: format!(
                "project lock {} exists but its content is not a valid lock record",
                path.display()
            ),
        }),
        LockState::Held(holder) => {
            let liveness = holder.liveness();
            let age = holder.age();
            Ok(Some(LockHolderInfo {
                pid: holder.pid,
                created_at_ms: holder.created_at_ms,
                age,
                owns_lock_by_this_process: holder.pid == std::process::id(),
                liveness: liveness.into(),
                stale: is_stale_after(liveness, age, DEFAULT_STALE_AFTER),
            }))
        }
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

/// A token unique to this acquisition within this process.
fn new_token() -> String {
    let counter = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}-{counter}", std::process::id())
}

/// Probes whether `pid` is running.
///
/// `kill -0` neither creates nor sends a signal; it only performs the existence
/// and permission check, which keeps the probe dependency-free. The observed
/// exit-code semantics (macOS `/bin/kill`, Linux `procps kill`, verified by
/// experiment) are:
///
/// | exit | stderr                        | meaning                          |
/// |------|-------------------------------|----------------------------------|
/// | 0    | -                             | process exists, may be signalled |
/// | 1    | `... No such process`         | ESRCH: process does not exist    |
/// | 1    | `... Operation not permitted` | EPERM: process exists, foreign   |
/// | 2    | usage message                 | handler misuse                   |
/// | other| -                             | unexpected                       |
///
/// Only an explicit "no such process" counts as dead. Every other outcome -
/// EPERM first of all - means the process may well be alive, so a foreign lock
/// is never stolen on an uncertain probe. `LC_ALL=C` is forced so the message
/// stays parseable whatever the user's locale is; if the message is still not
/// understood the result is [`Liveness::Unknown`], which is treated as alive.
#[cfg(unix)]
fn process_liveness(pid: u32) -> Liveness {
    if pid == std::process::id() {
        return Liveness::Alive;
    }
    match std::process::Command::new("kill")
        .env("LC_ALL", "C")
        .arg("-0")
        .arg(pid.to_string())
        .output()
    {
        Ok(output) => classify_kill_output(output.status.code(), &output.stderr),
        // If the probe itself cannot run we have not proven anything.
        Err(_) => Liveness::Unknown,
    }
}

#[cfg(not(unix))]
fn process_liveness(pid: u32) -> Liveness {
    // A process can always prove that it is itself running. Windows has no
    // dependency-free probe for a foreign pid, so those stay unknown and the age
    // fallback decides.
    if pid == std::process::id() {
        Liveness::Alive
    } else {
        Liveness::Unknown
    }
}

/// Maps the exit code and stderr of `kill -0` onto [`Liveness`].
#[cfg_attr(not(unix), allow(dead_code))]
fn classify_kill_output(exit_code: Option<i32>, stderr: &[u8]) -> Liveness {
    let stderr = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    match exit_code {
        Some(0) => Liveness::Alive,
        // EPERM also exits 1, so the exit code alone is not enough.
        Some(1) if stderr.contains("no such process") => Liveness::Dead,
        _ => Liveness::Unknown,
    }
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

    #[cfg(unix)]
    #[test]
    fn a_recent_lock_from_a_dead_process_is_taken_over_immediately() {
        let (_temp, root) = project_root();
        // A crashed owner must not block the next recovery for the whole stale
        // timeout; age 0 with a provably dead pid is taken over at once.
        write_lock_file(&root, 999_999, now_ms(), "dead-owner");

        let lock = ProjectLock::acquire_with_stale_timeout(&root, Duration::from_secs(600))
            .expect("immediately takes over the lock of a dead process");
        assert!(lock.path().is_file());
        assert!(!fs::read_to_string(lock.path())
            .expect("read lock")
            .contains("dead-owner"));
    }

    #[test]
    fn kill_output_is_classified_conservatively() {
        // Verified semantics: 0 = alive, 1 + "No such process" = dead, EPERM
        // (also exit 1) and anything unexpected = unknown, never "dead".
        assert_eq!(classify_kill_output(Some(0), b""), Liveness::Alive);
        assert_eq!(
            classify_kill_output(Some(1), b"kill: 999999: No such process\n"),
            Liveness::Dead
        );
        assert_eq!(
            classify_kill_output(Some(1), b"kill: 1: Operation not permitted\n"),
            Liveness::Unknown
        );
        assert_eq!(classify_kill_output(Some(1), b""), Liveness::Unknown);
        assert_eq!(classify_kill_output(Some(2), b"usage\n"), Liveness::Unknown);
        assert_eq!(classify_kill_output(None, b""), Liveness::Unknown);
    }

    #[cfg(unix)]
    #[test]
    fn the_liveness_probe_reports_the_running_process_as_alive() {
        assert_eq!(process_liveness(std::process::id()), Liveness::Alive);
    }

    #[test]
    fn inspect_reports_nothing_without_a_lock_file() {
        let (_temp, root) = project_root();
        assert!(inspect(&root).expect("inspects").is_none());
    }

    #[test]
    fn inspect_reports_the_lock_holder() {
        let (_temp, root) = project_root();
        let created_at_ms = now_ms().saturating_sub(5_000);
        write_lock_file(&root, 999_999, created_at_ms, "some-owner");

        let holder = inspect(&root)
            .expect("inspects")
            .expect("lock file is reported");
        assert_eq!(holder.pid, 999_999);
        assert_eq!(holder.created_at_ms, created_at_ms);
        assert!(holder.age >= Duration::from_secs(5));
        assert!(!holder.owns_lock_by_this_process);

        // A lock owned by this process is reported as such.
        let (_temp, root) = project_root();
        write_lock_file(&root, std::process::id(), now_ms(), "own-owner");
        let holder = inspect(&root)
            .expect("inspects")
            .expect("lock file is reported");
        assert!(holder.owns_lock_by_this_process);

        // The real acquire path is visible through inspect as well.
        let lock = ProjectLock::acquire(&root).expect_err("this pid already holds it");
        assert!(matches!(lock, StorageError::Conflict { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn inspect_reports_a_dead_owner_as_stale() {
        let (_temp, root) = project_root();
        // A freshly written lock whose owner is provably gone is stale at age 0:
        // the takeover must not wait for the stale timeout.
        write_lock_file(&root, 999_999, now_ms(), "dead-owner");

        let holder = inspect(&root)
            .expect("inspects")
            .expect("lock file is reported");
        assert_eq!(holder.liveness, LockLiveness::Dead);
        assert!(holder.stale, "a dead owner is stale regardless of age");
        assert!(holder.age < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn inspect_reports_a_live_owner_as_not_stale() {
        let (_temp, root) = project_root();
        write_lock_file(&root, std::process::id(), now_ms(), "live-owner");

        let holder = inspect(&root)
            .expect("inspects")
            .expect("lock file is reported");
        assert_eq!(holder.liveness, LockLiveness::Alive);
        assert!(!holder.stale, "a live owner is never stale");
        assert!(holder.owns_lock_by_this_process);
    }

    #[test]
    fn unknown_liveness_is_stale_only_after_the_timeout() {
        // The age fallback is the only case where time decides, and it is shared
        // with `acquire`, so `inspect` and takeover cannot disagree.
        assert!(!is_stale_after(
            Liveness::Unknown,
            Duration::from_secs(9),
            Duration::from_secs(10)
        ));
        assert!(is_stale_after(
            Liveness::Unknown,
            Duration::from_secs(10),
            Duration::from_secs(10)
        ));
        assert!(is_stale_after(
            Liveness::Unknown,
            Duration::from_secs(0),
            Duration::ZERO
        ));
        // Dead owners are stale immediately, live owners never.
        assert!(is_stale_after(
            Liveness::Dead,
            Duration::ZERO,
            Duration::from_secs(600)
        ));
        assert!(!is_stale_after(
            Liveness::Alive,
            Duration::from_secs(3_600),
            Duration::from_secs(1)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn inspect_stale_agrees_with_takeover() {
        let (_temp, root) = project_root();
        // `inspect` must predict exactly what `acquire` does for a dead owner.
        write_lock_file(&root, 999_999, now_ms(), "dead-owner");
        let holder = inspect(&root)
            .expect("inspects")
            .expect("lock file is reported");
        assert!(holder.stale);

        let lock = ProjectLock::acquire(&root).expect("takes over the stale lock");
        assert!(lock.path().is_file());
    }

    #[test]
    fn inspect_reports_a_malformed_lock_instead_of_guessing() {
        let (_temp, root) = project_root();
        let path = lock_path(&root);
        fs::create_dir_all(path.parent().expect("lock dir")).expect("create lock dir");
        fs::write(&path, b"pid=999999\ncreated_at_ms=").expect("write");

        let error = inspect(&root).expect_err("malformed content is reported");
        assert!(matches!(error, StorageError::Corrupted { .. }), "{error:?}");
        assert!(
            error.to_string().contains("not a valid lock record"),
            "{error}"
        );
    }

    #[cfg(unix)]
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

    /// Windows has no cheap, dependency-free liveness probe, so an old lock
    /// whose owner cannot be proven dead is taken over after the stale timeout.
    /// That is the documented fallback: the alternative would be to block
    /// recovery forever after a crash.
    #[cfg(not(unix))]
    #[test]
    fn an_old_lock_with_unknown_liveness_is_taken_over_after_the_timeout() {
        let (_temp, root) = project_root();
        // The owner must be a foreign pid: Windows can prove the current
        // process is alive, while every foreign pid stays unknown and is
        // resolved by the age fallback.
        write_lock_file(&root, u32::MAX, now_ms() - 3_600_000, "unknown-owner");

        let lock = ProjectLock::acquire_with_stale_timeout(&root, Duration::from_secs(1))
            .expect("takes over after the timeout");
        assert!(!fs::read_to_string(lock.path())
            .expect("read lock")
            .contains("unknown-owner"));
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

        // A fresh malformed file cannot be attributed to a process, so the
        // first attempt respects it; inspect reports it as corrupted.
        let error = ProjectLock::acquire_with_stale_timeout(&root, Duration::from_secs(600))
            .expect_err("fresh malformed lock is respected");
        assert!(matches!(error, StorageError::Conflict { .. }));
        assert_eq!(
            fs::read_to_string(&path).expect("lock kept"),
            "not a lock file"
        );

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
