// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: recovery_e2e.rs
// Author: Ahmet Kiremitci
// Description: Command-boundary end-to-end recovery tests over a real filesystem and database

//! End-to-end regression tests of the recovery command family.
//!
//! Every test drives the public [`agentundo_cli::execute_in`] entry point with a
//! parsed command line, a real temporary data directory (real SQLite database)
//! and a real temporary project directory, exactly like an operator invoking the
//! binary. Assertions are made on the observable results only: file bytes,
//! permission bits, journal/history output and command success or failure.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use agentundo_cli::{execute_in, Cli, CliResult};
use agentundo_core::{
    ChangeSet, FileChange, FileState, ProjectRepository, SnapshotStore, Timestamp,
};
use agentundo_recovery::{ApplyOptions, ApplyResult, RecoveryEngine, Selection};
use agentundo_storage::{
    DataPaths, NewFileAction, NewRecoveryOperation, RecoveryFileActionKind, RecoveryOperationKind,
    RecoveryOperationStatus, Storage,
};
use clap::Parser;

/// A temporary data directory plus a temporary project registered with it.
struct Workspace {
    _temp: tempfile::TempDir,
    data_dir: PathBuf,
    project: PathBuf,
}

impl Workspace {
    /// Creates both directories and registers the project through `init`.
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("temp dir");
        let data_dir = temp.path().join("data");
        let project = temp.path().join("project");
        fs::create_dir_all(&project).expect("creates project directory");

        let workspace = Self {
            _temp: temp,
            data_dir,
            project,
        };
        let project_argument = workspace.project_string();
        let registered = workspace.run_ok(&["init", "--path", &project_argument]);
        assert!(registered.contains("Registered project."), "{registered}");
        workspace
    }

    fn project_string(&self) -> String {
        self.project
            .to_str()
            .expect("temporary path is valid UTF-8")
            .to_string()
    }

    /// Parses `agentundo --data-dir <DIR> <args...>` and executes it in the project.
    fn run(&self, args: &[&str]) -> CliResult<String> {
        let mut argv: Vec<OsString> = vec![
            OsString::from("agentundo"),
            OsString::from("--data-dir"),
            self.data_dir.clone().into_os_string(),
        ];
        argv.extend(args.iter().map(OsString::from));
        let cli = Cli::try_parse_from(argv).expect("command line parses");
        execute_in(&cli, &self.project)
    }

    fn run_ok(&self, args: &[&str]) -> String {
        self.run(args)
            .unwrap_or_else(|error| panic!("command {args:?} failed: {error}"))
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.project.join(relative);
        fs::create_dir_all(path.parent().expect("path has a parent")).expect("creates parent");
        fs::write(path, contents).expect("writes file");
    }

    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.project.join(relative)).expect("reads file")
    }

    #[cfg(unix)]
    fn chmod(&self, relative: &str, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            self.project.join(relative),
            fs::Permissions::from_mode(mode),
        )
        .expect("sets permissions");
    }

    #[cfg(unix)]
    fn mode(&self, relative: &str) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(self.project.join(relative))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o7777
    }

    fn history(&self) -> String {
        self.run_ok(&["changes", "history"])
    }

    fn status(&self) -> String {
        self.run_ok(&["changes", "status"])
    }

    /// Opens the real SQLite database the same way a second process would.
    fn storage(&self) -> Storage {
        let paths = DataPaths::from_root(self.data_dir.clone()).expect("valid data paths");
        Storage::open(paths).expect("opens storage")
    }
}

/// Collects every leftover atomic-write temporary file below `directory`.
fn atomic_temp_files(directory: &Path, found: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(".agentundo-tmp-")
        {
            found.push(path.clone());
        }
        if path.is_dir() {
            atomic_temp_files(&path, found);
        }
    }
}

fn assert_no_atomic_temp_files(workspace: &Workspace) {
    let mut found = Vec::new();
    atomic_temp_files(&workspace.project, &mut found);
    assert!(found.is_empty(), "temporary files left behind: {found:?}");
}

