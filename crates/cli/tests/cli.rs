// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: cli.rs
// Author: Ahmet Kiremitci
// Description: Integration tests for command parsing and execution

use std::fs;
use std::path::{Path, PathBuf};

use agentundo_cli::{
    execute, execute_in, ChangesArgs, ChangesCommand, Cli, CliCommand, HistoryArgs, InitArgs,
    OperationSource, PlanScopeArgs, RecordArgs, RecoveryArgs, StatusArgs,
};
use agentundo_core::ProjectRepository;
use agentundo_storage::{DataPaths, Storage};
use clap::{CommandFactory, Parser};

fn project_directory(temp: &tempfile::TempDir) -> PathBuf {
    let path = temp.path().join("demo-project");
    fs::create_dir_all(&path).expect("creates project directory");
    path
}

fn data_directory(temp: &tempfile::TempDir) -> PathBuf {
    temp.path().join("data")
}

fn init_cli(data_dir: &Path, project: &Path, name: Option<&str>) -> Cli {
    Cli {
        data_dir: Some(data_dir.to_path_buf()),
        command: CliCommand::Init(InitArgs {
            path: Some(project.to_path_buf()),
            name: name.map(ToOwned::to_owned),
        }),
    }
}

#[test]
fn clap_definition_is_valid() {
    Cli::command().debug_assert();
}

#[test]
fn parses_init_with_options() {
    let cli = Cli::try_parse_from([
        "agentundo",
        "--data-dir",
        "/tmp/agentundo-data",
        "init",
        "--path",
        "/work/demo",
        "--name",
        "Demo App",
    ])
    .expect("parses");

    assert_eq!(
        cli.data_dir.as_deref(),
        Some(Path::new("/tmp/agentundo-data"))
    );
    match cli.command {
        CliCommand::Init(args) => {
            assert_eq!(args.path.as_deref(), Some(Path::new("/work/demo")));
            assert_eq!(args.name.as_deref(), Some("Demo App"));
        }
        other => panic!("unexpected command: {other:?}"),
    }
}

#[test]
fn data_dir_is_accepted_after_the_subcommand() {
    let cli =
        Cli::try_parse_from(["agentundo", "projects", "--data-dir", "/tmp/data"]).expect("parses");
    assert_eq!(cli.data_dir.as_deref(), Some(Path::new("/tmp/data")));
}

#[test]
fn rejects_unknown_subcommands() {
    assert!(Cli::try_parse_from(["agentundo", "restore"]).is_err());
}

