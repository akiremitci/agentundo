// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: activity.rs
// Author: Ahmet Kiremitci
// Description: Activity history IPC commands backed by the storage query API

//! Activity history IPC surface.
//!
//! The screen never sees Rust domain types: every command validates its
//! request, calls the public activity query of `agentundo-storage` and projects
//! the result into a camelCase DTO that mirrors `ui/src/ipc/types.ts`.
//!
//! The backend does all filtering and paging. A request describes one window of
//! the history, so the screen can never accidentally load the whole journal:
//! `limit` is bounded and `total` comes with the page, which lets the UI render
//! "showing 1-50 of 312" without a second, possibly inconsistent query.
//!
//! These commands are synchronous, like the project registry commands: the
//! storage calls are short, bounded reads and hold no lock across IPC calls.
//!
//! The activity entry itself carries the change set context only: the provider
//! and model are recorded on the operation and the task reference on the
//! session. The page projection therefore reads those values through the public
//! storage API for the bounded page it just loaded, instead of widening the
//! history query or guessing a value the backend never recorded.

use std::collections::BTreeMap;
use std::path::PathBuf;

use agentundo_core::path::to_portable_string;
use agentundo_core::{
    ActivityEntry, ActivityPage, ActivityQuery, ChangeSet, ChangeSetId, FileChange, ProjectId,
};
use agentundo_storage::Storage;
use serde::{Deserialize, Serialize};

use crate::state::AppState;

/// Page size used when a request asks for `0` entries.
const DEFAULT_ACTIVITY_LIMIT: usize = 50;
/// Hard upper bound of one page, so a bad limit cannot load the whole journal.
const MAX_ACTIVITY_LIMIT: usize = 200;

/// Filters and pagination window of an activity history request.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityRequestDto {
    /// Restricts the history to one project; `null` browses every project.
    pub project_id: Option<i64>,
    /// Restricts the history to one agent; `null` keeps every agent.
    ///
    /// A blank or whitespace-only value is treated as `null`, not as an error:
    /// the screen never sends blanks, and forwarding one would turn an empty
    /// text field into a backend failure the user cannot explain.
    pub agent: Option<String>,
    /// Restricts the history to one provider; `null` keeps every provider.
    ///
    /// Matching is an exact, case-sensitive comparison with the provider recorded
    /// on the operation, after trimming. The provider lives on the operation, so
    /// a session that switched providers keeps both values. Blank values are
    /// treated like `agent`.
    pub provider: Option<String>,
    /// Restricts the history to one model; `null` keeps every model.
    ///
    /// Matching is an exact, case-sensitive comparison with the model recorded on
    /// the operation, after trimming. Blank values are treated like `agent`.
    pub model: Option<String>,
    /// Restricts the history to one task reference; `null` keeps every task.
    ///
    /// The storage query scopes the comparison to the project, so two projects
    /// that reuse one reference never merge. Blank values are treated like
    /// `agent`.
    pub task_ref: Option<String>,
    /// Case-sensitive substring of a project-relative file path; `null` keeps
    /// every change set. Blank values are treated like `agent`.
    ///
    /// The backend normalizes the value (`\` separators, `./` components), so
    /// the desktop shell only trims it.
    pub file_path: Option<String>,
    /// Number of entries to skip. Any `u64`; an offset past the end returns an
    /// empty page with the real total instead of an error.
    pub offset: u64,
    /// Requested page size. `0` uses [`DEFAULT_ACTIVITY_LIMIT`]; larger values
    /// are clamped to [`MAX_ACTIVITY_LIMIT`].
    pub limit: usize,
}