#[test]
fn undo_and_redo_round_trip_restores_exact_bytes_and_recorded_modes() {
    let workspace = Workspace::new();
    workspace.write("secret.env", "SECRET=v1\n");
    workspace.write("bin/run.sh", "#!/bin/sh\necho v1\n");
    workspace.write("notes/todo.txt", "todo v1\n");

    #[cfg(unix)]
    {
        workspace.chmod("secret.env", 0o600);
        workspace.chmod("bin/run.sh", 0o755);
        // A directory mode is not part of a file state and must survive a restore.
        workspace.chmod("notes", 0o750);
    }
    #[cfg(unix)]
    let notes_directory_mode = workspace.mode("notes");

    let recorded = workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "secret.env",
        "--file",
        "bin/run.sh",
        "--file",
        "notes/todo.txt",
    ]);
    assert!(recorded.contains("3 created"), "{recorded}");

    workspace.write("secret.env", "SECRET=v2\n");
    workspace.write("bin/run.sh", "#!/bin/sh\necho v2\n");
    workspace.write("notes/todo.txt", "todo v2\n");
    let modified = workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "secret.env",
        "--file",
        "bin/run.sh",
        "--file",
        "notes/todo.txt",
    ]);
    assert!(modified.contains("3 modified"), "{modified}");

    // Widen the permissions outside AgentUndo after recording: the undo has to
    // bring back the recorded bits, not merely keep the current ones.
    #[cfg(unix)]
    {
        workspace.chmod("secret.env", 0o644);
        workspace.chmod("bin/run.sh", 0o700);
    }

    let undone = workspace.run_ok(&["changes", "undo", "--yes"]);
    assert!(undone.contains("result: applied"), "{undone}");
    assert!(undone.contains("operation:"), "{undone}");
    assert_eq!(workspace.read("secret.env"), "SECRET=v1\n");
    assert_eq!(workspace.read("bin/run.sh"), "#!/bin/sh\necho v1\n");
    assert_eq!(workspace.read("notes/todo.txt"), "todo v1\n");
    assert_no_atomic_temp_files(&workspace);

    #[cfg(unix)]
    {
        assert_eq!(workspace.mode("secret.env"), 0o600);
        assert_eq!(workspace.mode("bin/run.sh"), 0o755);
        assert_eq!(workspace.mode("notes"), notes_directory_mode);
    }

    let redone = workspace.run_ok(&["changes", "redo", "--yes"]);
    assert!(redone.contains("result: applied"), "{redone}");
    assert_eq!(workspace.read("secret.env"), "SECRET=v2\n");
    assert_eq!(workspace.read("bin/run.sh"), "#!/bin/sh\necho v2\n");
    assert_eq!(workspace.read("notes/todo.txt"), "todo v2\n");
    assert_no_atomic_temp_files(&workspace);

    #[cfg(unix)]
    {
        assert_eq!(workspace.mode("secret.env"), 0o600);
        assert_eq!(workspace.mode("bin/run.sh"), 0o755);
        assert_eq!(workspace.mode("notes"), notes_directory_mode);
    }
}

#[test]
fn undo_refuses_a_conflicted_file_and_journals_no_applied_operation() {
    let workspace = Workspace::new();
    workspace.write("src/a.rs", "v1\n");
    workspace.run_ok(&[
        "changes", "record", "--agent", "codex", "--file", "src/a.rs",
    ]);
    workspace.write("src/a.rs", "v2\n");
    workspace.run_ok(&[
        "changes", "record", "--agent", "codex", "--file", "src/a.rs",
    ]);

    // The file no longer matches the recorded state the undo starts from.
    workspace.write("src/a.rs", "edited outside agentundo\n");
    let error = workspace
        .run(&["changes", "undo", "--yes"])
        .expect_err("a kept conflict must fail the command");
    let message = error.to_string();
    assert!(
        message.contains("kept at their current content"),
        "{message}"
    );
    assert!(message.contains("src/a.rs"), "{message}");
    assert!(message.contains("--restore-anyway-path"), "{message}");
    assert_eq!(workspace.read("src/a.rs"), "edited outside agentundo\n");

    // No journal row was applied, so history and status both stay empty.
    let history = workspace.history();
    assert!(history.contains("No recovery operations"), "{history}");
    let status = workspace.status();
    assert!(status.contains("operations: 0 total"), "{status}");
    assert!(status.contains("applied      0"), "{status}");
}

