// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: event.rs
// Author: Ahmet Kiremitci
// Description: Tool-agnostic event model submitted by integration adapters

//! The event model shared by every integration.
//!
//! An adapter translates its tool's own hooks, events or log records into
//! [`AdapterEvent`] values and hands them to an [`crate::integration::EventSink`].
//! The core never sees a tool-specific payload: the same event shape is used by
//! the built-in watcher, by a future plugin adapter and by a log reader.
//!
//! ## What an event never contains
//!
//! Adapters report *paths*, not file bytes, and *metadata*, not history. The
//! ingest layer reads the working tree itself, so an adapter cannot inject
//! content into the history, cannot bypass the symbolic-link rule and cannot
//! pretend a change happened in a file it does not own.
//!
//! ## Ordering
//!
//! Events carry the time the tool observed them, not the time they reached
//! AgentUndo. The ingest layer uses those timestamps for history order, which
//! keeps a late delivery from reordering the past.

use std::path::PathBuf;

use crate::clock::Timestamp;
use crate::error::{CoreError, CoreResult};
use crate::id::ProjectId;
use crate::path::normalize_relative;

use super::identity::{AgentIdentity, Attribution, ModelContext};
use super::tool::{ToolInstanceKey, ToolKey};

/// Maximum number of files one event may report.
///
/// A single event describes one operation. A tool that changed more files than
/// this in one step is reporting something else (a checkout, a build), and
/// recording it as one operation would be a lie. The bound also keeps memory
/// use predictable.
pub const MAX_EVENT_FILES: usize = 512;

/// Maximum accepted length of an adapter-provided reference.
const MAX_REFERENCE_LENGTH: usize = 200;

/// Maximum accepted length of one reported operation window.
///
/// A window is correlation evidence: "the changes recorded while it was open
/// belong to this operation". A tool call that claims more than an hour of
/// activity is no longer one call; it overlaps everything else that happened in
/// the project, and using it would link unrelated edits to one operation. Such
/// a window is refused instead of clamped one hour down, and the caller then
/// attributes nothing, because unknown is safer than wrong.
pub const MAX_OPERATION_WINDOW_MILLIS: i64 = 60 * 60 * 1_000;

/// Time range one reported operation was active in.
///
/// The tool reports the start and the completion time its own records carry, so
/// the window is a fact about the tool's view, not a permission to attribute
/// everything recorded inside it. The ingest layer decides separately whether a
/// correlation is strong enough to record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeWindow {
    start: Timestamp,
    end: Timestamp,
}

impl TimeWindow {
    /// Validates and creates a window.
    ///
    /// Both ends must be real times (not the epoch), the start must not be later
    /// than the end, and the window must not exceed
    /// [`MAX_OPERATION_WINDOW_MILLIS`].
    pub fn new(start: Timestamp, end: Timestamp) -> CoreResult<Self> {
        let window = Self { start, end };
        window.validate()?;
        Ok(window)
    }

    /// Re-checks the invariants of a window.
    ///
    /// An adapter event crosses a process boundary before it reaches the ingest
    /// layer, so the receiving side validates the value again instead of
    /// assuming it was built by [`Self::new`].
    pub fn validate(&self) -> CoreResult<()> {
        if self.start.as_millis() == 0 || self.end.as_millis() == 0 {
            return Err(CoreError::invalid_input(
                "an operation window must report a real time, not the epoch",
            ));
        }
        if self.start > self.end {
            return Err(CoreError::invalid_input(
                "an operation window must start before it ends",
            ));
        }
        if self.duration_millis() > MAX_OPERATION_WINDOW_MILLIS {
            return Err(CoreError::invalid_input(format!(
                "an operation window may cover at most {MAX_OPERATION_WINDOW_MILLIS} ms"
            )));
        }
        Ok(())
    }

    /// Reported start of the operation.
    pub const fn start(self) -> Timestamp {
        self.start
    }

    /// Reported end (completion) of the operation.
    pub const fn end(self) -> Timestamp {
        self.end
    }

    /// Length of the window in milliseconds.
    pub const fn duration_millis(self) -> i64 {
        self.end.as_millis() - self.start.as_millis()
    }
}

/// How an operation came to be, in vocabulary the recovery engine understands.
///
/// This mirrors the stored `operations.kind` and `operations.source` values, but
/// is typed so an adapter cannot write an arbitrary string into history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OperationKind {
    /// An AI agent performed the work.
    #[default]
    Agent,
    /// The user performed the work without a tool.
    User,
    /// The command line client recorded the work.
    Cli,
    /// The built-in filesystem watcher observed the work.
    Watcher,
}

