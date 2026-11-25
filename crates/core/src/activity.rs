// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: activity.rs
// Author: Ahmet Kiremitci
// Description: Paginated activity history query, row and page contracts

//! Contracts for the activity history view.
//!
//! The activity history lists tracked operations chronologically: one
//! [`ActivityEntry`] per recorded change set, without loading its file changes.
//! The detail of one entry is the full change set, which
//! [`crate::ChangeSet`] already describes.
//!
//! These types are plain data and deliberately carry no SQL or storage detail:
//! the storage backend validates and executes an [`ActivityQuery`], and the
//! desktop shell forwards the values it receives. Keeping them here means every
//! consumer shares one definition of the filter and pagination semantics.

use std::path::PathBuf;

use crate::clock::Timestamp;
use crate::error::{CoreError, CoreResult};
use crate::id::{ChangeSetId, OperationId, ProjectId, SessionId};

/// Filters and pagination window for the activity history.
///
/// All filters are optional and independent. The backend combines the filters
/// that are set with `AND`, so an entry must match every filter to be listed. A
/// query with no filter set describes the whole recorded history, across every
/// registered project.
///
/// Filter values are validated by the backend that executes the query, not by
/// this type: an empty agent name or an empty file filter is rejected with an
/// invalid-input error instead of silently matching everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityQuery {
    /// Restricts the history to one project.
    ///
    /// `None` browses every project, which is what the global activity screen
    /// uses before the user picks a project.
    pub project_id: Option<ProjectId>,
    /// Restricts the history to one agent.
    ///
    /// Matching is an exact, case-sensitive comparison with the session's
    /// recorded agent name, after trimming surrounding whitespace. `None` keeps
    /// the operations of every agent, including sessions recorded without an
    /// agent name.
    pub agent: Option<String>,
    /// Restricts the history to one provider.
    ///
    /// Matching is an exact, case-sensitive comparison with the provider
    /// recorded on the operation, after trimming surrounding whitespace. The
    /// provider is stored per operation, so a session that switched providers
    /// keeps both values. `None` keeps every provider, including operations
    /// recorded without one.
    pub provider: Option<String>,
    /// Restricts the history to one model.
    ///
    /// Matching is an exact, case-sensitive comparison with the model recorded
    /// on the operation, after trimming surrounding whitespace. `None` keeps
    /// every model, including operations recorded without one.
    pub model: Option<String>,
    /// Restricts the history to one task reference.
    ///
    /// Matching is an exact, case-sensitive comparison with the task reference
    /// recorded on the session, after trimming surrounding whitespace. `None`
    /// keeps every session, including those recorded without a task. The
    /// comparison is always scoped, so a filter alone spans each project's own
    /// task references and never merges two projects that reuse one reference.
    pub task_ref: Option<String>,
    /// Restricts the history to change sets that touched a matching file.
    ///
    /// The value is treated as a case-sensitive substring of a project-relative
    /// file path (the stored portable form, for example `src/lib.rs`), so a
    /// fragment such as `lib` or `src/comp` selects every change set that
    /// touched such a path. Input is normalized before matching: `./src/a.rs`
    /// and `src\a.rs` both become `src/a.rs`. `None` keeps every change set.
    pub file_path: Option<PathBuf>,
    /// Number of entries to skip before the first returned entry.
    ///
    /// Pagination is offset-based: page `n` (zero-based) uses
    /// `offset = n * limit`. An offset at or past the total count returns an
    /// empty page together with the real total, never an error.
    pub offset: u64,
    /// Maximum number of entries to return.
    ///
    /// `0` returns an empty page (the total is still reported), mirroring the
    /// other bounded listings. The backend clamps values that cannot be
    /// represented by SQLite instead of failing.
    pub limit: usize,
}

/// One row of the activity history: a recorded change set with its file counts.
///
/// The entry intentionally carries no file list. Loading the paths, their
/// before/after states and the resulting change kinds is the job of the change
/// set detail, which is a separate, bounded lookup for the entry the user
/// opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityEntry {
    change_set_id: ChangeSetId,
    project_id: ProjectId,
    session_id: SessionId,
    operation_id: OperationId,
    agent_name: Option<String>,
    created_at: Timestamp,
    file_count: usize,
    created_count: usize,
    modified_count: usize,
    deleted_count: usize,
}