#[test]
fn per_file_override_restores_only_the_conflicted_path_and_rejects_clean_paths() {
    let workspace = Workspace::new();
    for relative in ["src/a.rs", "src/b.rs", "src/clean.rs"] {
        workspace.write(relative, "v1\n");
    }
    workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "src/a.rs",
        "--file",
        "src/b.rs",
        "--file",
        "src/clean.rs",
    ]);
    for relative in ["src/a.rs", "src/b.rs", "src/clean.rs"] {
        workspace.write(relative, "v2\n");
    }
    workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "src/a.rs",
        "--file",
        "src/b.rs",
        "--file",
        "src/clean.rs",
    ]);
    workspace.write("src/a.rs", "edited a\n");
    workspace.write("src/b.rs", "edited b\n");

    // A path that is not conflicted can never be widened into an overwrite.
    let error = workspace
        .run(&[
            "changes",
            "undo",
            "--yes",
            "--restore-anyway-path",
            "src/clean.rs",
        ])
        .expect_err("a clean path cannot be overridden");
    let message = error.to_string();
    assert!(
        message.contains("not one of the plan's conflicted paths"),
        "{message}"
    );
    assert!(message.contains("src/a.rs"), "{message}");
    assert!(message.contains("src/b.rs"), "{message}");
    assert_eq!(workspace.read("src/a.rs"), "edited a\n");
    assert_eq!(workspace.read("src/b.rs"), "edited b\n");
    assert_eq!(workspace.read("src/clean.rs"), "v2\n");
    let history = workspace.history();
    assert!(history.contains("No recovery operations"), "{history}");

    // The per-file override restores only the named conflict; the other
    // conflicted file is kept at its current content.
    let error = workspace
        .run(&[
            "changes",
            "undo",
            "--yes",
            "--restore-anyway-path",
            "src/b.rs",
        ])
        .expect_err("the remaining conflict must still fail the command");
    let message = error.to_string();
    assert!(message.contains("result: applied"), "{message}");
    assert!(message.contains("safety snapshots"), "{message}");
    assert!(message.contains("src/a.rs"), "{message}");
    assert_eq!(workspace.read("src/a.rs"), "edited a\n");
    assert_eq!(workspace.read("src/b.rs"), "v1\n");
    assert_eq!(workspace.read("src/clean.rs"), "v1\n");

    let history = workspace.history();
    assert!(!history.contains("No recovery operations"), "{history}");
    assert!(history.contains("undo"), "{history}");
    assert!(history.contains("applied"), "{history}");
    assert_eq!(history.lines().count(), 2, "{history}");
    assert_no_atomic_temp_files(&workspace);
}

#[test]
fn undo_without_confirmation_and_dry_run_change_nothing() {
    let workspace = Workspace::new();
    workspace.write("secret.env", "SECRET=v1\n");
    #[cfg(unix)]
    workspace.chmod("secret.env", 0o600);
    workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "secret.env",
    ]);
    workspace.write("secret.env", "SECRET=v2\n");
    workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "secret.env",
    ]);

    let plan = workspace.run_ok(&["changes", "undo"]);
    assert!(plan.contains("restore secret.env"), "{plan}");
    assert!(plan.contains("Re-run with --yes"), "{plan}");
    #[cfg(unix)]
    assert!(plan.contains("[mode 0600]"), "{plan}");
    assert_eq!(workspace.read("secret.env"), "SECRET=v2\n");

    let dry_run = workspace.run_ok(&["changes", "undo", "--dry-run"]);
    assert!(dry_run.contains("Dry run"), "{dry_run}");
    assert!(dry_run.contains("restore secret.env"), "{dry_run}");
    assert_eq!(workspace.read("secret.env"), "SECRET=v2\n");

    // Neither review path wrote a file or a journal row.
    let history = workspace.history();
    assert!(history.contains("No recovery operations"), "{history}");
}

