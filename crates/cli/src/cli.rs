// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: cli.rs
// Author: Ahmet Kiremitci
// Description: Clap command line definition for the agentundo binary

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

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

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
