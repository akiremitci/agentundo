// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Command execution for the agentundo CLI binary

//! Command line interface for AgentUndo.
//!
//! The binary is a thin shell: argument parsing lives in [`cli`], and every
//! command resolves storage and calls the core contracts. Keeping the command
//! implementations here instead of in `main` makes them testable without
//! spawning a process.

#![forbid(unsafe_code)]

mod changes;
pub mod cli;
pub mod error;

use std::env;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use agentundo_core::{ProjectName, ProjectRepository};
use agentundo_storage::{DataPaths, Storage};

pub use cli::{
    ChangesArgs, ChangesCommand, Cli, CliCommand, HistoryArgs, InitArgs, OperationSource,
    PlanScopeArgs, RecordArgs, RecoveryArgs, StatusArgs,
};
pub use error::{CliError, CliResult};

/// Executes a parsed command and returns the text to print.
///
/// File-system commands resolve the project from the current directory, so
/// [`execute_in`] additionally accepts an explicit starting directory for tests
/// and for callers that already know the working directory.
pub fn execute(cli: &Cli) -> CliResult<String> {
    let start_dir = current_directory()?;
    execute_in(cli, &start_dir)
}

/// Executes a parsed command as if it ran inside `start_dir`.
pub fn execute_in(cli: &Cli, start_dir: &Path) -> CliResult<String> {
    match &cli.command {
        CliCommand::Version => Ok(version_text()),
        CliCommand::Init(args) => init(cli.data_dir.as_deref(), args),
        CliCommand::Projects => projects(cli.data_dir.as_deref()),
        CliCommand::Changes(args) => changes(cli.data_dir.as_deref(), start_dir, args),
    }
}

fn version_text() -> String {
    format!("agentundo {}", env!("CARGO_PKG_VERSION"))
}

fn open_storage(override_dir: Option<&Path>) -> CliResult<Storage> {
    let paths = match override_dir {
        Some(directory) => DataPaths::from_root(directory)?,
        None => DataPaths::resolve()?,
    };
    Ok(Storage::open(paths)?)
}

fn current_directory() -> CliResult<PathBuf> {
    env::current_dir().map_err(|source| CliError::io("read current directory", source))
}

fn changes(override_dir: Option<&Path>, start_dir: &Path, args: &ChangesArgs) -> CliResult<String> {
    let storage = open_storage(override_dir)?;
    match &args.command {
        ChangesCommand::Record(record) => changes::record(&storage, start_dir, record),
        ChangesCommand::Undo(undo) => changes::undo(&storage, start_dir, undo),
        ChangesCommand::Redo(redo) => changes::redo(&storage, start_dir, redo),
        ChangesCommand::History(history) => changes::history(&storage, start_dir, history),
        ChangesCommand::Status(status) => changes::status(&storage, start_dir, status),
    }
}

fn init(override_dir: Option<&Path>, args: &InitArgs) -> CliResult<String> {
    let storage = open_storage(override_dir)?;
    let repository = storage.projects();

    let requested_root = match &args.path {
        Some(path) => path.clone(),
        None => current_directory()?,
    };

    if let Some(existing) = repository.find_by_root(&requested_root)? {
        return Ok(format!(
            "Project already registered.\n  id: {}\n  name: {}\n  root: {}",
            existing.id,
            existing.name,
            existing.root.display()
        ));
    }

    let name = args.name.as_deref().map(ProjectName::new).transpose()?;
    let project = repository.register(&requested_root, name.as_ref())?;

    Ok(format!(
        "Registered project.\n  id: {}\n  name: {}\n  root: {}\n  data directory: {}",
        project.id,
        project.name,
        project.root.display(),
        storage.paths().root().display()
    ))
}

fn projects(override_dir: Option<&Path>) -> CliResult<String> {
    let storage = open_storage(override_dir)?;
    let registered = storage.projects().list()?;

    if registered.is_empty() {
        return Ok("No projects registered. Run `agentundo init` inside a project.".to_owned());
    }

    let id_width = column_width(
        registered
            .iter()
            .map(|project| project.id.to_string().len()),
        2,
    );
    let name_width = column_width(
        registered
            .iter()
            .map(|project| project.name.as_str().chars().count()),
        4,
    );
    let root_width = column_width(
        registered
            .iter()
            .map(|project| project.root.display().to_string().chars().count()),
        4,
    );

    let mut output = String::new();
    // Writing into a String cannot fail.
    let _ = writeln!(
        output,
        "{:<id_width$}  {:<name_width$}  {:<root_width$}  CREATED",
        "ID", "NAME", "ROOT"
    );
    for project in &registered {
        let _ = writeln!(
            output,
            "{:<id_width$}  {:<name_width$}  {:<root_width$}  {}",
            project.id.to_string(),
            project.name.as_str(),
            project.root.display().to_string(),
            project.created_at
        );
    }

    Ok(output.trim_end().to_owned())
}

fn column_width(lengths: impl Iterator<Item = usize>, minimum: usize) -> usize {
    lengths.max().unwrap_or(minimum).max(minimum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_width_uses_the_longest_value() {
        assert_eq!(column_width([3, 9, 4].into_iter(), 2), 9);
        assert_eq!(column_width(std::iter::empty(), 4), 4);
    }
}