#[test]
fn the_plan_marks_a_legacy_record_as_having_no_recorded_mode() {
    let workspace = Workspace::new();
    workspace.write("config/.env", "SECRET=v2\n");

    // A legacy record stores no permission bits. There is no CLI path that
    // produces one any more, so it is written through the public storage API,
    // which is the same shape an old database row has.
    let storage = workspace.storage();
    let project = storage
        .projects()
        .find_by_root(&workspace.project)
        .expect("looks up the project")
        .expect("project is registered");
    let snapshots = storage.snapshots().expect("snapshots");
    let before = snapshots
        .store_bytes(b"SECRET=v1\n")
        .expect("stores before");
    let after = snapshots.store_bytes(b"SECRET=v2\n").expect("stores after");
    let now = Timestamp::now();
    let change = FileChange::modified(
        "config/.env",
        FileState::new(before.hash, before.size, false),
        FileState::new(after.hash, after.size, false),
    )
    .expect("builds the change");
    let changes = storage.changes();
    let session = changes
        .record_session(project.id, Some("legacy-agent"), None, now)
        .expect("records the session");
    let operation = changes
        .record_operation(session, "agent", "agent", None, now)
        .expect("records the operation");
    let change_set = ChangeSet::new(project.id, session, operation, now, vec![change])
        .expect("builds the change set");
    changes
        .record_change_set(&change_set)
        .expect("records the change set");
    drop(storage);

    let plan = workspace.run_ok(&["changes", "undo", "--dry-run"]);
    assert!(plan.contains("restore config/.env"), "{plan}");
    assert!(plan.contains("[mode legacy: not recorded]"), "{plan}");
    assert_eq!(workspace.read("config/.env"), "SECRET=v2\n");
}

#[test]
fn status_reports_and_reconciles_an_interrupted_operation() {
    let workspace = Workspace::new();
    workspace.write("src/a.rs", "alpha\n");

    // Leave a journaled operation in the `applying` state, which is exactly the
    // state a crash between journaling and finishing leaves behind.
    let storage = workspace.storage();
    let project = storage
        .projects()
        .find_by_root(&workspace.project)
        .expect("looks up the project")
        .expect("project is registered");
    let snapshot = storage
        .snapshots()
        .expect("snapshots")
        .store_bytes(b"alpha\n")
        .expect("stores the target content");
    let journal = storage.recovery_journal();
    let operation = journal
        .create_operation_with_actions(
            NewRecoveryOperation {
                project_id: project.id,
                kind: RecoveryOperationKind::Undo,
                scope_json: "{\"kind\":\"agent\",\"name\":\"codex\"}".to_string(),
                fingerprint: "e2e".to_string(),
                target_change_set_id: None,
                redo_of: None,
            },
            &[NewFileAction {
                path: "src/a.rs".to_string(),
                action: RecoveryFileActionKind::Restore,
                expected_current_hash: None,
                target_hash: Some(snapshot.hash),
            }],
        )
        .expect("creates the operation");
    journal
        .mark_status(operation, RecoveryOperationStatus::Applying, None)
        .expect("marks the operation applying");
    drop(storage);

    let before = workspace.status();
    assert!(before.contains("applying     1"), "{before}");

    let recovered = workspace.run_ok(&["changes", "status", "--recover"]);
    assert!(
        recovered.contains("reconciled 1 interrupted operation"),
        "{recovered}"
    );
    assert!(recovered.contains("applied      1"), "{recovered}");
    assert_eq!(workspace.read("src/a.rs"), "alpha\n");
}

/// Extracts the `  fingerprint: ...` value of a rendered plan.
///
/// The value is always taken from the command output instead of being
/// recomputed here, so the assertion follows the production encoder rather than
/// a copy of it.
fn plan_fingerprint(plan: &str) -> String {
    plan.lines()
        .find_map(|line| line.strip_prefix("  fingerprint: "))
        .unwrap_or_else(|| panic!("plan output has no fingerprint line: {plan}"))
        .trim()
        .to_string()
}

/// Returns a fingerprint that differs from `fingerprint` in its last character.
fn tampered_fingerprint(fingerprint: &str) -> String {
    let mut tampered = fingerprint.to_string();
    let last = tampered.pop().expect("a fingerprint is never empty");
    tampered.push(if last == '0' { '1' } else { '0' });
    tampered
}