#[test]
fn version_reports_the_package_version() {
    let output = execute(&Cli {
        data_dir: None,
        command: CliCommand::Version,
    })
    .expect("version runs");
    assert_eq!(output, format!("agentundo {}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn init_registers_a_project_and_projects_lists_it() {
    let temp = tempfile::tempdir().expect("temp dir");
    let data_dir = data_directory(&temp);
    let project = project_directory(&temp);

    let output = execute(&init_cli(&data_dir, &project, Some("Demo App"))).expect("init runs");
    assert!(output.contains("Registered project."));
    assert!(output.contains("Demo App"));
    assert!(data_dir.join("agentundo.sqlite3").is_file());

    let listed = execute(&Cli {
        data_dir: Some(data_dir),
        command: CliCommand::Projects,
    })
    .expect("projects runs");
    assert!(listed.contains("Demo App"));
    assert!(listed.contains(&fs::canonicalize(&project).unwrap().display().to_string()));
    // The last column shows the creation timestamp, so the header must say so.
    assert!(listed
        .lines()
        .next()
        .expect("header line")
        .contains("CREATED"));
    assert!(!listed.contains("REGISTERED"));
}

#[test]
fn init_is_idempotent_for_the_same_project() {
    let temp = tempfile::tempdir().expect("temp dir");
    let data_dir = data_directory(&temp);
    let project = project_directory(&temp);

    execute(&init_cli(&data_dir, &project, None)).expect("first init");
    let second = execute(&init_cli(&data_dir, &project, None)).expect("second init");

    assert!(second.contains("Project already registered."));
    assert!(second.contains("demo-project"));
}

#[test]
fn init_derives_the_name_from_the_directory() {
    let temp = tempfile::tempdir().expect("temp dir");
    let output = execute(&init_cli(
        &data_directory(&temp),
        &project_directory(&temp),
        None,
    ))
    .expect("init runs");
    assert!(output.contains("name: demo-project"));
}

#[test]
fn init_rejects_a_missing_project_directory() {
    let temp = tempfile::tempdir().expect("temp dir");
    let missing = temp.path().join("missing");
    let error =
        execute(&init_cli(&data_directory(&temp), &missing, None)).expect_err("missing directory");
    assert!(error.to_string().contains("does not exist"));
}

#[test]
fn projects_on_an_empty_data_directory_reports_how_to_start() {
    let temp = tempfile::tempdir().expect("temp dir");
    let output = execute(&Cli {
        data_dir: Some(data_directory(&temp)),
        command: CliCommand::Projects,
    })
    .expect("projects runs");
    assert!(output.contains("agentundo init"));
}

#[test]
fn relative_data_directory_overrides_are_rejected() {
    let temp = tempfile::tempdir().expect("temp dir");
    let project = project_directory(&temp);
    let error = execute(&init_cli(Path::new("relative-data"), &project, None))
        .expect_err("relative data dir");
    assert!(error.to_string().contains("must be absolute"));
}

fn data_dir_cli(data_dir: &Path, command: ChangesCommand) -> Cli {
    Cli {
        data_dir: Some(data_dir.to_path_buf()),
        command: CliCommand::Changes(ChangesArgs { command }),
    }
}

fn record_command(agent: &str, files: &[&str]) -> ChangesCommand {
    ChangesCommand::Record(RecordArgs {
        agent: agent.to_string(),
        session: None,
        file: files.iter().map(PathBuf::from).collect(),
        all_changed: false,
        source: OperationSource::Agent,
        instruction: None,
        provider: None,
        model: None,
        task: None,
        parent_session: None,
    })
}

fn plan_command(is_redo: bool, yes: bool) -> ChangesCommand {
    let args = RecoveryArgs {
        scope: PlanScopeArgs {
            agent: None,
            session: None,
            file: None,
            operation: None,
        },
        dry_run: false,
        allow_restore_anyway: false,
        restore_anyway_paths: Vec::new(),
        yes,
    };
    if is_redo {
        ChangesCommand::Redo(args)
    } else {
        ChangesCommand::Undo(args)
    }
}

#[test]
fn parses_the_changes_command_family() {
    let cli = Cli::try_parse_from([
        "agentundo",
        "--data-dir",
        "/tmp/agentundo-data",
        "changes",
        "record",
        "--agent",
        "codex",
        "--file",
        "src/lib.rs",
        "--source",
        "cli",
        "--instruction",
        "rename the module",
        "--provider",
        "openai",
        "--model",
        "gpt-5",
        "--task",
        "AG-1",
        "--parent-session",
        "7",
    ])
    .expect("parses record");
    assert_eq!(
        cli.data_dir.as_deref(),
        Some(Path::new("/tmp/agentundo-data"))
    );
    match cli.command {
        CliCommand::Changes(changes) => match changes.command {
            ChangesCommand::Record(record) => {
                assert_eq!(record.source, OperationSource::Cli);
                assert_eq!(record.instruction.as_deref(), Some("rename the module"));
                assert_eq!(record.provider.as_deref(), Some("openai"));
                assert_eq!(record.model.as_deref(), Some("gpt-5"));
                assert_eq!(record.task.as_deref(), Some("AG-1"));
                assert_eq!(record.parent_session, Some(7));
            }
            other => panic!("unexpected command: {other:?}"),
        },
        other => panic!("unexpected command: {other:?}"),
    }

    let cli = Cli::try_parse_from([
        "agentundo",
        "changes",
        "undo",
        "--operation",
        "7",
        "--dry-run",
        "--allow-restore-anyway",
        "--restore-anyway-path",
        "src/a.rs",
        "--restore-anyway-path",
        "src/b.rs",
    ])
    .expect("parses undo");
    match cli.command {
        CliCommand::Changes(changes) => match changes.command {
            ChangesCommand::Undo(undo) => {
                assert_eq!(undo.scope.operation, Some(7));
                assert!(undo.dry_run);
                assert!(undo.allow_restore_anyway);
                assert_eq!(
                    undo.restore_anyway_paths,
                    vec![PathBuf::from("src/a.rs"), PathBuf::from("src/b.rs")]
                );
                assert!(!undo.yes);
            }
            other => panic!("unexpected command: {other:?}"),
        },
        other => panic!("unexpected command: {other:?}"),
    }

    let cli = Cli::try_parse_from(["agentundo", "changes", "history", "--limit", "5"])
        .expect("parses history");
    match cli.command {
        CliCommand::Changes(changes) => match changes.command {
            ChangesCommand::History(history) => assert_eq!(history.limit, 5),
            other => panic!("unexpected command: {other:?}"),
        },
        other => panic!("unexpected command: {other:?}"),
    }

    let cli = Cli::try_parse_from(["agentundo", "changes", "status", "--recover"])
        .expect("parses status");
    match cli.command {
        CliCommand::Changes(changes) => match changes.command {
            ChangesCommand::Status(status) => assert!(status.recover),
            other => panic!("unexpected command: {other:?}"),
        },
        other => panic!("unexpected command: {other:?}"),
    }
}

#[test]
fn changes_commands_use_the_data_dir_override() {
    let temp = tempfile::tempdir().expect("temp dir");
    let data_dir = data_directory(&temp);
    let project = project_directory(&temp);
    execute(&init_cli(&data_dir, &project, None)).expect("registers the project");

    fs::write(project.join("tracked.txt"), b"tracked content\n").expect("writes file");
    let recorded = execute_in(
        &data_dir_cli(&data_dir, record_command("codex", &["tracked.txt"])),
        &project,
    )
    .expect("records");
    assert!(recorded.contains("Recorded change set 1."), "{recorded}");
    assert!(recorded.contains("1 created"), "{recorded}");

    let status = execute_in(
        &data_dir_cli(
            &data_dir,
            ChangesCommand::Status(StatusArgs { recover: false }),
        ),
        &project,
    )
    .expect("reports status");
    assert!(status.contains("0 total"), "{status}");

    let history = execute_in(
        &data_dir_cli(
            &data_dir,
            ChangesCommand::History(HistoryArgs {
                agent: None,
                limit: 20,
            }),
        ),
        &project,
    )
    .expect("lists history");
    assert!(history.contains("No recovery operations"), "{history}");

    let undo = execute_in(
        &data_dir_cli(&data_dir, plan_command(false, true)),
        &project,
    )
    .expect("undoes");
    assert!(undo.contains("result: applied"), "{undo}");
    assert!(!project.join("tracked.txt").exists());

    let redo =
        execute_in(&data_dir_cli(&data_dir, plan_command(true, true)), &project).expect("redoes");
    assert!(redo.contains("result: applied"), "{redo}");
    assert_eq!(
        fs::read_to_string(project.join("tracked.txt")).expect("reads"),
        "tracked content\n"
    );

    let history = execute_in(
        &data_dir_cli(
            &data_dir,
            ChangesCommand::History(HistoryArgs {
                agent: None,
                limit: 20,
            }),
        ),
        &project,
    )
    .expect("lists history");
    assert!(history.contains("redo"), "{history}");
    assert!(history.contains("undo"), "{history}");
}

#[test]
fn changes_commands_require_a_registered_project() {
    let temp = tempfile::tempdir().expect("temp dir");
    let project = project_directory(&temp);
    let error = execute_in(
        &data_dir_cli(
            &data_directory(&temp),
            record_command("codex", &["tracked.txt"]),
        ),
        &project,
    )
    .expect_err("unregistered project");
    assert!(error.to_string().contains("agentundo init"), "{error}");
}

/// Opens the CLI data directory directly so a test can soft-remove a project,
/// which the CLI has no command for yet.
fn storage_for(data_dir: &Path) -> Storage {
    let paths = DataPaths::from_root(data_dir.to_path_buf()).expect("data paths");
    Storage::open(paths).expect("opens storage")
}

#[test]
fn init_reactivates_a_removed_project_with_its_original_identity() {
    let temp = tempfile::tempdir().expect("temp dir");
    let data_dir = data_directory(&temp);
    let project = project_directory(&temp);

    execute(&init_cli(&data_dir, &project, Some("Demo App"))).expect("first init");
    let original = storage_for(&data_dir)
        .projects()
        .find_by_root(&project)
        .expect("looks up")
        .expect("registered");

    assert!(storage_for(&data_dir)
        .projects()
        .remove(original.id)
        .expect("soft-removes"));

    // A removed project disappears from the registry listing.
    let listed = execute(&Cli {
        data_dir: Some(data_dir.clone()),
        command: CliCommand::Projects,
    })
    .expect("projects runs");
    assert!(listed.contains("No projects registered"), "{listed}");

    // `init` finds no active project for the root and re-registers it, which
    // reactivates the original row instead of creating a second identity.
    let output = execute(&init_cli(&data_dir, &project, None)).expect("init after removal");
    assert!(output.contains("Registered project."), "{output}");
    assert!(
        output.contains(&format!("id: {}", original.id)),
        "reactivation must keep the id: {output}"
    );
    assert!(
        output.contains("name: Demo App"),
        "a nameless re-add keeps the stored name: {output}"
    );

    let reactivated = storage_for(&data_dir)
        .projects()
        .find_by_root(&project)
        .expect("looks up")
        .expect("active again");
    assert_eq!(reactivated.id, original.id);
    assert_eq!(reactivated.name, original.name);
}

#[test]
fn changes_do_not_resolve_a_removed_project_and_survive_reactivation() {
    let temp = tempfile::tempdir().expect("temp dir");
    let data_dir = data_directory(&temp);
    let project = project_directory(&temp);

    execute(&init_cli(&data_dir, &project, None)).expect("init");
    fs::write(project.join("tracked.txt"), b"tracked content\n").expect("writes file");
    let recorded = execute_in(
        &data_dir_cli(&data_dir, record_command("codex", &["tracked.txt"])),
        &project,
    )
    .expect("records");
    assert!(recorded.contains("Recorded change set 1."), "{recorded}");

    let registered = storage_for(&data_dir)
        .projects()
        .find_by_root(&project)
        .expect("looks up")
        .expect("registered");
    assert!(storage_for(&data_dir)
        .projects()
        .remove(registered.id)
        .expect("soft-removes"));

    // Project resolution goes through `find_by_root`, so a removed project is
    // no longer resolvable and `changes` refuses to run.
    let error = execute_in(
        &data_dir_cli(&data_dir, record_command("codex", &["tracked.txt"])),
        &project,
    )
    .expect_err("removed project must not resolve");
    assert!(
        error
            .to_string()
            .contains("no AgentUndo project is registered"),
        "{error}"
    );

    // Re-adding the root restores resolution, and the previously recorded
    // revision is still found: history survived the removal.
    execute(&init_cli(&data_dir, &project, None)).expect("re-adds");
    let error = execute_in(
        &data_dir_cli(&data_dir, record_command("codex", &["tracked.txt"])),
        &project,
    )
    .expect_err("unchanged since the recorded revision");
    let message = error.to_string();
    assert!(message.contains("nothing to record"), "{message}");
    assert!(
        message.contains("1 path(s) were considered"),
        "the earlier change set must still be visible: {message}"
    );
}