/// One recorded change set as listed by the activity history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEntryDto {
    /// Identifier of the recorded change set; the key of the detail lookup.
    pub change_set_id: i64,
    /// Project the change set belongs to.
    pub project_id: i64,
    /// Session that recorded the change set.
    pub session_id: i64,
    /// Agent operation the change set describes.
    ///
    /// This is the agent's operation record, not a recovery journal operation.
    pub operation_id: i64,
    /// Agent recorded on the session, when the session has one.
    pub agent_name: Option<String>,
    /// Provider recorded on the operation, when one was recorded.
    ///
    /// The value is forwarded exactly as stored; the screen decides how to render
    /// it. `null` means "not recorded", never "recorded as empty".
    pub provider: Option<String>,
    /// Model recorded on the operation, when one was recorded.
    pub model: Option<String>,
    /// Task reference recorded on the session, when one was recorded.
    pub task_ref: Option<String>,
    /// Creation time of the change set as an RFC 3339 UTC string.
    pub created_at: String,
    /// Number of files the change set touched.
    pub file_count: usize,
    /// Number of files the change set created.
    pub created_count: usize,
    /// Number of files the change set modified.
    pub modified_count: usize,
    /// Number of files the change set deleted.
    pub deleted_count: usize,
}

impl ActivityEntryDto {
    /// Projects one stored entry together with the tracking values recorded on
    /// its operation and session.
    fn from_entry(
        entry: &ActivityEntry,
        provider: Option<String>,
        model: Option<String>,
        task_ref: Option<String>,
    ) -> Self {
        Self {
            change_set_id: entry.change_set_id().get(),
            project_id: entry.project_id().get(),
            session_id: entry.session_id().get(),
            operation_id: entry.operation_id().get(),
            agent_name: entry.agent_name().map(str::to_owned),
            provider,
            model,
            task_ref,
            created_at: entry.created_at().to_rfc3339(),
            file_count: entry.file_count(),
            created_count: entry.created_count(),
            modified_count: entry.modified_count(),
            deleted_count: entry.deleted_count(),
        }
    }
}

/// One page of the activity history plus the total number of matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityPageDto {
    /// Entries of this page, newest first.
    pub entries: Vec<ActivityEntryDto>,
    /// Number of entries matching the filters, across every page.
    pub total: u64,
}

/// One changed file of a change set, as shown in the detail panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityFileDto {
    /// Project-relative portable path, for example `src/lib.rs`.
    pub path: String,
    /// `created`, `modified` or `deleted`.
    pub kind: String,
    /// Permission bits recorded before the change; `null` for a file that did
    /// not exist before, or for legacy data whose bits were never stored.
    pub before_mode: Option<u32>,
    /// Permission bits recorded after the change; `null` mirrors `before_mode`.
    pub after_mode: Option<u32>,
    /// Size in bytes before the change; `null` when the file did not exist.
    pub before_size: Option<u64>,
    /// Size in bytes after the change; `null` when the file did not exist.
    pub after_size: Option<u64>,
}

impl From<&FileChange> for ActivityFileDto {
    fn from(change: &FileChange) -> Self {
        Self {
            path: to_portable_string(change.path()),
            kind: change.kind().as_str().to_owned(),
            before_mode: change.before().and_then(|state| state.recorded_mode()),
            after_mode: change.after().and_then(|state| state.recorded_mode()),
            before_size: change.before().map(|state| state.size),
            after_size: change.after().map(|state| state.size),
        }
    }
}

/// Full detail of one activity entry: its context and every changed file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityChangeSetDto {
    /// Identifier of the change set.
    pub change_set_id: i64,
    /// Project the change set belongs to.
    pub project_id: i64,
    /// Session that recorded the change set.
    pub session_id: i64,
    /// Agent operation the change set describes.
    pub operation_id: i64,
    /// Creation time of the change set as an RFC 3339 UTC string.
    pub created_at: String,
    /// Every changed file, in the order the change set recorded them.
    pub files: Vec<ActivityFileDto>,
}

impl ActivityChangeSetDto {
    /// Projects a stored change set; the identifier comes from the row lookup,
    /// because a change set loaded from storage always carries one.
    fn from_change_set(change_set_id: i64, change_set: &ChangeSet) -> Self {
        Self {
            change_set_id,
            project_id: change_set.project().get(),
            session_id: change_set.session().get(),
            operation_id: change_set.operation().get(),
            created_at: change_set.created_at().to_rfc3339(),
            files: change_set
                .changes()
                .iter()
                .map(ActivityFileDto::from)
                .collect(),
        }
    }
}