impl ActivityEntry {
    /// Builds an activity entry from a stored row.
    ///
    /// The counts must agree with the recorded file changes: the three kinds
    /// partition the files, so their sum can never exceed [`Self::file_count`].
    /// An empty agent name is rejected because the history screen would render
    /// a blank option; a session without an agent uses `None` instead.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        change_set_id: ChangeSetId,
        project_id: ProjectId,
        session_id: SessionId,
        operation_id: OperationId,
        agent_name: Option<String>,
        created_at: Timestamp,
        file_count: usize,
        created_count: usize,
        modified_count: usize,
        deleted_count: usize,
    ) -> CoreResult<Self> {
        if let Some(agent_name) = &agent_name {
            if agent_name.trim().is_empty() {
                return Err(CoreError::invalid_input(
                    "activity entry agent name must not be empty",
                ));
            }
        }

        let classified = created_count
            .checked_add(modified_count)
            .and_then(|sum| sum.checked_add(deleted_count));
        if classified.is_none_or(|classified| classified > file_count) {
            return Err(CoreError::invalid_input(format!(
                "activity entry {change_set_id} classifies more files \
                 ({created_count} created, {modified_count} modified, \
                 {deleted_count} deleted) than it records ({file_count})"
            )));
        }

        Ok(Self {
            change_set_id,
            project_id,
            session_id,
            operation_id,
            agent_name,
            created_at,
            file_count,
            created_count,
            modified_count,
            deleted_count,
        })
    }

    /// Identifier of the recorded change set.
    pub fn change_set_id(&self) -> ChangeSetId {
        self.change_set_id
    }

    /// Project the change set belongs to.
    pub fn project_id(&self) -> ProjectId {
        self.project_id
    }

    /// Session that recorded the change set.
    pub fn session_id(&self) -> SessionId {
        self.session_id
    }

    /// Operation the change set describes.
    pub fn operation_id(&self) -> OperationId {
        self.operation_id
    }

    /// Agent name recorded on the session, when it has one.
    pub fn agent_name(&self) -> Option<&str> {
        self.agent_name.as_deref()
    }

    /// Time the change set was created.
    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }

    /// Number of files the change set touched.
    pub fn file_count(&self) -> usize {
        self.file_count
    }

    /// Number of files the change set created.
    pub fn created_count(&self) -> usize {
        self.created_count
    }

    /// Number of files the change set modified.
    pub fn modified_count(&self) -> usize {
        self.modified_count
    }

    /// Number of files the change set deleted.
    pub fn deleted_count(&self) -> usize {
        self.deleted_count
    }
}

/// One page of the activity history together with the total number of entries.
///
/// The total is the number of entries matching the query's filters, independent
/// of its pagination window. Returning it with the page keeps both values
/// consistent: the screen can render "21-40 of 312" without a second query that
/// might observe a different history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityPage {
    entries: Vec<ActivityEntry>,
    total: u64,
}

impl ActivityPage {
    /// Builds a page from its entries and the total match count.
    ///
    /// The total is a property of the filters, not of the window, so it must be
    /// at least as large as the page it describes.
    pub fn new(entries: Vec<ActivityEntry>, total: u64) -> CoreResult<Self> {
        if u64::try_from(entries.len()).map_or(true, |page| page > total) {
            return Err(CoreError::invalid_input(format!(
                "activity page holds {} entries but reports a total of {total}",
                entries.len()
            )));
        }
        Ok(Self { entries, total })
    }

    /// Entries in this page, newest first.
    pub fn entries(&self) -> &[ActivityEntry] {
        &self.entries
    }

    /// Consumes the page and returns its entries.
    pub fn into_entries(self) -> Vec<ActivityEntry> {
        self.entries
    }

    /// Number of entries matching the filters, across every page.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Number of entries in this page.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when this page holds no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Dimension an activity statistic is grouped by.
///
/// The dimensions are independent: one operation contributes to exactly one
/// bucket of each dimension, so the buckets of one dimension partition the
/// operations of the queried scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActivityDimension {
    /// The agent name recorded on the session.
    Agent,
    /// The provider recorded on the operation.
    Provider,
    /// The model recorded on the operation.
    Model,
    /// The task reference recorded on the session.
    Task,
}

impl ActivityDimension {
    /// Every dimension, in report order.
    pub const ALL: [Self; 4] = [Self::Agent, Self::Provider, Self::Model, Self::Task];

    /// Stable index of the dimension inside [`ActivityStats`].
    fn index(self) -> usize {
        match self {
            Self::Agent => 0,
            Self::Provider => 1,
            Self::Model => 2,
            Self::Task => 3,
        }
    }
}

/// One labelled bucket of the activity statistics.
///
/// The label is the exact recorded value. A record without a value is reported
/// as an unknown bucket ([`Self::label`] returns `None`) instead of being folded
/// into a made-up label such as "unknown" or "default": the screen can render
/// those differently and a future label of the same text must not be confused
/// with them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityStatBucket {
    label: Option<String>,
    operation_count: usize,
    change_set_count: usize,
    file_count: usize,
}

