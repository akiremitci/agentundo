// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: discovery.rs
// Author: Ahmet Kiremitci
// Description: Read-only discovery of supported tool installations and data roots

//! Path discovery for the bundled tools.
//!
//! Detection only looks at documented installation and data locations. It never
//! runs a tool binary, never changes a configuration file and never sends
//! anything over the network, so probing is safe even when a tool is unrelated
//! to the open project.

use std::fs;
use std::path::{Path, PathBuf};

use crate::ToolDetection;

/// Returns the current user's home directory.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// OpenCode data directory.
pub fn opencode_data_dir(home: &Path) -> PathBuf {
    home.join(".local/share/opencode")
}

/// OpenCode SQLite database.
pub fn opencode_database(home: &Path) -> PathBuf {
    opencode_data_dir(home).join("opencode.db")
}

/// Codex session log root.
pub fn codex_sessions_root(home: &Path) -> PathBuf {
    home.join(".codex/sessions")
}

/// Claude Code project log root.
pub fn claude_projects_root(home: &Path) -> PathBuf {
    home.join(".claude/projects")
}

/// Cursor AI code tracking database.
pub fn cursor_tracking_database(home: &Path) -> PathBuf {
    home.join(".cursor/ai-tracking/ai-code-tracking.db")
}

/// Cursor per-project transcript root.
pub fn cursor_projects_root(home: &Path) -> PathBuf {
    home.join(".cursor/projects")
}

/// Antigravity application data directory for the current platform.
pub fn antigravity_data_dir(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Antigravity")
    } else {
        home.join(".config/Antigravity")
    }
}

/// Detects OpenCode from its database, including the version recorded per session.
pub fn detect_opencode(home: &Path) -> ToolDetection {
    let database = opencode_database(home);
    if !database.is_file() {
        return ToolDetection::new(false)
            .with_root(opencode_data_dir(home))
            .with_note(
                "opencode.db was not found; start OpenCode once so it creates its local state",
            );
    }
    let version = latest_opencode_version(&database).ok().flatten();
    let mut detection = ToolDetection::new(true).with_root(opencode_data_dir(home));
    if let Some(version) = version {
        detection = detection.with_version(version);
    }
    detection
}

/// Detects Codex from its session log root.
pub fn detect_codex(home: &Path) -> ToolDetection {
    let root = codex_sessions_root(home);
    if !root.is_dir() {
        return ToolDetection::new(false)
            .with_root(root)
            .with_note("no Codex session logs were found; run codex once in this project");
    }
    let version = latest_codex_version(&root);
    let mut detection = ToolDetection::new(true).with_root(root);
    if let Some(version) = version {
        detection = detection.with_version(version);
    }
    detection
}

/// Detects Claude Code from its project log root.
pub fn detect_claude_code(home: &Path) -> ToolDetection {
    let root = claude_projects_root(home);
    if !root.is_dir() {
        return ToolDetection::new(false)
            .with_root(root)
            .with_note("no ~/.claude/projects directory was found");
    }
    let version = latest_claude_version(&root);
    let mut detection = ToolDetection::new(true).with_root(root);
    if let Some(version) = version {
        detection = detection.with_version(version);
    }
    detection
}

/// Detects Cursor from its tracking database and per-project transcripts.
pub fn detect_cursor(home: &Path) -> ToolDetection {
    let database = cursor_tracking_database(home);
    let projects = cursor_projects_root(home);
    let installed = database.is_file() || projects.is_dir();
    if !installed {
        return ToolDetection::new(false).with_note("no Cursor local data was found");
    }
    let root = if database.is_file() {
        database
    } else {
        projects.clone()
    };
    let mut detection = ToolDetection::new(true).with_root(root);
    if let Some(version) = super::read_plist_version(Path::new("/Applications/Cursor.app")) {
        detection = detection.with_version(version);
    }
    if !projects.is_dir() {
        detection = detection.with_note(
            "Cursor exposes per-file hashes only; agent transcripts are not available in this installation",
        );
    }
    detection
}

/// Detects Antigravity from its application data directory.
pub fn detect_antigravity(home: &Path) -> ToolDetection {
    let root = antigravity_data_dir(home);
    if !root.is_dir() {
        return ToolDetection::new(false).with_root(root);
    }
    ToolDetection::new(true)
        .with_root(root)
        .with_note(
            "Antigravity does not document a machine-readable session format; only installation is detected",
        )
}

/// Reads the newest OpenCode session version from a read-only database handle.
fn latest_opencode_version(database: &Path) -> Result<Option<String>, rusqlite::Error> {
    let connection = super::open_read_only(database)?;
    let table_exists: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'session_v2')",
        [],
        |row| row.get(0),
    )?;
    if !table_exists {
        return Ok(None);
    }
    connection
        .query_row(
            "SELECT version FROM session_v2 ORDER BY time_updated DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .map(Some)
}

/// Reads the newest `cli_version` recorded by Codex.
fn latest_codex_version(root: &Path) -> Option<String> {
    let files = super::collect_files(root, "rollout-", "jsonl", 1);
    let file = files.first()?;
    let line = fs::read_to_string(file).ok()?.lines().next()?.to_owned();
    let value: serde_json::Value = serde_json::from_str(&line).ok()?;
    value
        .get("payload")?
        .get("cli_version")?
        .as_str()
        .map(str::to_owned)
}

/// Reads the newest `version` recorded by Claude Code.
fn latest_claude_version(root: &Path) -> Option<String> {
    let files = super::collect_files(root, "", "jsonl", 1);
    let file = files.first()?;
    let text = fs::read_to_string(file).ok()?;
    for line in text.lines() {
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        if let Some(version) = value.get("version").and_then(|value| value.as_str()) {
            return Some(version.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_live_under_the_given_home() {
        let home = Path::new("/home/user");
        assert_eq!(
            opencode_database(home),
            PathBuf::from("/home/user/.local/share/opencode/opencode.db")
        );
        assert_eq!(
            codex_sessions_root(home),
            PathBuf::from("/home/user/.codex/sessions")
        );
        assert_eq!(
            claude_projects_root(home),
            PathBuf::from("/home/user/.claude/projects")
        );
    }

    #[test]
    fn an_empty_home_reports_every_tool_missing() {
        let temp = tempfile::tempdir().expect("temp");
        for detection in [
            detect_opencode(temp.path()),
            detect_codex(temp.path()),
            detect_claude_code(temp.path()),
            detect_cursor(temp.path()),
            detect_antigravity(temp.path()),
        ] {
            assert!(!detection.installed);
        }
    }
}