/// The confirmation is bound to the reviewed plan, not to any value the caller
/// can invent.
///
/// There is deliberately no CLI flag that accepts a fingerprint: `changes undo`
/// and `changes redo` plan and confirm in one invocation, and
/// `crates/cli/src/changes.rs` hands the freshly planned fingerprint to
/// `ApplyOptions::expected_fingerprint` itself. A tampered fingerprint therefore
/// has no direct command line surface. What the CLI command drives is the
/// engine's plan/apply pair, so the binding is asserted there, using the plan
/// output the CLI itself prints as the reference value: the tampered value is
/// refused before any file write or journal row, and the value printed by the
/// command is accepted.
#[test]
fn a_tampered_plan_fingerprint_is_refused_before_any_file_or_journal_write() {
    let workspace = Workspace::new();
    workspace.write("src/a.rs", "v1\n");
    workspace.run_ok(&[
        "changes", "record", "--agent", "codex", "--file", "src/a.rs",
    ]);
    workspace.write("src/a.rs", "v2\n");
    workspace.run_ok(&[
        "changes", "record", "--agent", "codex", "--file", "src/a.rs",
    ]);

    // The reviewed plan: exactly what the command prints, including its
    // fingerprint. Nothing was applied yet.
    let reviewed = workspace.run_ok(&["changes", "undo"]);
    assert!(reviewed.contains("restore src/a.rs"), "{reviewed}");
    let printed = plan_fingerprint(&reviewed);
    assert!(printed.starts_with("sha256:"), "{printed}");

    // Rebuild the same plan through the engine the command drives and prove the
    // value the user sees is the value an apply is bound to (no hardcoded hash).
    let storage = workspace.storage();
    let project = storage
        .projects()
        .find_by_root(&workspace.project)
        .expect("looks up the project")
        .expect("project is registered");
    let latest = storage
        .changes()
        .latest_change_set_id(project.id)
        .expect("reads the newest change set")
        .expect("a change set is recorded");
    let latest = u64::try_from(latest.get()).expect("change set id fits in u64");
    let engine = RecoveryEngine::new(&storage).expect("builds the engine");
    let plan = engine
        .plan_undo(&Selection::ChangeSet { id: latest }, &workspace.project)
        .expect("plans the undo");
    assert_eq!(plan.fingerprint.as_string(), printed);

    // A tampered fingerprint is refused, and the refusal is an outcome the
    // command would turn into a non-zero exit with this readable message.
    let refused = engine
        .apply_undo(
            &plan,
            &workspace.project,
            ApplyOptions {
                expected_fingerprint: Some(tampered_fingerprint(&printed)),
                ..ApplyOptions::default()
            },
        )
        .expect("a fingerprint mismatch is reported as an outcome, not an error");
    assert_eq!(refused.result, ApplyResult::Conflict);
    assert!(
        refused
            .message
            .contains("plan changed since it was reviewed"),
        "{}",
        refused.message
    );
    assert!(refused.operation_id.is_none(), "{refused:?}");
    assert!(refused.file_results.is_empty(), "{refused:?}");

    // Reject before write: the file bytes are untouched and no journal row was
    // created, which the database and the `history` command both confirm.
    assert_eq!(
        fs::read(workspace.project.join("src/a.rs")).expect("reads the file"),
        b"v2\n"
    );
    assert_eq!(
        storage
            .recovery_journal()
            .list_recent_operations(project.id, 100)
            .expect("lists journal operations")
            .len(),
        0
    );
    let history = workspace.history();
    assert!(history.contains("No recovery operations"), "{history}");
    assert_no_atomic_temp_files(&workspace);

    // Positive control: the fingerprint printed by the command is accepted, so
    // the check is bound to the value rather than rejecting everything.
    let applied = engine
        .apply_undo(
            &plan,
            &workspace.project,
            ApplyOptions {
                expected_fingerprint: Some(printed),
                ..ApplyOptions::default()
            },
        )
        .expect("applies with the reviewed fingerprint");
    assert_eq!(applied.result, ApplyResult::Applied, "{applied:?}");
    assert!(applied.operation_id.is_some(), "{applied:?}");
    assert_eq!(workspace.read("src/a.rs"), "v1\n");
    drop(engine);
    drop(storage);

    let history = workspace.history();
    assert!(!history.contains("No recovery operations"), "{history}");
    assert!(history.contains("undo"), "{history}");
    assert!(history.contains("applied"), "{history}");
    assert_eq!(history.lines().count(), 2, "{history}");
    assert_no_atomic_temp_files(&workspace);
}