impl ActivityStatBucket {
    /// Builds one bucket.
    ///
    /// A blank label is rejected: it would render as an empty option, and a
    /// record without a meaningful value belongs in the unknown bucket instead.
    pub fn new(
        label: Option<String>,
        operation_count: usize,
        change_set_count: usize,
        file_count: usize,
    ) -> CoreResult<Self> {
        if let Some(label) = &label {
            if label.trim().is_empty() {
                return Err(CoreError::invalid_input(
                    "activity statistic label must not be empty",
                ));
            }
        }

        Ok(Self {
            label,
            operation_count,
            change_set_count,
            file_count,
        })
    }

    /// Recorded label, or `None` when the records of this bucket carry no value.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// `true` when this bucket collects records without a recorded value.
    pub fn is_unknown(&self) -> bool {
        self.label.is_none()
    }

    /// Number of operations in this bucket.
    pub fn operation_count(&self) -> usize {
        self.operation_count
    }

    /// Number of change sets recorded by those operations.
    pub fn change_set_count(&self) -> usize {
        self.change_set_count
    }

    /// Number of file changes recorded by those change sets.
    pub fn file_count(&self) -> usize {
        self.file_count
    }
}

/// Aggregate activity counters for one scope.
///
/// The totals describe every operation matching the query; each dimension
/// reports its own buckets, ordered largest first with the unknown bucket last.
/// A bucket list may be shorter than the number of distinct labels when the
/// caller bounded it, so the totals are not the sum of the buckets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityStats {
    operation_count: usize,
    change_set_count: usize,
    file_count: usize,
    buckets: [Vec<ActivityStatBucket>; 4],
}

impl ActivityStats {
    /// Builds the statistics from the totals and one bucket list per dimension.
    ///
    /// The lists are indexed by [`ActivityDimension::ALL`] order: agents,
    /// providers, models and tasks.
    pub fn new(
        operation_count: usize,
        change_set_count: usize,
        file_count: usize,
        buckets: [Vec<ActivityStatBucket>; 4],
    ) -> Self {
        Self {
            operation_count,
            change_set_count,
            file_count,
            buckets,
        }
    }

    /// Number of operations in the scope.
    pub fn operation_count(&self) -> usize {
        self.operation_count
    }

    /// Number of change sets recorded by those operations.
    pub fn change_set_count(&self) -> usize {
        self.change_set_count
    }

    /// Number of file changes recorded by those change sets.
    pub fn file_count(&self) -> usize {
        self.file_count
    }

    /// Buckets of one dimension, largest first with the unknown bucket last.
    pub fn buckets(&self, dimension: ActivityDimension) -> &[ActivityStatBucket] {
        &self.buckets[dimension.index()]
    }

    /// Buckets grouped by agent name.
    pub fn agents(&self) -> &[ActivityStatBucket] {
        self.buckets(ActivityDimension::Agent)
    }

    /// Buckets grouped by provider.
    pub fn providers(&self) -> &[ActivityStatBucket] {
        self.buckets(ActivityDimension::Provider)
    }

    /// Buckets grouped by model.
    pub fn models(&self) -> &[ActivityStatBucket] {
        self.buckets(ActivityDimension::Model)
    }