impl OperationKind {
    /// Stable storage spelling; matches the recorded vocabulary.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::User => "user",
            Self::Cli => "cli",
            Self::Watcher => "watcher",
        }
    }
}

/// Reported state of one running agent.
///
/// Only states a tool can actually report are listed. There is no "probably
/// working" value: if a tool cannot say, it reports nothing and the last known
/// state stays as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RunState {
    /// The agent is producing work.
    Working,
    /// The agent is waiting for input or for another agent.
    Waiting,
    /// The agent is running tests or a build.
    Testing,
    /// The agent is reviewing or reading.
    Reviewing,
    /// The agent finished its task.
    Completed,
    /// The agent or the integration reported a failure.
    Error,
}

impl RunState {
    /// Stable storage and wire spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Testing => "testing",
            Self::Reviewing => "reviewing",
            Self::Completed => "completed",
            Self::Error => "error",
        }
    }

    /// Parses the storage spelling.
    pub fn parse(value: &str) -> CoreResult<Self> {
        match value {
            "working" => Ok(Self::Working),
            "waiting" => Ok(Self::Waiting),
            "testing" => Ok(Self::Testing),
            "reviewing" => Ok(Self::Reviewing),
            "completed" => Ok(Self::Completed),
            "error" => Ok(Self::Error),
            other => Err(CoreError::invalid_input(format!(
                "unknown run state: {other}"
            ))),
        }
    }
}

/// Token accounting reported by a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct UsageReport {
    /// Tokens sent to the model.
    pub input_tokens: u64,
    /// Tokens produced by the model.
    pub output_tokens: u64,
}

impl UsageReport {
    /// Creates a usage report.
    pub const fn new(input_tokens: u64, output_tokens: u64) -> Self {
        Self {
            input_tokens,
            output_tokens,
        }
    }
}

/// The adapter's own identifier of one session or run.
///
/// Two tools may both use `"1"` for their first session; the reference is only
/// unique together with the tool and its instance, which is how the ingest layer
/// scopes it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionRef(String);

impl SessionRef {
    /// Validates and creates a session reference.
    pub fn new(value: impl AsRef<str>) -> CoreResult<Self> {
        let value = value.as_ref().trim();
        if value.is_empty() {
            return Err(CoreError::invalid_input(
                "session reference must not be empty",
            ));
        }
        if value.chars().count() > MAX_REFERENCE_LENGTH {
            return Err(CoreError::invalid_input(format!(
                "session reference must be at most {MAX_REFERENCE_LENGTH} characters"
            )));
        }
        if value.chars().any(|character| character.is_control()) {
            return Err(CoreError::invalid_input(
                "session reference must not contain control characters",
            ));
        }
        Ok(Self(value.to_owned()))
    }

    /// Returns the reference as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One file an adapter observed, as a project-relative path.
///
/// The path is normalized on construction. The content is never carried: the
/// ingest layer reads the file under its own safety rules.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObservedFile {
    path: PathBuf,
}

impl ObservedFile {
    /// Validates and creates an observed file path.
    pub fn new(path: impl AsRef<std::path::Path>) -> CoreResult<Self> {
        Ok(Self {
            path: normalize_relative(path.as_ref())?,
        })
    }

    /// Project-relative, normalized path.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

/// What happened, expressed in tool-neutral terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdapterEventKind {
    /// A session started.
    SessionStarted {
        /// Agent that owns the session, when reported.
        agent: Option<AgentIdentity>,
        /// Task or ticket the session works on, when reported.
        task_ref: Option<String>,
        /// Parent session, for a sub-agent run.
        parent: Option<SessionRef>,
    },
    /// A session ended; its last activity time is the event time.
    SessionEnded,
    /// An operation started or happened outside any tracked change.
    OperationRecorded(OperationObservation),
    /// An operation produced changes in the working tree.
    ChangesObserved {
        /// The operation that caused the changes.
        operation: OperationObservation,
        /// The files it touched.
        files: Vec<ObservedFile>,
    },
    /// The agent switched model, provider or router.
    ModelChanged(ModelContext),
    /// The agent role changed, for example when an orchestrator hands over.
    AgentChanged(AgentIdentity),
    /// The reported run state of the agent changed.
    RunStateChanged(RunState),
    /// The tool reported token usage for the current segment.
    UsageReported(UsageReport),
}

