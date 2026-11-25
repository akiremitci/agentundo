// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: cli.rs
// Author: Ahmet Kiremitci
// Description: Clap command line definition for the agentundo binary

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Command line interface for AgentUndo.
#[derive(Debug, Parser)]
#[command(
    name = "agentundo",
    version,
    about = "The Independent Safety Layer for AI Coding Agents"
)]
pub struct Cli {
    /// Override the AgentUndo data directory.
    ///
    /// Equivalent to setting AGENTUNDO_DATA_DIR. The path must be absolute.
    #[arg(long, global = true, value_name = "PATH")]
    pub data_dir: Option<PathBuf>,

    /// Command to run.
    #[command(subcommand)]
    pub command: CliCommand,
}

/// Top level commands.
#[derive(Debug, Subcommand)]
pub enum CliCommand {
    /// Register a project with AgentUndo.
    Init(InitArgs),
    /// List registered projects.
    Projects,
    /// Record, undo, redo and inspect file changes.
    Changes(ChangesArgs),
    /// Print version information.
    Version,
}

/// Arguments of the `init` command.
#[derive(Debug, Args)]
pub struct InitArgs {
    /// Directory to register; defaults to the current directory.
    #[arg(long, value_name = "PATH")]
    pub path: Option<PathBuf>,

    /// Project display name; defaults to the directory name.
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,
}

/// Arguments of the `changes` command family.
#[derive(Debug, Args)]
pub struct ChangesArgs {
    /// Change subcommand to run.
    #[command(subcommand)]
    pub command: ChangesCommand,
}

/// Subcommands of `agentundo changes`.
#[derive(Debug, Subcommand)]
pub enum ChangesCommand {
    /// Record the current content of files as one change set.
    Record(RecordArgs),
    /// Revert a recorded change set after verifying file content.
    Undo(RecoveryArgs),
    /// Re-apply a change set reverted by a previous undo.
    Redo(RecoveryArgs),
    /// List recovery operations of the project, newest first.
    History(HistoryArgs),
    /// Summarize recovery state and optionally reconcile crashed operations.
    Status(StatusArgs),
}

/// Who produced the recorded change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum OperationSource {
    /// An AI coding agent performed the change.
    Agent,
    /// A human user performed the change.
    User,
    /// A command line invocation performed the change.
    Cli,
}

impl OperationSource {
    /// Returns the value stored in the `kind` and `source` columns.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::User => "user",
            Self::Cli => "cli",
        }
    }
}

/// Arguments of `agentundo changes record`.
#[derive(Debug, Args)]
#[command(
    after_help = "Revision chain: every path is recorded as before -> after. The before state is the\n\
                  most recent recorded after state of the same project and path; a path with no\n\
                  history is recorded as created. Paths whose content and executable bit did not\n\
                  change are skipped. Pass at least one --file, or --all-changed to compare every\n\
                  path that has a recorded revision against the working tree."
)]
pub struct RecordArgs {
    /// Name of the agent (or actor) that produced the change.
    #[arg(long, value_name = "NAME")]
    pub agent: String,

    /// Reuse an existing session instead of creating one.
    #[arg(long, value_name = "ID")]
    pub session: Option<u64>,

    /// Project-relative (or current-directory-relative) file to record.
    ///
    /// May be repeated. Mutually exclusive with --all-changed.
    #[arg(long = "file", value_name = "PATH", conflicts_with = "all_changed")]
    pub file: Vec<PathBuf>,

    /// Record every path that already has a recorded revision, comparing it
    /// with the working tree.
    #[arg(long)]
    pub all_changed: bool,

    /// Source of the change.
    #[arg(long, value_enum, default_value_t = OperationSource::Agent)]
    pub source: OperationSource,

    /// User instruction that triggered the change.
    #[arg(long, value_name = "TEXT")]
    pub instruction: Option<String>,

    /// Provider in use when the change was produced, for example `openai`.
    ///
    /// Stored on the operation, so a session that switches provider mid-run
    /// keeps one value per operation. Omitted means "not recorded" and is
    /// stored as NULL, never inferred.
    #[arg(long, value_name = "NAME")]
    pub provider: Option<String>,

    /// Model in use when the change was produced, for example `gpt-5`.
    ///
    /// Stored on the operation, so a session that switches model mid-run keeps
    /// one value per operation. Omitted means "not recorded" and is stored as
    /// NULL, never inferred.
    #[arg(long, value_name = "NAME")]
    pub model: Option<String>,

    /// Task reference this work belongs to, for example `AG-123`.
    ///
    /// Stored on the session and only accepted while a session is created, so
    /// it cannot be combined with --session. Omitted means "not recorded" and
    /// is stored as NULL, never inferred.
    #[arg(long = "task", value_name = "REF")]
    pub task: Option<String>,

