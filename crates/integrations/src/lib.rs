// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Independent adapters that translate tool-native records into neutral events

//! Independent adapters for concrete AI development tools.
//!
//! Each adapter is a separate module with no dependency on another adapter. The
//! desktop shell enables or disables them one by one, so a missing or broken
//! tool never blocks AgentUndo: an adapter that cannot find its tool reports
//! that fact and submits nothing.
//!
//! ## What an adapter may do
//!
//! An adapter reads only the tool's own documented local state, in read-only
//! mode, and returns [`AdapterEvent`] values. It never writes tool
//! configuration, installs a plugin without permission, sends file content, or
//! records history itself. The storage event sink performs the safety-checked
//! file read and the deduplicated ingest.
//!
//! ## Honesty
//!
//! A capability is claimed only when the adapter can actually read the fact from
//! the tool's own record. An unsupported capability is absent from the
//! descriptor; nothing is estimated from a process name or a timestamp.

pub mod antigravity;
pub mod claude_code;
pub mod codex;
pub mod cursor_ai;
pub mod discovery;
pub mod opencode;
pub mod poller;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use agentundo_core::integration::{AdapterEvent, ToolDescriptor};
use agentundo_core::{CoreError, ProjectId, Timestamp};

/// Stable tool keys used by the bundled adapters.
pub const OPENCODE_KEY: &str = "opencode";
/// Stable key of the Codex adapter.
pub const CODEX_KEY: &str = "codex";
/// Stable key of the Claude Code adapter.
pub const CLAUDE_CODE_KEY: &str = "claude-code";
/// Stable key of the Cursor adapter.
pub const CURSOR_KEY: &str = "cursor";
/// Stable key of the Antigravity adapter.
pub const ANTIGRAVITY_KEY: &str = "antigravity";

/// Failure of one adapter operation.
#[derive(Debug)]
pub enum AdapterError {
    /// The tool or its data is not present.
    Unavailable {
        /// Human readable explanation.
        message: String,
    },
    /// A file could not be read.
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
    /// A record did not match the documented format.
    Format {
        /// Path of the record.
        path: PathBuf,
        /// Explanation.
        message: String,
    },
    /// A read-only database query failed.
    Database {
        /// Path of the database.
        path: PathBuf,
        /// Rendered SQLite error.
        message: String,
    },
}

impl AdapterError {
    /// Creates an unavailable error.
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::Unavailable {
            message: message.into(),
        }
    }
}

impl fmt::Display for AdapterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable { message } => write!(formatter, "{message}"),
            Self::Io { path, source } => {
                write!(formatter, "cannot read {}: {source}", path.display())
            }
            Self::Format { path, message } => {
                write!(formatter, "invalid record in {}: {message}", path.display())
            }
            Self::Database { path, message } => {
                write!(formatter, "cannot query {}: {message}", path.display())
            }
        }
    }
}

impl std::error::Error for AdapterError {}

impl From<AdapterError> for CoreError {
    fn from(error: AdapterError) -> Self {
        match error {
            AdapterError::Unavailable { message } => CoreError::unsupported(message),
            AdapterError::Io { source, .. } => CoreError::Io { source },
            other => CoreError::invalid_input(other.to_string()),
        }
    }
}

/// Whether a tool is installed and where its data lives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolDetection {
    /// Whether any documented data or installation path exists.
    pub installed: bool,
    /// Reported tool version, when a record exposes one.
    pub version: Option<String>,
    /// Root of the tool's local data, when present.
    pub data_root: Option<PathBuf>,
    /// A limitation the user should see.
    pub note: Option<String>,
}

impl ToolDetection {
    /// Creates a detection result.
    pub fn new(installed: bool) -> Self {
        Self {
            installed,
            ..Self::default()
        }
    }

    /// Sets the version.
    #[must_use]
    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Sets the data root.
    #[must_use]
    pub fn with_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.data_root = Some(root.into());
        self
    }

    /// Adds a limitation note.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// Inputs shared by every poll.
#[derive(Clone, Copy, Debug)]
pub struct PollContext<'a> {
    /// Registered project the events belong to.
    pub project: ProjectId,
    /// Absolute project root.
    pub root: &'a Path,
    /// Home directory the adapters read tool data from.
    ///
    /// It is passed in rather than read from the environment so a test and the
    /// user's real home can never be confused.
    pub home: &'a Path,
    /// Time used for records that carry no timestamp of their own.
    pub now: Timestamp,
}

/// Incremental read position of one adapter.
///
/// The cursor is owned by the caller and never persisted in the tool's files.
/// Counters hold millisecond watermarks or submitted totals; marks hold the last
/// observed agent/model per session; offsets hold byte positions of log files.
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
pub struct PollCursor {
    /// Numeric watermarks and totals keyed by adapter-defined names.
    pub counters: BTreeMap<String, i64>,
    /// Last observed textual state keyed by adapter-defined names.
    pub marks: BTreeMap<String, String>,
    /// Byte offsets of incrementally read files.
    pub offsets: BTreeMap<String, u64>,
}