/// One operation reported by an adapter.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct OperationObservation {
    /// How the operation came to be.
    pub kind: OperationKind,
    /// User instruction that triggered it, when reported.
    pub instruction: Option<String>,
    /// The adapter's own identifier for the operation.
    pub external_ref: Option<String>,
    /// Idempotency key for the reported change.
    ///
    /// A retried delivery with the same key is recorded once. The key is scoped
    /// to the project, so two projects may reuse one adapter's numbering.
    pub dedup_key: Option<String>,
    /// Router, provider and model in use for this operation.
    pub model: ModelContext,
    /// Time range the operation was active in, when the tool reports one.
    ///
    /// `None` means "not reported": the event then carries no correlation
    /// evidence, and the ingest layer records no attribution from it. A window
    /// is never derived from the delivery time, because a late delivery would
    /// then describe a range the operation never ran in.
    pub window: Option<TimeWindow>,
}

/// One event submitted by an integration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterEvent {
    /// Tool that produced the event and how reliable it is.
    pub context: ToolEventContext,
    /// Project the event belongs to.
    pub project: ProjectId,
    /// The adapter's session reference.
    pub session: SessionRef,
    /// When the tool observed the event.
    pub at: Timestamp,
    /// What happened.
    pub kind: AdapterEventKind,
}

/// Tool, instance and attribution of an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolEventContext {
    /// Tool key.
    pub tool: ToolKey,
    /// Tool instance, when the adapter has one.
    pub instance: Option<ToolInstanceKey>,
    /// Where the attribution came from.
    pub attribution: Attribution,
}

impl AdapterEvent {
    /// Creates an event.
    pub fn new(
        context: ToolEventContext,
        project: ProjectId,
        session: SessionRef,
        at: Timestamp,
        kind: AdapterEventKind,
    ) -> Self {
        Self {
            context,
            project,
            session,
            at,
            kind,
        }
    }