/// A delete row carries no permission marker: deleting a file has no mode to
/// restore, so no number may be displayed for it.
#[test]
fn the_plan_renders_a_delete_row_without_a_mode_marker() {
    let workspace = Workspace::new();
    workspace.write("bin/new.sh", "#!/bin/sh\necho v1\n");
    #[cfg(unix)]
    workspace.chmod("bin/new.sh", 0o755);
    workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "bin/new.sh",
    ]);

    let plan = workspace.run_ok(&["changes", "undo", "--dry-run"]);
    let row = plan
        .lines()
        .find(|line| line.trim_start().starts_with("delete "))
        .unwrap_or_else(|| panic!("plan has no delete row: {plan}"));
    assert!(row.contains("bin/new.sh"), "{plan}");
    assert!(
        !row.contains("[mode"),
        "a delete row must not render a mode marker: {row}"
    );
    assert_eq!(workspace.read("bin/new.sh"), "#!/bin/sh\necho v1\n");
}

/// An idempotent restore row carries no permission marker: the engine skips it
/// before writing the file or applying any bits, so no mode may be displayed.
#[cfg(unix)]
#[test]
fn the_plan_renders_an_idempotent_restore_row_without_a_mode_marker() {
    let workspace = Workspace::new();
    workspace.write("secret.env", "SECRET=v1\n");
    workspace.chmod("secret.env", 0o600);
    workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "secret.env",
    ]);
    workspace.write("secret.env", "SECRET=v2\n");
    workspace.chmod("secret.env", 0o600);
    workspace.run_ok(&[
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "secret.env",
    ]);

    // Put the content back at the undo target while the mode differs, so the
    // row is idempotent even though its recorded bits are not the current ones.
    workspace.write("secret.env", "SECRET=v1\n");
    workspace.chmod("secret.env", 0o644);

    let plan = workspace.run_ok(&["changes", "undo", "--dry-run"]);
    let row = plan
        .lines()
        .find(|line| line.trim_start().starts_with("restore "))
        .unwrap_or_else(|| panic!("plan has no restore row: {plan}"));
    assert!(row.contains("secret.env"), "{plan}");
    assert!(
        row.contains("[already at target]"),
        "the row must still say it is already at target: {row}"
    );
    assert!(
        !row.contains("[mode"),
        "an idempotent restore must not render a mode marker: {row}"
    );
    assert_eq!(workspace.read("secret.env"), "SECRET=v1\n");
}

#[test]
fn status_reports_a_foreign_stale_lock_file() {
    let workspace = Workspace::new();
    let lock_path = workspace
        .project
        .join(agentundo_storage::project_lock::LOCK_DIR_NAME)
        .join(agentundo_storage::project_lock::LOCK_FILE_NAME);
    fs::create_dir_all(lock_path.parent().expect("lock dir")).expect("creates the lock dir");
    let created_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock is after the epoch")
        .as_millis()
        .saturating_sub(42_000);
    fs::write(
        &lock_path,
        format!("pid=999999\ncreated_at_ms={created_at_ms}\ntoken=foreign\n"),
    )
    .expect("writes the lock file");

    let status = workspace.status();
    assert!(
        status.contains("project lock: held by pid 999999 for "),
        "{status}"
    );
    // Every Unix host can prove the recorded pid is gone. Windows has no
    // dependency-free liveness probe for a foreign process, so it reports the
    // lock's age without claiming it is stale and takes it over only once the
    // stale timeout has passed.
    #[cfg(unix)]
    assert!(
        status.contains("(stale, will be taken over on the next apply)"),
        "{status}"
    );
    #[cfg(not(unix))]
    assert!(status.contains("(state unknown)"), "{status}");
}