impl PollCursor {
    /// Reads a counter, defaulting to zero.
    pub fn counter(&self, key: &str) -> i64 {
        self.counters.get(key).copied().unwrap_or(0)
    }

    /// Stores a counter.
    pub fn set_counter(&mut self, key: impl Into<String>, value: i64) {
        self.counters.insert(key.into(), value);
    }

    /// Reads a mark.
    pub fn mark(&self, key: &str) -> Option<&str> {
        self.marks.get(key).map(String::as_str)
    }

    /// Stores a mark.
    pub fn set_mark(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.marks.insert(key.into(), value.into());
    }
}

/// One independent tool adapter.
pub trait ToolAdapter: Send + Sync {
    /// Tool key, matching the descriptor.
    fn key(&self) -> &'static str;

    /// Capability descriptor registered with the ingest layer.
    fn descriptor(&self) -> ToolDescriptor;

    /// Looks for the tool under the given home directory.
    fn detect(&self, home: &Path) -> ToolDetection;

    /// Reads new records and returns neutral events.
    ///
    /// The adapter must be side-effect free with respect to the tool: the only
    /// permitted writes are none at all. A read error is returned, never
    /// swallowed, so the runtime can show it instead of pretending the tool is
    /// quiet.
    fn poll(
        &self,
        context: &PollContext<'_>,
        cursor: &mut PollCursor,
    ) -> Result<Vec<AdapterEvent>, AdapterError>;
}

/// Builds the descriptor of one tool from its capability claims.
///
/// The helper exists so every adapter states its mechanism explicitly and an
/// absent capability stays absent.
pub(crate) fn descriptor(
    key: &str,
    display_name: &str,
    capabilities: &[(
        agentundo_core::integration::AdapterCapability,
        agentundo_core::integration::IntegrationMechanism,
    )],
) -> ToolDescriptor {
    use agentundo_core::integration::{CapabilitySet, CapabilitySupport, ToolKey};

    let supports = capabilities
        .iter()
        .map(|(capability, mechanism)| CapabilitySupport::new(*capability, *mechanism))
        .collect::<Vec<_>>();
    let set = CapabilitySet::new(supports).expect("bundled capability set is valid");
    ToolDescriptor::new(
        ToolKey::new(key).expect("bundled tool key is valid"),
        display_name,
        set,
    )
    .expect("bundled descriptor is valid")
}

/// Convenience alias for the capability pair list.
pub(crate) type CapabilityPairs = &'static [(
    agentundo_core::integration::AdapterCapability,
    agentundo_core::integration::IntegrationMechanism,
)];

/// Opens a SQLite database strictly read-only.
///
/// A tool's database is live and may be written at any time. Read-only mode
/// guarantees AgentUndo cannot corrupt it, and WAL readers do not block the
/// tool's writer.
pub(crate) fn open_read_only(path: &Path) -> Result<rusqlite::Connection, rusqlite::Error> {
    use rusqlite::OpenFlags;
    rusqlite::Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

/// Collects files under `root` by prefix/suffix, newest first, up to `limit`.
pub(crate) fn collect_files(root: &Path, prefix: &str, suffix: &str, limit: usize) -> Vec<PathBuf> {
    fn walk(directory: &Path, prefix: &str, suffix: &str, found: &mut Vec<PathBuf>, depth: usize) {
        if depth > 8 || found.len() > 4096 {
            return;
        }
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                walk(&path, prefix, suffix, found, depth + 1);
            } else if metadata.is_file() {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                if name.starts_with(prefix) && name.ends_with(suffix) {
                    found.push(path);
                }
            }
        }
    }

    let mut found = Vec::new();
    walk(root, prefix, suffix, &mut found, 0);
    found.sort_by_key(|path| {
        fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .ok()
    });
    found.reverse();
    found.truncate(limit);
    found
}

/// Reads a macOS application version from its `Info.plist`.
pub(crate) fn read_plist_version(app: &Path) -> Option<String> {
    let plist = fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    let marker = "<key>CFBundleShortVersionString</key>";
    let rest = plist.split_once(marker)?.1;
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")? + start;
    Some(rest[start..end].trim().to_owned())
}

/// Reports whether a directory a tool worked in belongs to the project root.
///
/// A tool can report the same directory under a different spelling: on macOS a
/// project registered as `/private/tmp/x` is reported by a tool started from
/// `/tmp/x`. Both are the same directory, so a plain string prefix is not enough
/// evidence to ignore the report.
pub(crate) fn directory_within(cwd: &str, root: &Path) -> bool {
    let cwd = Path::new(cwd.trim());
    if cwd == root || cwd.starts_with(root) {
        return true;
    }
    match (fs::canonicalize(cwd), fs::canonicalize(root)) {
        (Ok(cwd), Ok(root)) => cwd == root || cwd.starts_with(&root),
        _ => false,
    }
}