/// Reads one page of the recorded activity history, newest first.
#[tauri::command]
pub fn activity_page(
    state: tauri::State<'_, AppState>,
    request: ActivityRequestDto,
) -> Result<ActivityPageDto, String> {
    page_for(state.storage()?, &request)
}

/// Reads the context and changed files of one recorded change set.
#[tauri::command]
pub fn activity_detail(
    state: tauri::State<'_, AppState>,
    change_set_id: i64,
) -> Result<ActivityChangeSetDto, String> {
    detail_for(state.storage()?, change_set_id)
}

/// Lists the agent names recorded on sessions, for the filter dropdown.
#[tauri::command]
pub fn activity_agents(
    state: tauri::State<'_, AppState>,
    project_id: Option<i64>,
) -> Result<Vec<String>, String> {
    agents_for(state.storage()?, project_id)
}

/// Returns the bounded page size of a request.
///
/// `0` means "use the default page" instead of "return nothing", mirroring the
/// recovery history command; a value above the maximum is clamped so a buggy
/// caller cannot ask the database for the entire journal.
fn page_limit(limit: usize) -> usize {
    match limit {
        0 => DEFAULT_ACTIVITY_LIMIT,
        value => value.min(MAX_ACTIVITY_LIMIT),
    }
}

/// Reads the page against an explicit storage handle.
fn page_for(storage: &Storage, request: &ActivityRequestDto) -> Result<ActivityPageDto, String> {
    let query = ActivityQuery {
        project_id: requested_project_id(request.project_id)?,
        agent: filter_text(request.agent.as_deref()),
        provider: filter_text(request.provider.as_deref()),
        model: filter_text(request.model.as_deref()),
        task_ref: filter_text(request.task_ref.as_deref()),
        file_path: filter_text(request.file_path.as_deref()).map(PathBuf::from),
        offset: request.offset,
        limit: page_limit(request.limit),
    };
    let page = storage
        .changes()
        .list_activity(&query)
        .map_err(|error| format!("cannot read the activity history: {error}"))?;

    page_dto(storage, &page)
}

/// Projects one page and attaches the tracking values of every entry.
///
/// The history query returns the change set context only. Provider and model are
/// read per operation and the task reference per session through the public
/// storage API; a task reference belongs to the session, so the entries of one
/// session share a single lookup. Both reads are primary-key lookups on a page
/// that is already bounded by [`MAX_ACTIVITY_LIMIT`], and a failed read is
/// reported instead of being flattened into "not recorded": an unavailable value
/// must never be presented as a value that was never stored.
fn page_dto(storage: &Storage, page: &ActivityPage) -> Result<ActivityPageDto, String> {
    let changes = storage.changes();
    let mut task_refs: BTreeMap<i64, Option<String>> = BTreeMap::new();
    let mut entries = Vec::with_capacity(page.entries().len());

    for entry in page.entries() {
        let recorded = changes
            .operation_model(entry.operation_id())
            .map_err(|error| {
                format!(
                    "cannot read the model of operation {}: {error}",
                    entry.operation_id().get()
                )
            })?;
        let (provider, model) = recorded
            .map(|record| (record.provider, record.model))
            .unwrap_or((None, None));

        let session_id = entry.session_id().get();
        let task_ref = match task_refs.get(&session_id) {
            Some(task_ref) => task_ref.clone(),
            None => {
                let task_ref = changes
                    .session_tracking(entry.session_id())
                    .map_err(|error| {
                        format!("cannot read the tracking of session {session_id}: {error}")
                    })?
                    .and_then(|record| record.task_ref);
                task_refs.insert(session_id, task_ref.clone());
                task_ref
            }
        };

        entries.push(ActivityEntryDto::from_entry(
            entry, provider, model, task_ref,
        ));
    }

    Ok(ActivityPageDto {
        entries,
        total: page.total(),
    })
}