    /// Validates the parts that are not already validated by construction.
    ///
    /// The constructors of the payload types validate their own values; this
    /// method covers cross-field rules, so an adapter cannot submit an event the
    /// ingest layer would have to partially reject.
    pub fn validate(&self) -> CoreResult<()> {
        match &self.kind {
            AdapterEventKind::ChangesObserved { operation, files } => {
                if files.is_empty() {
                    return Err(CoreError::invalid_input(
                        "a change event must report at least one file",
                    ));
                }
                if files.len() > MAX_EVENT_FILES {
                    return Err(CoreError::invalid_input(format!(
                        "a change event may report at most {MAX_EVENT_FILES} files, got {}",
                        files.len()
                    )));
                }
                validate_optional_reference(
                    operation.external_ref.as_deref(),
                    "operation reference",
                )?;
                validate_optional_reference(operation.dedup_key.as_deref(), "deduplication key")?;
            }
            AdapterEventKind::OperationRecorded(operation) => {
                validate_optional_reference(
                    operation.external_ref.as_deref(),
                    "operation reference",
                )?;
                validate_optional_reference(operation.dedup_key.as_deref(), "deduplication key")?;
                // A window drives correlation, so an unusable one is rejected
                // here instead of being silently ignored by the ingest layer.
                if let Some(window) = &operation.window {
                    window.validate()?;
                }
            }
            AdapterEventKind::SessionStarted { task_ref, .. } => {
                validate_optional_reference(task_ref.as_deref(), "task reference")?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn validate_optional_reference(value: Option<&str>, what: &str) -> CoreResult<()> {
    if let Some(value) = value {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(CoreError::invalid_input(format!(
                "{what} must not be empty when provided"
            )));
        }
        if trimmed.chars().count() > MAX_REFERENCE_LENGTH {
            return Err(CoreError::invalid_input(format!(
                "{what} must be at most {MAX_REFERENCE_LENGTH} characters"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integration::identity::AttributionConfidence;

    fn context() -> ToolEventContext {
        ToolEventContext {
            tool: ToolKey::new("opencode").unwrap(),
            instance: Some(ToolInstanceKey::new("workspace-1").unwrap()),
            attribution: Attribution::new("opencode.plugin", AttributionConfidence::Reported)
                .unwrap(),
        }
    }

    fn event(kind: AdapterEventKind) -> AdapterEvent {
        AdapterEvent::new(
            context(),
            ProjectId::new(1).unwrap(),
            SessionRef::new("session-1").unwrap(),
            Timestamp::from_millis(1_000).unwrap(),
            kind,
        )
    }

    #[test]
    fn change_events_require_at_least_one_file() {
        let error = event(AdapterEventKind::ChangesObserved {
            operation: OperationObservation::default(),
            files: Vec::new(),
        })
        .validate()
        .expect_err("empty change must be rejected");
        assert!(error.to_string().contains("at least one file"));
    }

    #[test]
    fn change_events_are_bounded() {
        let files = (0..=MAX_EVENT_FILES)
            .map(|index| ObservedFile::new(format!("src/file-{index}.rs")).unwrap())
            .collect();
        let error = event(AdapterEventKind::ChangesObserved {
            operation: OperationObservation::default(),
            files,
        })
        .validate()
        .expect_err("oversized change must be rejected");
        assert!(error.to_string().contains("at most"));
    }

    #[test]
    fn file_paths_are_normalized_and_must_stay_inside_the_project() {
        assert_eq!(
            ObservedFile::new("./src/lib.rs").unwrap().path(),
            std::path::Path::new("src/lib.rs")
        );
        assert!(ObservedFile::new("../outside.rs").is_err());
        assert!(ObservedFile::new("/absolute.rs").is_err());
    }

    #[test]
    fn session_references_are_validated() {
        assert_eq!(SessionRef::new(" abc ").unwrap().as_str(), "abc");
        assert!(SessionRef::new("").is_err());
        assert!(SessionRef::new("bad\nref").is_err());
    }

    #[test]
    fn blank_optional_references_are_rejected() {
        let error = event(AdapterEventKind::OperationRecorded(OperationObservation {
            dedup_key: Some("   ".to_string()),
            ..OperationObservation::default()
        }))
        .validate()
        .expect_err("blank dedup key must be rejected");
        assert!(error.to_string().contains("deduplication key"));
    }

    #[test]
    fn run_states_round_trip_through_storage_text() {
        for state in [
            RunState::Working,
            RunState::Waiting,
            RunState::Testing,
            RunState::Reviewing,
            RunState::Completed,
            RunState::Error,
        ] {
            assert_eq!(RunState::parse(state.as_str()).unwrap(), state);
        }
        assert!(RunState::parse("vibing").is_err());
    }

    fn window(start: i64, end: i64) -> CoreResult<TimeWindow> {
        TimeWindow::new(
            Timestamp::from_millis(start).expect("start"),
            Timestamp::from_millis(end).expect("end"),
        )
    }

    #[test]
    fn a_window_must_start_before_it_ends() {
        let error = window(2_000, 1_000).expect_err("an inverted window is refused");
        assert!(error.to_string().contains("start before it ends"));
        assert_eq!(
            window(1_000, 1_000)
                .expect("a zero-length window is valid")
                .duration_millis(),
            0
        );
    }

    #[test]
    fn a_window_is_bounded_so_it_cannot_poison_correlation() {
        assert!(window(1_000, 1_000 + MAX_OPERATION_WINDOW_MILLIS).is_ok());
        let error = window(1_000, 2_000 + MAX_OPERATION_WINDOW_MILLIS)
            .expect_err("an over-long window is refused, not clamped");
        assert!(error.to_string().contains("may cover at most"));
    }

    #[test]
    fn a_window_must_report_a_real_time() {
        let error = window(0, 1_000).expect_err("the epoch is not a reported time");
        assert!(error.to_string().contains("real time"));
        let error = window(1_000, 0).expect_err("the epoch is not a reported time");
        assert!(error.to_string().contains("real time"));
    }

    #[test]
    fn operation_events_accept_a_valid_window_and_reject_an_invalid_one() {
        let accepted = event(AdapterEventKind::OperationRecorded(OperationObservation {
            window: Some(window(1_000, 2_000).expect("window")),
            ..OperationObservation::default()
        }));
        accepted.validate().expect("a valid window is accepted");

        // The test module is a child of the defining module, so it can build the
        // value the constructor would never produce. This is the only way an
        // adapter from another process could deliver a bad window.
        let rejected = event(AdapterEventKind::OperationRecorded(OperationObservation {
            window: Some(TimeWindow {
                start: Timestamp::from_millis(5_000).expect("start"),
                end: Timestamp::from_millis(1_000).expect("end"),
            }),
            ..OperationObservation::default()
        }));
        let error = rejected
            .validate()
            .expect_err("an inverted window is rejected at the boundary");
        assert!(error.to_string().contains("start before it ends"));
    }

    #[test]
    fn operation_kinds_match_the_recorded_vocabulary() {
        for (kind, expected) in [
            (OperationKind::Agent, "agent"),
            (OperationKind::User, "user"),
            (OperationKind::Cli, "cli"),
            (OperationKind::Watcher, "watcher"),
        ] {
            assert_eq!(kind.as_str(), expected);
        }
    }
}