/// Returns `value` as an escaped JSON string literal, quotes included.
///
/// Test fixtures embed filesystem paths in transcript and database rows. A
/// Windows path contains backslashes, which are escape characters inside JSON,
/// so a line built with `format!` and a raw path was not parseable and every
/// Windows fixture test observed no event at all.
#[cfg(test)]
pub(crate) fn json_literal(value: &str) -> String {
    serde_json::to_string(value).expect("a string is always serializable")
}

/// Returns an absolute path for `base` spelled for the host running the test.
///
/// A literal POSIX path is not absolute on Windows and a drive path is not
/// absolute on Unix, so a fixture cannot hard-code one spelling.
#[cfg(test)]
pub(crate) fn host_absolute(base: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!("C:\\{}", base.replace('/', "\\")))
    } else {
        PathBuf::from(format!("/{base}"))
    }
}

/// Converts an absolute or relative reported path into a project-relative one.
///
/// Returns `None` for a path outside the project or one containing `..`, so an
/// adapter can never point the reader at an unregistered file. A path reported
/// through a symbolic link is resolved and then checked against the resolved
/// root, so `/tmp/x` and `/private/tmp/x` are treated as the same place while a
/// path outside the project is still refused.
pub(crate) fn relative_to_root(path: &str, root: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let path = Path::new(path.trim());
    let relative = if path.is_absolute() {
        match path.strip_prefix(root) {
            Ok(relative) => relative.to_path_buf(),
            Err(_) => {
                let resolved_path = fs::canonicalize(path).ok()?;
                let resolved_root = fs::canonicalize(root).ok()?;
                resolved_path
                    .strip_prefix(&resolved_root)
                    .ok()?
                    .to_path_buf()
            }
        }
    } else {
        path.to_path_buf()
    };
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return None;
    }
    Some(relative)
}

/// Parses an ISO-8601 UTC timestamp such as `2026-11-25T22:10:22.972Z`.
///
/// The parsers only accept the fixed shape tools actually write. A malformed
/// timestamp is rejected instead of silently becoming "now", because mixing
/// arrival time with observation time would reorder history.
pub(crate) fn parse_iso8601_millis(value: &str) -> Option<i64> {
    let value = value.trim();
    let bytes = value.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = value.get(0..4)?.parse().ok()?;
    let month: i64 = value.get(5..7)?.parse().ok()?;
    let day: i64 = value.get(8..10)?.parse().ok()?;
    let hour: i64 = value.get(11..13)?.parse().ok()?;
    let minute: i64 = value.get(14..16)?.parse().ok()?;
    let second: i64 = value.get(17..19)?.parse().ok()?;
    let fraction = value
        .get(19..)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| {
            rest.split(|character: char| !character.is_ascii_digit())
                .next()
        })
        .unwrap_or("");
    let millis: i64 = if fraction.is_empty() {
        0
    } else {
        format!("{fraction:0<3}").get(0..3)?.parse().ok()?
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    // Days since the Unix epoch using Howard Hinnant's civil-date algorithm.
    let adjusted_year = year - i64::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis)
}

/// Splits appended bytes into complete lines and the number of bytes they use.
///
/// A tool writes a JSON line incrementally. Reading a half-written line would
/// either drop the record or, worse, parse a fragment of it. Only complete lines
/// are returned, and the byte count stops before the partial tail so the next
/// poll reads it again from the start.
pub(crate) fn take_complete_lines(buffer: &[u8]) -> (String, u64) {
    let Some(last) = buffer.iter().rposition(|byte| *byte == b'\n') else {
        return (String::new(), 0);
    };
    let complete = &buffer[..=last];
    (
        String::from_utf8_lossy(complete).into_owned(),
        complete.len() as u64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_names_the_failing_path() {
        let error = AdapterError::Format {
            path: PathBuf::from("/tmp/rollout.jsonl"),
            message: "missing session_meta".to_string(),
        };
        assert!(error.to_string().contains("/tmp/rollout.jsonl"));
    }

    #[test]
    fn an_incomplete_tail_is_left_for_the_next_poll() {
        let (text, consumed) = take_complete_lines(b"{\"a\":1}\n{\"b\":2}");
        assert_eq!(text, "{\"a\":1}\n");
        assert_eq!(consumed, 8);
        assert_eq!(take_complete_lines(b"no newline"), (String::new(), 0));
    }

    #[test]
    fn iso_timestamps_convert_to_milliseconds() {
        assert_eq!(parse_iso8601_millis("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso8601_millis("2026-11-25T22:10:22.972Z"),
            Some(1_795_644_622_972)
        );
        assert_eq!(parse_iso8601_millis("not a timestamp"), None);
    }

    #[test]
    fn cursor_round_trips_counters_and_marks() {
        let mut cursor = PollCursor::default();
        assert_eq!(cursor.counter("watermark"), 0);
        cursor.set_counter("watermark", 42);
        cursor.set_mark("session:1", "agent|model");
        assert_eq!(cursor.counter("watermark"), 42);
        assert_eq!(cursor.mark("session:1"), Some("agent|model"));
    }
}