    /// Parent session that spawned this one, for example an orchestrator run.
    ///
    /// The parent must exist and belong to the same project. Only accepted
    /// while a session is created, so it cannot be combined with --session.
    /// Omitted means "not recorded" and is stored as NULL, never inferred.
    #[arg(long = "parent-session", value_name = "ID")]
    pub parent_session: Option<u64>,
}

/// Scope flags shared by `undo` and `redo`.
///
/// At most one scope may be given. Without a scope the newest change set of the
/// project is selected.
#[derive(Debug, Args)]
pub struct PlanScopeArgs {
    /// Every change set recorded for this agent name.
    #[arg(long, value_name = "NAME", group = "scope")]
    pub agent: Option<String>,

    /// Every change set of this session.
    #[arg(long, value_name = "ID", group = "scope")]
    pub session: Option<u64>,

    /// Every change set that touched this file.
    #[arg(long, value_name = "PATH", group = "scope")]
    pub file: Option<PathBuf>,

    /// Every change set of this operation.
    #[arg(long, value_name = "ID", group = "scope")]
    pub operation: Option<u64>,
}

/// Arguments of `agentundo changes undo` and `agentundo changes redo`.
#[derive(Debug, Args)]
pub struct RecoveryArgs {
    /// Scope options; defaults to the project's newest change set.
    #[command(flatten)]
    pub scope: PlanScopeArgs,

    /// Print the plan without touching any file or journal row.
    #[arg(long)]
    pub dry_run: bool,

    /// Overwrite every conflicted file that no longer matches the recorded state.
    ///
    /// This is the legacy global switch: it applies to every conflict of the
    /// plan. The current content of each overwritten file is stored as a safety
    /// snapshot before it is replaced. A conflicted delete is never carried out
    /// by this switch; such a file is kept and reported as skipped. Prefer the
    /// per-file --restore-anyway-path to override one conflict at a time.
    #[arg(long)]
    pub allow_restore_anyway: bool,

    /// Restore this conflicted file despite its conflict.
    ///
    /// May be repeated. The path must be one of the conflicted paths of the
    /// reviewed plan (project-relative or current-directory-relative);
    /// otherwise the command fails before anything is applied. The current
    /// content is stored as a safety snapshot before it is overwritten. A file
    /// whose planned action is a delete is never deleted through this flag.
    #[arg(long = "restore-anyway-path", value_name = "PATH")]
    pub restore_anyway_paths: Vec<PathBuf>,

    /// Apply the plan. Without this flag the plan is printed and nothing changes.
    #[arg(long)]
    pub yes: bool,
}

/// Arguments of `agentundo changes history`.
#[derive(Debug, Args)]
pub struct HistoryArgs {
    /// Only show operations whose scope is this agent.
    #[arg(long, value_name = "NAME")]
    pub agent: Option<String>,

    /// Maximum number of operations to list, newest first.
    #[arg(long, value_name = "N", default_value_t = 20)]
    pub limit: usize,
}

/// Arguments of `agentundo changes status`.
#[derive(Debug, Args)]
pub struct StatusArgs {
    /// Reconcile operations left in the `applying` state before reporting.
    #[arg(long)]
    pub recover: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn record_requires_at_least_one_file_argument_form() {
        let args = Cli::try_parse_from([
            "agentundo",
            "changes",
            "record",
            "--agent",
            "codex",
            "--file",
            "src/lib.rs",
            "--file",
            "src/main.rs",
        ])
        .expect("parses");
        match args.command {
            CliCommand::Changes(changes) => match changes.command {
                ChangesCommand::Record(record) => {
                    assert_eq!(record.file.len(), 2);
                    assert_eq!(record.source, OperationSource::Agent);
                }
                other => panic!("unexpected command: {other:?}"),
            },
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn undo_accepts_only_one_scope() {
        assert!(Cli::try_parse_from([
            "agentundo",
            "changes",
            "undo",
            "--agent",
            "codex",
            "--file",
            "src/lib.rs",
        ])
        .is_err());

        let args = Cli::try_parse_from(["agentundo", "changes", "undo", "--dry-run"])
            .expect("parses without a scope");
        match args.command {
            CliCommand::Changes(changes) => match changes.command {
                ChangesCommand::Undo(undo) => assert!(undo.dry_run),
                other => panic!("unexpected command: {other:?}"),
            },
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn record_rejects_file_with_all_changed() {
        assert!(Cli::try_parse_from([
            "agentundo",
            "changes",
            "record",
            "--agent",
            "codex",
            "--all-changed",
            "--file",
            "src/lib.rs",
        ])
        .is_err());
    }
}