/// Reads one change set against an explicit storage handle.
fn detail_for(storage: &Storage, change_set_id: i64) -> Result<ActivityChangeSetDto, String> {
    let id = parse_change_set_id(change_set_id)?;
    let change_set = storage
        .changes()
        .change_set(id)
        .map_err(|error| format!("cannot read the change set: {error}"))?
        .ok_or_else(|| format!("change set {change_set_id} was not recorded"))?;

    Ok(ActivityChangeSetDto::from_change_set(
        change_set_id,
        &change_set,
    ))
}

/// Lists the agent names against an explicit storage handle.
fn agents_for(storage: &Storage, project_id: Option<i64>) -> Result<Vec<String>, String> {
    storage
        .changes()
        .distinct_agent_names(requested_project_id(project_id)?)
        .map_err(|error| format!("cannot list the recorded agents: {error}"))
}

/// Validates an optional project filter.
///
/// An unknown but well-formed identifier simply matches nothing; only a value
/// that cannot be a stored identifier is rejected, because it can only come
/// from a broken caller.
fn requested_project_id(project_id: Option<i64>) -> Result<Option<ProjectId>, String> {
    project_id
        .map(|id| {
            ProjectId::new(id).map_err(|_| {
                format!("activity filter project id must be a positive identifier, got {id}")
            })
        })
        .transpose()
}

/// Validates a change set identifier.
fn parse_change_set_id(change_set_id: i64) -> Result<ChangeSetId, String> {
    ChangeSetId::new(change_set_id).map_err(|_| {
        format!("activity change set id must be a positive identifier, got {change_set_id}")
    })
}

