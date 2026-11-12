// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: cli.rs
// Author: Ahmet Kiremitci
// Description: Integration tests for command parsing and execution

use std::fs;
use std::path::{Path, PathBuf};

use agentundo_cli::{execute, Cli, CliCommand, InitArgs};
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