    /// Buckets grouped by task reference.
    pub fn tasks(&self) -> &[ActivityStatBucket] {
        self.buckets(ActivityDimension::Task)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timestamp() -> Timestamp {
        Timestamp::from_millis(1_000).expect("valid timestamp")
    }

    fn entry(
        file_count: usize,
        created: usize,
        modified: usize,
        deleted: usize,
    ) -> CoreResult<ActivityEntry> {
        ActivityEntry::new(
            ChangeSetId::new(1).expect("id"),
            ProjectId::new(1).expect("id"),
            SessionId::new(1).expect("id"),
            OperationId::new(1).expect("id"),
            Some("codex".to_string()),
            timestamp(),
            file_count,
            created,
            modified,
            deleted,
        )
    }

    #[test]
    fn query_defaults_browse_everything_from_the_first_row() {
        let query = ActivityQuery::default();
        assert_eq!(query.project_id, None);
        assert_eq!(query.agent, None);
        assert_eq!(query.file_path, None);
        assert_eq!(query.offset, 0);
        assert_eq!(query.limit, 0);
    }

    #[test]
    fn entries_expose_their_stored_values() {
        let entry = entry(3, 1, 1, 1).expect("valid entry");
        assert_eq!(entry.change_set_id().get(), 1);
        assert_eq!(entry.project_id().get(), 1);
        assert_eq!(entry.session_id().get(), 1);
        assert_eq!(entry.operation_id().get(), 1);
        assert_eq!(entry.agent_name(), Some("codex"));
        assert_eq!(entry.created_at(), timestamp());
        assert_eq!(entry.file_count(), 3);
        assert_eq!(entry.created_count(), 1);
        assert_eq!(entry.modified_count(), 1);
        assert_eq!(entry.deleted_count(), 1);
    }

    #[test]
    fn entries_reject_more_classified_files_than_recorded_and_blank_agents() {
        assert!(entry(1, 1, 1, 0).is_err());
        assert_eq!(entry(3, 1, 1, 1).expect("valid").file_count(), 3);

        let blank = ActivityEntry::new(
            ChangeSetId::new(1).expect("id"),
            ProjectId::new(1).expect("id"),
            SessionId::new(1).expect("id"),
            OperationId::new(1).expect("id"),
            Some("  ".to_string()),
            timestamp(),
            1,
            1,
            0,
            0,
        );
        assert!(blank.is_err());
    }

    #[test]
    fn pages_report_entries_and_total() {
        let page = ActivityPage::new(vec![entry(1, 1, 0, 0).expect("entry")], 7).expect("page");
        assert_eq!(page.len(), 1);
        assert!(!page.is_empty());
        assert_eq!(page.total(), 7);
        assert_eq!(page.entries().len(), 1);
        assert_eq!(page.into_entries().len(), 1);

        let empty = ActivityPage::new(Vec::new(), 0).expect("empty page");
        assert!(empty.is_empty());
        assert_eq!(empty.total(), 0);

        assert!(ActivityPage::new(vec![entry(1, 1, 0, 0).expect("entry")], 0).is_err());
    }

    #[test]
    fn tracking_filters_default_to_unfiltered() {
        let query = ActivityQuery::default();
        assert_eq!(query.provider, None);
        assert_eq!(query.model, None);
        assert_eq!(query.task_ref, None);
    }

    #[test]
    fn stat_buckets_report_unknown_instead_of_a_guessed_label() {
        let known = ActivityStatBucket::new(Some("codex".to_string()), 3, 2, 5).expect("bucket");
        assert_eq!(known.label(), Some("codex"));
        assert!(!known.is_unknown());
        assert_eq!(known.operation_count(), 3);
        assert_eq!(known.change_set_count(), 2);
        assert_eq!(known.file_count(), 5);

        let unknown = ActivityStatBucket::new(None, 1, 1, 1).expect("unknown bucket");
        assert_eq!(unknown.label(), None);
        assert!(unknown.is_unknown());

        // A blank label would render as an empty option; it belongs in the
        // unknown bucket, so it is rejected instead of being stored.
        assert!(ActivityStatBucket::new(Some("  ".to_string()), 0, 0, 0).is_err());
        assert!(ActivityStatBucket::new(Some(String::new()), 0, 0, 0).is_err());
    }

    #[test]
    fn stats_expose_every_dimension_and_the_totals() {
        let agent =
            vec![ActivityStatBucket::new(Some("codex".to_string()), 2, 2, 3).expect("bucket")];
        let provider = vec![
            ActivityStatBucket::new(Some("openai".to_string()), 1, 1, 2).expect("bucket"),
            ActivityStatBucket::new(None, 1, 1, 1).expect("bucket"),
        ];
        let model = Vec::new();
        let task =
            vec![ActivityStatBucket::new(Some("AG-1".to_string()), 2, 2, 3).expect("bucket")];

        let stats = ActivityStats::new(2, 2, 3, [agent, provider, model, task]);
        assert_eq!(stats.operation_count(), 2);
        assert_eq!(stats.change_set_count(), 2);
        assert_eq!(stats.file_count(), 3);
        assert_eq!(stats.agents().len(), 1);
        assert_eq!(stats.providers().len(), 2);
        assert!(stats.models().is_empty());
        assert_eq!(stats.tasks()[0].label(), Some("AG-1"));

        // `buckets` selects the same list as the named accessor.
        for dimension in ActivityDimension::ALL {
            let expected = match dimension {
                ActivityDimension::Agent => stats.agents().len(),
                ActivityDimension::Provider => stats.providers().len(),
                ActivityDimension::Model => stats.models().len(),
                ActivityDimension::Task => stats.tasks().len(),
            };
            assert_eq!(stats.buckets(dimension).len(), expected);
        }
    }
}
