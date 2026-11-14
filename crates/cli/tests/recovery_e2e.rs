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
    assert!(
        status.contains("(stale, will be taken over on the next apply)"),
        "{status}"
    );
}