/// Trims an optional text filter and drops blanks.
///
/// A blank filter is "no filter", matching the UI which never sends an empty
/// value. The storage backend rejects empty filters because they are a caller
/// bug there; the desktop shell resolves the ambiguity once, at the boundary.
fn filter_text(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use agentundo_core::{FileChange, FileState, ProjectRepository, SnapshotStore, Timestamp};
    use agentundo_storage::DataPaths;

    use super::*;

    /// Temporary directory that removes itself when the test ends.
    struct TestRoot {
        /// Directory removed when the fixture is dropped.
        path: PathBuf,
    }

    impl TestRoot {
        /// Creates a fresh, uniquely named directory for one test.
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "agentundo-ipc-activity-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("creates the temporary directory");
            Self { path }
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Real storage plus a registered project, with a deterministic clock.
    struct Fixture {
        /// Temporary directory owned by the fixture.
        _temp: TestRoot,
        /// Open storage handle.
        storage: Storage,
        /// Registered project identifier.
        project_id: i64,
        /// Next change set timestamp.
        next_millis: i64,
    }

    impl Fixture {
        /// Creates the data directory and registers one project.
        fn new(label: &str) -> Self {
            let temp = TestRoot::new(label);
            let root = temp.path.join("project");
            fs::create_dir_all(&root).expect("creates the project directory");
            let paths = DataPaths::from_root(temp.path.join("data")).expect("data paths");
            let storage = Storage::open(paths).expect("opens storage");
            let project = storage.projects().register(&root, None).expect("registers");
            Self {
                _temp: temp,
                storage,
                project_id: project.id.get(),
                next_millis: 1_000,
            }
        }

        /// Returns the registered project identifier as a core value.
        fn project(&self) -> ProjectId {
            ProjectId::new(self.project_id).expect("project id")
        }

        /// Stores `content` and returns the recorded state for it.
        fn state(&self, content: &[u8], mode: Option<u32>) -> FileState {
            let stored = self
                .storage
                .snapshots()
                .expect("opens the snapshot store")
                .store_bytes(content)
                .expect("stores the snapshot");
            let executable = mode.is_some_and(|mode| mode & 0o111 != 0);
            let state = FileState::new(stored.hash, stored.size, executable);
            match mode {
                Some(mode) => state.with_mode(mode),
                None => state,
            }
        }

        /// Records one change set for `agent` and returns its identifier.
        fn record(&mut self, agent: Option<&str>, changes: Vec<FileChange>) -> i64 {
            self.record_tracked(agent, None, None, None, changes)
        }

        /// Records one change set together with its tracking context.
        ///
        /// The task reference belongs to the session and the provider/model to
        /// the operation, exactly like the CLI records them.
        fn record_tracked(
            &mut self,
            agent: Option<&str>,
            task_ref: Option<&str>,
            provider: Option<&str>,
            model: Option<&str>,
            changes: Vec<FileChange>,
        ) -> i64 {
            let created_at = Timestamp::from_millis(self.next_millis).expect("timestamp");
            self.next_millis += 1_000;
            let project = self.project();
            let changes_repository = self.storage.changes();
            let session = changes_repository
                .record_session_with_tracking(project, agent, None, None, task_ref, created_at)
                .expect("records the session");
            let operation = changes_repository
                .record_operation_with_model(
                    session, "agent", "agent", None, provider, model, created_at,
                )
                .expect("records the operation");
            let change_set = ChangeSet::new(project, session, operation, created_at, changes)
                .expect("builds the change set");
            changes_repository
                .record_change_set(&change_set)
                .expect("records the change set")
                .get()
        }

        /// Builds a request with every filter unset.
        fn request(&self) -> ActivityRequestDto {
            ActivityRequestDto {
                project_id: None,
                agent: None,
                provider: None,
                model: None,
                task_ref: None,
                file_path: None,
                offset: 0,
                limit: 0,
            }
        }
    }

    /// Builds a change set with one created, one modified and one deleted file.
    fn mixed_changes(fixture: &Fixture) -> Vec<FileChange> {
        vec![
            FileChange::created("src/new.rs", fixture.state(b"new\n", Some(0o644)))
                .expect("created change"),
            FileChange::modified(
                "src/lib.rs",
                fixture.state(b"old\n", Some(0o600)),
                fixture.state(b"new content\n", Some(0o644)),
            )
            .expect("modified change"),
            FileChange::deleted("docs/old.md", fixture.state(b"gone\n", Some(0o644)))
                .expect("deleted change"),
        ]
    }

    #[test]
    fn page_round_trip_applies_the_filters_and_reports_the_total() {
        let mut fixture = Fixture::new("filters");
        let mixed = mixed_changes(&fixture);
        fixture.record(Some("codex"), mixed);

        let deleted = FileChange::deleted("docs/readme.md", fixture.state(b"readme\n", None))
            .expect("deleted change");
        fixture.record(Some("claude"), vec![deleted]);

        let page = page_for(&fixture.storage, &fixture.request()).expect("lists everything");
        assert_eq!(page.total, 2);
        assert_eq!(page.entries.len(), 2);
        // Newest first, and the counts partition the touched files.
        assert_eq!(page.entries[0].agent_name.as_deref(), Some("claude"));
        assert_eq!(page.entries[1].file_count, 3);
        assert_eq!(page.entries[1].created_count, 1);
        assert_eq!(page.entries[1].modified_count, 1);
        assert_eq!(page.entries[1].deleted_count, 1);

        let mut agent_filter = fixture.request();
        agent_filter.agent = Some("  codex  ".to_owned());
        let page = page_for(&fixture.storage, &agent_filter).expect("filters by agent");
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].file_count, 3);

        let mut file_filter = fixture.request();
        file_filter.file_path = Some("lib".to_owned());
        let page = page_for(&fixture.storage, &file_filter).expect("filters by file");
        assert_eq!(page.total, 1);
        assert_eq!(
            page.entries[0].created_count
                + page.entries[0].modified_count
                + page.entries[0].deleted_count,
            3
        );

        let mut missing = fixture.request();
        missing.project_id = Some(999);
        let page = page_for(&fixture.storage, &missing).expect("unknown project is empty");
        assert_eq!(page.total, 0);
        assert!(page.entries.is_empty());

        // An agent scoped to a project only sees that project's sessions.
        let mut scoped = fixture.request();
        scoped.project_id = Some(fixture.project_id);
        scoped.agent = Some("claude".to_owned());
        assert_eq!(
            page_for(&fixture.storage, &scoped).expect("scoped").total,
            1
        );
    }

    #[test]
    fn tracking_fields_are_reported_and_filterable() {
        let mut fixture = Fixture::new("tracking");
        let first = FileChange::created("src/a.rs", fixture.state(b"a\n", None)).expect("created");
        fixture.record_tracked(
            Some("codex"),
            Some("AG-1"),
            Some("openai"),
            Some("gpt-5"),
            vec![first],
        );
        let second = FileChange::created("src/b.rs", fixture.state(b"b\n", None)).expect("created");
        fixture.record_tracked(
            Some("claude"),
            Some("AG-2"),
            Some("anthropic"),
            Some("opus"),
            vec![second],
        );

        let page = page_for(&fixture.storage, &fixture.request()).expect("lists everything");
        assert_eq!(page.total, 2);
        // Newest first: the second record carries its own provider, model and task.
        assert_eq!(page.entries[0].provider.as_deref(), Some("anthropic"));
        assert_eq!(page.entries[0].model.as_deref(), Some("opus"));
        assert_eq!(page.entries[0].task_ref.as_deref(), Some("AG-2"));
        assert_eq!(page.entries[1].provider.as_deref(), Some("openai"));
        assert_eq!(page.entries[1].model.as_deref(), Some("gpt-5"));
        assert_eq!(page.entries[1].task_ref.as_deref(), Some("AG-1"));

        let mut by_provider = fixture.request();
        by_provider.provider = Some("  openai  ".to_owned());
        let page = page_for(&fixture.storage, &by_provider).expect("filters by provider");
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].model.as_deref(), Some("gpt-5"));

        let mut by_model = fixture.request();
        by_model.model = Some("  opus  ".to_owned());
        let page = page_for(&fixture.storage, &by_model).expect("filters by model");
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].task_ref.as_deref(), Some("AG-2"));

        let mut by_task = fixture.request();
        by_task.task_ref = Some("  AG-1  ".to_owned());
        let page = page_for(&fixture.storage, &by_task).expect("filters by task");
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].provider.as_deref(), Some("openai"));

        let mut unknown = fixture.request();
        unknown.task_ref = Some("AG-9".to_owned());
        assert_eq!(
            page_for(&fixture.storage, &unknown)
                .expect("unknown task is empty")
                .total,
            0
        );

        // A record without tracking keeps explicit nulls instead of a guessed
        // value, so the screen can tell "not recorded" from "recorded as empty".
        let plain = FileChange::created("src/c.rs", fixture.state(b"c\n", None)).expect("created");
        fixture.record(None, vec![plain]);
        let page = page_for(&fixture.storage, &fixture.request()).expect("lists everything");
        assert_eq!(page.entries[0].provider, None);
        assert_eq!(page.entries[0].model, None);
        assert_eq!(page.entries[0].task_ref, None);
    }

    #[test]
    fn page_can_be_advanced_without_repeating_rows() {
        let mut fixture = Fixture::new("paging");
        for index in 0..5 {
            let change = FileChange::created(
                format!("src/file-{index}.rs").as_str(),
                fixture.state(b"content\n", None),
            )
            .expect("created change");
            fixture.record(Some("codex"), vec![change]);
        }

        let mut request = fixture.request();
        request.limit = 2;
        let first = page_for(&fixture.storage, &request).expect("first page");
        assert_eq!(first.total, 5);
        assert_eq!(first.entries.len(), 2);

        request.offset = 2;
        let second = page_for(&fixture.storage, &request).expect("second page");
        assert_eq!(second.entries.len(), 2);

        request.offset = 4;
        let third = page_for(&fixture.storage, &request).expect("third page");
        assert_eq!(third.entries.len(), 1);
        assert_eq!(third.total, 5);

        let ids: Vec<i64> = first
            .entries
            .iter()
            .chain(second.entries.iter())
            .chain(third.entries.iter())
            .map(|entry| entry.change_set_id)
            .collect();
        let unique: std::collections::BTreeSet<i64> = ids.iter().copied().collect();
        assert_eq!(unique.len(), 5, "paging must not repeat rows");

        request.offset = 50;
        let past_end = page_for(&fixture.storage, &request).expect("offset past the end");
        assert!(past_end.entries.is_empty());
        assert_eq!(past_end.total, 5);
    }

    #[test]
    fn blank_filters_mean_no_filter_and_limits_are_bounded() {
        let mut fixture = Fixture::new("blanks");
        let change = FileChange::created("src/a.rs", fixture.state(b"a\n", None)).expect("created");
        fixture.record(Some("codex"), vec![change]);

        let mut blank = fixture.request();
        blank.agent = Some("   ".to_owned());
        blank.provider = Some(" ".to_owned());
        blank.model = Some("  ".to_owned());
        blank.task_ref = Some("\t".to_owned());
        blank.file_path = Some("\t".to_owned());
        let page = page_for(&fixture.storage, &blank).expect("blank filters are ignored");
        assert_eq!(page.total, 1);

        assert_eq!(page_limit(0), DEFAULT_ACTIVITY_LIMIT);
        assert_eq!(page_limit(1), 1);
        assert_eq!(page_limit(200), 200);
        assert_eq!(page_limit(10_000), MAX_ACTIVITY_LIMIT);

        // `0` is the documented "default page" value, so a request still works.
        let mut default_limit = fixture.request();
        default_limit.limit = 0;
        assert_eq!(
            page_for(&fixture.storage, &default_limit)
                .expect("default limit")
                .entries
                .len(),
            1
        );
    }

    #[test]
    fn detail_returns_every_file_with_its_kind() {
        let mut fixture = Fixture::new("detail");
        let mixed = mixed_changes(&fixture);
        let change_set_id = fixture.record(Some("codex"), mixed);

        let detail = detail_for(&fixture.storage, change_set_id).expect("reads the detail");
        assert_eq!(detail.change_set_id, change_set_id);
        assert_eq!(detail.project_id, fixture.project_id);
        assert!(detail.session_id > 0);
        assert!(detail.operation_id > 0);
        assert_eq!(detail.created_at, "1970-01-01T00:00:01.000Z");
        assert_eq!(detail.files.len(), 3);

        let created = &detail.files[0];
        assert_eq!(created.path, "src/new.rs");
        assert_eq!(created.kind, "created");
        assert_eq!(created.before_mode, None);
        assert_eq!(created.before_size, None);
        assert_eq!(created.after_mode, Some(0o644));

        let modified = &detail.files[1];
        assert_eq!(modified.path, "src/lib.rs");
        assert_eq!(modified.kind, "modified");
        assert_eq!(modified.before_mode, Some(0o600));
        assert_eq!(modified.after_mode, Some(0o644));
        assert_eq!(modified.before_size, Some(4));
        assert_eq!(modified.after_size, Some(12));

        let deleted = &detail.files[2];
        assert_eq!(deleted.path, "docs/old.md");
        assert_eq!(deleted.kind, "deleted");
        assert_eq!(deleted.after_mode, None);
        assert_eq!(deleted.after_size, None);
    }

    #[test]
    fn detail_maps_legacy_permission_bits_to_null() {
        let mut fixture = Fixture::new("legacy");
        let change = FileChange::modified(
            "src/legacy.rs",
            fixture.state(b"before\n", None),
            fixture.state(b"after\n", None),
        )
        .expect("modified change");
        let change_set_id = fixture.record(Some("codex"), vec![change]);

        let detail = detail_for(&fixture.storage, change_set_id).expect("reads the detail");
        let file = &detail.files[0];
        assert_eq!(file.before_mode, None);
        assert_eq!(file.after_mode, None);
        // Sizes are recorded for both sides; only the bits are legacy.
        assert_eq!(file.before_size, Some(7));
        assert_eq!(file.after_size, Some(6));

        let json = serde_json::to_value(file).expect("serialises");
        assert!(json["beforeMode"].is_null());
        assert!(json["afterMode"].is_null());
    }

    #[test]
    fn unknown_and_invalid_identifiers_are_readable_errors() {
        let fixture = Fixture::new("unknown");

        let unknown = detail_for(&fixture.storage, 999).expect_err("unknown change set");
        assert_eq!(unknown, "change set 999 was not recorded");

        let invalid = detail_for(&fixture.storage, 0).expect_err("invalid id");
        assert!(
            invalid.contains("must be a positive identifier"),
            "{invalid}"
        );

        let mut negative = fixture.request();
        negative.project_id = Some(-1);
        let error = page_for(&fixture.storage, &negative).expect_err("invalid project filter");
        assert!(error.contains("must be a positive identifier"), "{error}");

        let error = agents_for(&fixture.storage, Some(0)).expect_err("invalid agent filter");
        assert!(error.contains("must be a positive identifier"), "{error}");
    }

    #[test]
    fn agents_are_listed_for_the_whole_history_and_per_project() {
        let mut fixture = Fixture::new("agents");
        let a = FileChange::created("src/a.rs", fixture.state(b"a\n", None)).expect("created");
        fixture.record(Some("codex"), vec![a]);
        let b = FileChange::created("src/b.rs", fixture.state(b"b\n", None)).expect("created");
        fixture.record(Some("claude"), vec![b]);

        assert_eq!(
            agents_for(&fixture.storage, None).expect("lists agents"),
            vec!["claude".to_owned(), "codex".to_owned()]
        );
        assert_eq!(
            agents_for(&fixture.storage, Some(fixture.project_id)).expect("project agents"),
            vec!["claude".to_owned(), "codex".to_owned()]
        );
        assert!(agents_for(&fixture.storage, Some(999))
            .expect("unknown project")
            .is_empty());
    }

    /// Serialised keys of one DTO object, sorted so the comparison is stable and
    /// an added field can never hide behind the serialisation order.
    fn keys_of(value: &serde_json::Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("a serialised DTO is a JSON object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn dtos_use_the_frontend_field_names() {
        let mut fixture = Fixture::new("json");
        let mixed = mixed_changes(&fixture);
        let change_set_id = fixture.record(Some("codex"), mixed);

        let page = page_for(&fixture.storage, &fixture.request()).expect("page");
        let json = serde_json::to_value(&page).expect("serialises");
        assert_eq!(json["total"], 1);
        let entry = &json["entries"][0];
        assert_eq!(entry["changeSetId"], change_set_id);
        assert_eq!(entry["projectId"], fixture.project_id);
        assert_eq!(entry["agentName"], "codex");
        // Tracking is always emitted, even when it was never recorded, so the
        // wire contract stays `string | null` and only the value is nullable.
        assert!(entry["provider"].is_null());
        assert!(entry["model"].is_null());
        assert!(entry["taskRef"].is_null());
        assert!(entry.get("task_ref").is_none());
        assert_eq!(entry["createdAt"], "1970-01-01T00:00:01.000Z");
        assert_eq!(entry["fileCount"], 3);
        assert_eq!(entry["createdCount"], 1);
        assert_eq!(entry["modifiedCount"], 1);
        assert_eq!(entry["deletedCount"], 1);
        assert!(entry.get("change_set_id").is_none());
        assert!(entry.get("file_count").is_none());

        let detail = detail_for(&fixture.storage, change_set_id).expect("detail");
        let json = serde_json::to_value(&detail).expect("serialises");
        assert_eq!(json["changeSetId"], change_set_id);
        assert_eq!(json["sessionId"], detail.session_id);
        assert_eq!(json["operationId"], detail.operation_id);
        let file = &json["files"][0];
        assert_eq!(file["path"], "src/new.rs");
        assert_eq!(file["kind"], "created");
        assert!(file.get("before_size").is_none());
        assert!(file.get("afterMode").is_some());

        // The detail is a description, not a payload: it must never carry the
        // recorded content or its hash. An exact key set makes any such field —
        // `beforeHash`, `afterHash`, snapshot bytes — fail this test instead of
        // silently widening what the frontend receives.
        assert_eq!(
            keys_of(&json),
            vec![
                "changeSetId",
                "createdAt",
                "files",
                "operationId",
                "projectId",
                "sessionId",
            ]
        );
        let files = json["files"].as_array().expect("files is an array");
        assert_eq!(files.len(), 3);
        for file in files {
            assert_eq!(
                keys_of(file),
                vec![
                    "afterMode",
                    "afterSize",
                    "beforeMode",
                    "beforeSize",
                    "kind",
                    "path"
                ]
            );
        }
    }
}
