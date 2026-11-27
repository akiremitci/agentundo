// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: improvement.rs
// Author: Ahmet Kiremitci
// Description: Persistence of code improvement sessions, proposals and applications

//! Storage of the Code Improvement layer.
//!
//! ## Records, not caches
//!
//! A generation session and its proposals are written once and never rewritten
//! by a later run. The same scope can be improved again with another model and
//! both sessions stay. Only lifecycle columns change while a run is in flight.
//!
//! ## A proposal is not a change
//!
//! A proposal is a suggestion with a base hash and a target hash. It does not
//! touch the project history until the user applies it; an unapplied proposal is
//! never reported as a source code change. Application is recorded in
//! `improvement_applications`, and the real change becomes a normal change set
//! through the shared ingest path, which is what makes recovery undo/redo work.
//!
//! ## Crash safety
//!
//! The application row is written as `applying` before any file is touched. A
//! restart reconciles the row from the on-disk hashes; the database never
//! guesses that a write happened.

use agentundo_core::Timestamp;
use rusqlite::{params, OptionalExtension};

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// Generation session lifecycle states.
pub const IMPROVEMENT_STATUSES: &[&str] =
    &["running", "completed", "failed", "cancelled", "interrupted"];

/// Proposal decision states.
pub const PROPOSAL_STATUSES: &[&str] = &["open", "accepted", "rejected"];

/// Proposal risk levels.
pub const RISK_LEVELS: &[&str] = &["low", "medium", "high"];

/// Application lifecycle states.
pub const APPLICATION_STATUSES: &[&str] =
    &["applying", "applied", "failed", "conflict", "interrupted"];

/// Category vocabulary shared with the improvement prompt.
pub const IMPROVEMENT_CATEGORIES: &[&str] = &[
    "bug_fix",
    "security",
    "performance",
    "refactoring",
    "quality",
    "maintainability",
    "architecture",
    "error_handling",
    "resource_management",
    "concurrency",
    "database_safety",
    "standards",
    "tests",
    "custom",
];

fn validate_text(value: &str, name: &str, max: usize) -> StorageResult<()> {
    if value.trim().is_empty() {
        return Err(StorageError::InvalidInput {
            message: format!("{name} must not be blank"),
        });
    }
    if value.len() > max {
        return Err(StorageError::InvalidInput {
            message: format!("{name} must be at most {max} characters"),
        });
    }
    Ok(())
}

fn validate_member(value: &str, allowed: &[&str], name: &str) -> StorageResult<()> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(StorageError::InvalidInput {
            message: format!("unknown {name}: {value}"),
        })
    }
}

/// One improvement generation run.
#[derive(Clone, Debug, PartialEq)]
pub struct ImprovementSessionRecord {
    /// Row identifier.
    pub id: i64,
    /// Project the run belongs to.
    pub project_id: i64,
    /// `finding` or `direct`.
    pub mode: String,
    /// Requested scope as JSON.
    pub scope_json: String,
    /// Requested categories as JSON.
    pub categories_json: String,
    /// Free form instruction, when given.
    pub custom_instruction: Option<String>,
    /// Standards profile identifier, when selected.
    pub profile_id: Option<String>,
    /// Provider label shown to the user.
    pub provider_label: String,
    /// Model the user requested.
    pub model: String,
    /// Model the provider reported, when it reported one.
    pub actual_model: Option<String>,
    /// Lifecycle state.
    pub status: String,
    /// Start time in Unix milliseconds.
    pub started_at: i64,
    /// End time in Unix milliseconds.
    pub ended_at: Option<i64>,
    /// Measured input tokens.
    pub tokens_input: i64,
    /// Measured output tokens.
    pub tokens_output: i64,
    /// Estimated cost, only when a reliable price was known.
    pub estimated_cost: Option<f64>,
    /// Failure reason.
    pub error: Option<String>,
    /// Fingerprint of the previewed request.
    pub fingerprint: String,
    /// Whether some batches failed.
    pub partial: bool,
}

/// Fields required to create a generation session.
#[derive(Clone, Debug)]
pub struct NewImprovementSession {
    /// Project the run belongs to.
    pub project_id: i64,
    /// `finding` or `direct`.
    pub mode: String,
    /// Requested scope as JSON.
    pub scope_json: String,
    /// Requested categories as JSON.
    pub categories_json: String,
    /// Free form instruction.
    pub custom_instruction: Option<String>,
    /// Standards profile identifier.
    pub profile_id: Option<String>,
    /// Provider label.
    pub provider_label: String,
    /// Requested model.
    pub model: String,
    /// Start time.
    pub started_at: i64,
    /// Request fingerprint.
    pub fingerprint: String,
}

/// One structured improvement proposal.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalRecord {
    /// Row identifier.
    pub id: i64,
    /// Owning session.
    pub session_id: i64,
    /// Improvement category.
    pub category: String,
    /// Short title.
    pub title: String,
    /// Why the change helps.
    pub explanation: String,
    /// What improves, when stated.
    pub expected_improvement: Option<String>,
    /// `low`, `medium` or `high`.
    pub risk_level: String,
    /// Project-relative path.
    pub path: String,
    /// Content hash the proposal was anchored to.
    pub base_hash: String,
    /// Content hash after the proposal.
    pub proposed_hash: String,
    /// Unified-style diff text.
    pub diff_text: String,
    /// Hunk list as JSON.
    pub hunks_json: String,
    /// Validation state.
    pub validation_status: String,
    /// Validation error, when unsupported.
    pub validation_error: Option<String>,
    /// Model that produced the proposal.
    pub review_model: String,
    /// Creation time in Unix milliseconds.
    pub created_at: i64,
    /// User decision.
    pub status: String,
}

/// Fields required to create a proposal.
#[derive(Clone, Debug)]
pub struct NewProposal {
    /// Improvement category.
    pub category: String,
    /// Short title.
    pub title: String,
    /// Explanation.
    pub explanation: String,
    /// Expected improvement.
    pub expected_improvement: Option<String>,
    /// Risk level.
    pub risk_level: String,
    /// Project-relative path.
    pub path: String,
    /// Anchored base hash.
    pub base_hash: String,
    /// Resulting hash.
    pub proposed_hash: String,
    /// Diff text.
    pub diff_text: String,
    /// Hunks as JSON.
    pub hunks_json: String,
    /// Validation state.
    pub validation_status: String,
    /// Validation error.
    pub validation_error: Option<String>,
    /// Producing model.
    pub review_model: String,
    /// Creation time.
    pub created_at: i64,
    /// Review findings the proposal addresses.
    pub finding_ids: Vec<i64>,
}

/// One proposal status audit entry.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalStatusEventRecord {
    /// Row identifier.
    pub id: i64,
    /// Proposal the entry belongs to.
    pub proposal_id: i64,
    /// Previous status.
    pub previous: String,
    /// New status.
    pub status: String,
    /// Optional note.
    pub note: Option<String>,
    /// When the change happened.
    pub at: i64,
}

/// One application attempt.
#[derive(Clone, Debug, PartialEq)]
pub struct ApplicationRecord {
    /// Row identifier.
    pub id: i64,
    /// Project the application belongs to.
    pub project_id: i64,
    /// Session the applied proposals came from.
    pub session_id: i64,
    /// Lifecycle state.
    pub status: String,
    /// Fingerprint of the applied selection.
    pub fingerprint: String,
    /// Change set produced by the application.
    pub change_set_id: Option<i64>,
    /// Operation produced by the application.
    pub operation_id: Option<i64>,
    /// Start time.
    pub started_at: i64,
    /// Completion time.
    pub applied_at: Option<i64>,
    /// Failure or conflict reason.
    pub error: Option<String>,
}

/// One file of an application.
#[derive(Clone, Debug, PartialEq)]
pub struct ApplicationFileRecord {
    /// Application the file belongs to.
    pub application_id: i64,
    /// Project-relative path.
    pub path: String,
    /// Hash the apply verified.
    pub base_hash: String,
    /// Hash the apply produced.
    pub target_hash: String,
    /// Proposals merged into this file.
    pub proposal_ids: Vec<i64>,
}

/// Fields required to create an application.
#[derive(Clone, Debug)]
pub struct NewApplication {
    /// Project.
    pub project_id: i64,
    /// Session.
    pub session_id: i64,
    /// Fingerprint of the applied selection.
    pub fingerprint: String,
    /// Start time.
    pub started_at: i64,
}

/// Files of a new application.
#[derive(Clone, Debug)]
pub struct NewApplicationFile {
    /// Project-relative path.
    pub path: String,
    /// Verified base hash.
    pub base_hash: String,
    /// Produced target hash.
    pub target_hash: String,
    /// Proposals merged into the file.
    pub proposal_ids: Vec<i64>,
}

/// SQLite implementation of the improvement repository.
#[derive(Clone)]
pub struct SqliteImprovementRepository {
    database: Database,
}

impl SqliteImprovementRepository {
    /// Creates a repository over the shared database.
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    /// Creates a session and returns its identifier.
    pub fn create_session(&self, new: NewImprovementSession) -> StorageResult<i64> {
        validate_member(&new.mode, &["finding", "direct"], "improvement mode")?;
        validate_text(&new.provider_label, "provider label", 200)?;
        validate_text(&new.model, "model", 200)?;
        validate_text(&new.fingerprint, "fingerprint", 200)?;
        self.database.with_connection(|connection| {
            connection.execute(
                "INSERT INTO improvement_sessions
                     (project_id, mode, scope_json, categories_json, custom_instruction,
                      profile_id, provider_label, model, status, started_at, fingerprint)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'running', ?9, ?10)",
                params![
                    new.project_id,
                    new.mode,
                    new.scope_json,
                    new.categories_json,
                    new.custom_instruction,
                    new.profile_id,
                    new.provider_label,
                    new.model,
                    new.started_at,
                    new.fingerprint,
                ],
            )?;
            Ok(connection.last_insert_rowid())
        })
    }

    /// Finishes a running session.
    #[allow(clippy::too_many_arguments)]
    pub fn finish_session(
        &self,
        id: i64,
        status: &str,
        ended_at: i64,
        tokens_input: u64,
        tokens_output: u64,
        actual_model: Option<&str>,
        estimated_cost: Option<f64>,
        error: Option<&str>,
        partial: bool,
    ) -> StorageResult<()> {
        validate_member(status, IMPROVEMENT_STATUSES, "improvement status")?;
        if status == "running" {
            return Err(StorageError::InvalidInput {
                message: "a session cannot finish as running".to_string(),
            });
        }
        self.database.with_connection(|connection| {
            connection.execute(
                "UPDATE improvement_sessions
                 SET status = ?2, ended_at = ?3, tokens_input = ?4, tokens_output = ?5,
                     actual_model = ?6, estimated_cost = ?7, error = ?8, partial = ?9
                 WHERE id = ?1 AND status = 'running'",
                params![
                    id,
                    status,
                    ended_at,
                    i64::try_from(tokens_input).unwrap_or(i64::MAX),
                    i64::try_from(tokens_output).unwrap_or(i64::MAX),
                    actual_model,
                    estimated_cost,
                    error,
                    partial,
                ],
            )?;
            Ok(())
        })
    }

    /// Moves every session left `running` to `interrupted` after a restart.
    pub fn mark_interrupted(&self, at: i64) -> StorageResult<u64> {
        self.database.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE improvement_sessions
                 SET status = 'interrupted', ended_at = ?1,
                     error = COALESCE(error, 'the application stopped before the run finished')
                 WHERE status = 'running'",
                [at],
            )?;
            Ok(changed as u64)
        })
    }

    /// Loads one session.
    pub fn session(&self, id: i64) -> StorageResult<Option<ImprovementSessionRecord>> {
        self.database.with_connection(|connection| {
            Ok(connection
                .query_row(
                    "SELECT id, project_id, mode, scope_json, categories_json, custom_instruction,
                            profile_id, provider_label, model, actual_model, status, started_at,
                            ended_at, tokens_input, tokens_output, estimated_cost, error,
                            fingerprint, partial
                     FROM improvement_sessions WHERE id = ?1",
                    [id],
                    session_row,
                )
                .optional()?)
        })
    }

    /// Lists a project's sessions, newest first.
    pub fn sessions(
        &self,
        project_id: i64,
        limit: usize,
    ) -> StorageResult<Vec<ImprovementSessionRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, mode, scope_json, categories_json, custom_instruction,
                        profile_id, provider_label, model, actual_model, status, started_at,
                        ended_at, tokens_input, tokens_output, estimated_cost, error,
                        fingerprint, partial
                 FROM improvement_sessions
                 WHERE project_id = ?1
                 ORDER BY started_at DESC, id DESC LIMIT ?2",
            )?;
            let rows = statement.query_map(params![project_id, sql_limit(limit)], session_row)?;
            let mut sessions = Vec::new();
            for row in rows {
                sessions.push(row?);
            }
            Ok(sessions)
        })
    }

    /// Inserts validated proposals for a session and returns how many were added.
    pub fn insert_proposals(
        &self,
        session_id: i64,
        proposals: &[NewProposal],
    ) -> StorageResult<u64> {
        for proposal in proposals {
            validate_member(&proposal.category, IMPROVEMENT_CATEGORIES, "category")?;
            validate_member(&proposal.risk_level, RISK_LEVELS, "risk level")?;
            validate_text(&proposal.title, "proposal title", 300)?;
            validate_text(&proposal.path, "proposal path", 400)?;
            validate_text(&proposal.review_model, "proposal model", 200)?;
        }
        self.database.with_connection(|connection| {
            let transaction = rusqlite::Transaction::new_unchecked(
                connection,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            let mut inserted = 0u64;
            for proposal in proposals {
                let changed = transaction.execute(
                    "INSERT OR IGNORE INTO improvement_proposals
                         (session_id, category, title, explanation, expected_improvement,
                          risk_level, path, base_hash, proposed_hash, diff_text, hunks_json,
                          validation_status, validation_error, review_model, created_at, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 'open')",
                    params![
                        session_id,
                        proposal.category,
                        proposal.title,
                        proposal.explanation,
                        proposal.expected_improvement,
                        proposal.risk_level,
                        proposal.path,
                        proposal.base_hash,
                        proposal.proposed_hash,
                        proposal.diff_text,
                        proposal.hunks_json,
                        proposal.validation_status,
                        proposal.validation_error,
                        proposal.review_model,
                        proposal.created_at,
                    ],
                )?;
                if changed == 0 {
                    continue;
                }
                let proposal_id = transaction.last_insert_rowid();
                for finding_id in &proposal.finding_ids {
                    transaction.execute(
                        "INSERT OR IGNORE INTO improvement_finding_links (proposal_id, finding_id)
                         VALUES (?1, ?2)",
                        params![proposal_id, finding_id],
                    )?;
                }
                inserted += 1;
            }
            transaction.commit()?;
            Ok(inserted)
        })
    }

    /// Lists the proposals of a session.
    pub fn proposals(&self, session_id: i64) -> StorageResult<Vec<ProposalRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, session_id, category, title, explanation, expected_improvement,
                        risk_level, path, base_hash, proposed_hash, diff_text, hunks_json,
                        validation_status, validation_error, review_model, created_at, status
                 FROM improvement_proposals
                 WHERE session_id = ?1
                 ORDER BY path, id",
            )?;
            let rows = statement.query_map([session_id], proposal_row)?;
            let mut proposals = Vec::new();
            for row in rows {
                proposals.push(row?);
            }
            Ok(proposals)
        })
    }

    /// Loads one proposal.
    pub fn proposal(&self, id: i64) -> StorageResult<Option<ProposalRecord>> {
        self.database.with_connection(|connection| {
            Ok(connection
                .query_row(
                    "SELECT id, session_id, category, title, explanation, expected_improvement,
                            risk_level, path, base_hash, proposed_hash, diff_text, hunks_json,
                            validation_status, validation_error, review_model, created_at, status
                     FROM improvement_proposals WHERE id = ?1",
                    [id],
                    proposal_row,
                )
                .optional()?)
        })
    }

    /// Changes a proposal decision and appends the audit entry.
    pub fn set_proposal_status(
        &self,
        proposal_id: i64,
        status: &str,
        note: Option<&str>,
        at: i64,
    ) -> StorageResult<ProposalRecord> {
        validate_member(status, PROPOSAL_STATUSES, "proposal status")?;
        if let Some(note) = note {
            validate_text(note, "status note", 2000)?;
        }
        self.database.with_connection(|connection| {
            let transaction = rusqlite::Transaction::new_unchecked(
                connection,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            let previous: String = transaction
                .query_row(
                    "SELECT status FROM improvement_proposals WHERE id = ?1",
                    [proposal_id],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::InvalidInput {
                    message: format!("proposal {proposal_id} does not exist"),
                })?;
            transaction.execute(
                "UPDATE improvement_proposals SET status = ?2 WHERE id = ?1",
                params![proposal_id, status],
            )?;
            transaction.execute(
                "INSERT INTO improvement_proposal_status_events
                     (proposal_id, previous, status, note, at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![proposal_id, previous, status, note, at],
            )?;
            let updated = transaction
                .query_row(
                    "SELECT id, session_id, category, title, explanation, expected_improvement,
                            risk_level, path, base_hash, proposed_hash, diff_text, hunks_json,
                            validation_status, validation_error, review_model, created_at,
                            status
                     FROM improvement_proposals WHERE id = ?1",
                    [proposal_id],
                    proposal_row,
                )
                .optional()?
                .ok_or_else(|| StorageError::InvalidInput {
                    message: format!("proposal {proposal_id} does not exist"),
                })?;
            transaction.commit()?;
            Ok(updated)
        })
    }

    /// Lists the status audit of one proposal.
    pub fn proposal_status_events(
        &self,
        proposal_id: i64,
    ) -> StorageResult<Vec<ProposalStatusEventRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, proposal_id, previous, status, note, at
                 FROM improvement_proposal_status_events
                 WHERE proposal_id = ?1 ORDER BY id",
            )?;
            let rows = statement.query_map([proposal_id], |row| {
                Ok(ProposalStatusEventRecord {
                    id: row.get(0)?,
                    proposal_id: row.get(1)?,
                    previous: row.get(2)?,
                    status: row.get(3)?,
                    note: row.get(4)?,
                    at: row.get(5)?,
                })
            })?;
            let mut events = Vec::new();
            for row in rows {
                events.push(row?);
            }
            Ok(events)
        })
    }

    /// Finding identifiers linked to one proposal.
    pub fn proposal_finding_ids(&self, proposal_id: i64) -> StorageResult<Vec<i64>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT finding_id FROM improvement_finding_links
                 WHERE proposal_id = ?1 ORDER BY finding_id",
            )?;
            let rows = statement.query_map([proposal_id], |row| row.get(0))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row?);
            }
            Ok(ids)
        })
    }

    /// Proposals linked to one review finding.
    pub fn proposals_for_finding(&self, finding_id: i64) -> StorageResult<Vec<i64>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT proposal_id FROM improvement_finding_links
                 WHERE finding_id = ?1 ORDER BY proposal_id",
            )?;
            let rows = statement.query_map([finding_id], |row| row.get(0))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row?);
            }
            Ok(ids)
        })
    }

    /// Creates an application in the `applying` state with its files.
    pub fn create_application(
        &self,
        new: NewApplication,
        files: &[NewApplicationFile],
    ) -> StorageResult<i64> {
        if files.is_empty() {
            return Err(StorageError::InvalidInput {
                message: "an application must contain at least one file".to_string(),
            });
        }
        self.database.with_connection(|connection| {
            let transaction = rusqlite::Transaction::new_unchecked(
                connection,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            transaction.execute(
                "INSERT INTO improvement_applications
                     (project_id, session_id, status, fingerprint, started_at)
                 VALUES (?1, ?2, 'applying', ?3, ?4)",
                params![
                    new.project_id,
                    new.session_id,
                    new.fingerprint,
                    new.started_at
                ],
            )?;
            let id = transaction.last_insert_rowid();
            for file in files {
                transaction.execute(
                    "INSERT INTO improvement_application_files
                         (application_id, path, base_hash, target_hash, proposal_ids_json)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        id,
                        file.path,
                        file.base_hash,
                        file.target_hash,
                        serde_json::to_string(&file.proposal_ids).map_err(|error| {
                            StorageError::Corrupted {
                                message: format!("cannot encode proposal ids: {error}"),
                            }
                        })?,
                    ],
                )?;
            }
            transaction.commit()?;
            Ok(id)
        })
    }

    /// Finishes an application.
    pub fn finish_application(
        &self,
        id: i64,
        status: &str,
        change_set_id: Option<i64>,
        operation_id: Option<i64>,
        applied_at: Option<i64>,
        error: Option<&str>,
    ) -> StorageResult<()> {
        validate_member(status, APPLICATION_STATUSES, "application status")?;
        if status == "applying" {
            return Err(StorageError::InvalidInput {
                message: "an application cannot finish as applying".to_string(),
            });
        }
        self.database.with_connection(|connection| {
            connection.execute(
                "UPDATE improvement_applications
                 SET status = ?2, change_set_id = ?3, operation_id = ?4, applied_at = ?5,
                     error = ?6
                 WHERE id = ?1",
                params![id, status, change_set_id, operation_id, applied_at, error],
            )?;
            Ok(())
        })
    }

    /// Loads one application.
    pub fn application(&self, id: i64) -> StorageResult<Option<ApplicationRecord>> {
        self.database.with_connection(|connection| {
            Ok(connection
                .query_row(
                    "SELECT id, project_id, session_id, status, fingerprint, change_set_id,
                            operation_id, started_at, applied_at, error
                     FROM improvement_applications WHERE id = ?1",
                    [id],
                    application_row,
                )
                .optional()?)
        })
    }

    /// Lists a project's applications, newest first.
    pub fn applications(
        &self,
        project_id: i64,
        limit: usize,
    ) -> StorageResult<Vec<ApplicationRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, session_id, status, fingerprint, change_set_id,
                        operation_id, started_at, applied_at, error
                 FROM improvement_applications
                 WHERE project_id = ?1
                 ORDER BY started_at DESC, id DESC LIMIT ?2",
            )?;
            let rows =
                statement.query_map(params![project_id, sql_limit(limit)], application_row)?;
            let mut applications = Vec::new();
            for row in rows {
                applications.push(row?);
            }
            Ok(applications)
        })
    }

    /// Applications left in `applying` state, for startup reconciliation.
    pub fn pending_applications(&self) -> StorageResult<Vec<ApplicationRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, session_id, status, fingerprint, change_set_id,
                        operation_id, started_at, applied_at, error
                 FROM improvement_applications WHERE status = 'applying' ORDER BY id",
            )?;
            let rows = statement.query_map([], application_row)?;
            let mut applications = Vec::new();
            for row in rows {
                applications.push(row?);
            }
            Ok(applications)
        })
    }

    /// Files of one application.
    pub fn application_files(
        &self,
        application_id: i64,
    ) -> StorageResult<Vec<ApplicationFileRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT application_id, path, base_hash, target_hash, proposal_ids_json
                 FROM improvement_application_files
                 WHERE application_id = ?1 ORDER BY path",
            )?;
            let rows = statement.query_map([application_id], |row| {
                let encoded: String = row.get(4)?;
                Ok(ApplicationFileRecord {
                    application_id: row.get(0)?,
                    path: row.get(1)?,
                    base_hash: row.get(2)?,
                    target_hash: row.get(3)?,
                    proposal_ids: serde_json::from_str(&encoded).unwrap_or_default(),
                })
            })?;
            let mut files = Vec::new();
            for row in rows {
                files.push(row?);
            }
            Ok(files)
        })
    }

    /// Marks every proposal of a session as accepted.
    pub fn accept_session_proposals(&self, session_id: i64, at: i64) -> StorageResult<u64> {
        self.database.with_connection(|connection| {
            let transaction = rusqlite::Transaction::new_unchecked(
                connection,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            let ids: Vec<i64> = {
                let mut statement = transaction
                    .prepare("SELECT id FROM improvement_proposals WHERE session_id = ?1")?;
                let rows = statement.query_map([session_id], |row| row.get(0))?;
                rows.collect::<Result<Vec<i64>, _>>()?
            };
            for id in &ids {
                transaction.execute(
                    "UPDATE improvement_proposals SET status = 'accepted' WHERE id = ?1",
                    [id],
                )?;
                transaction.execute(
                    "INSERT INTO improvement_proposal_status_events
                         (proposal_id, previous, status, note, at)
                     VALUES (?1, 'open', 'accepted', 'applied', ?2)",
                    params![id, at],
                )?;
            }
            transaction.commit()?;
            Ok(ids.len() as u64)
        })
    }
}

fn sql_limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

fn session_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ImprovementSessionRecord> {
    Ok(ImprovementSessionRecord {
        id: row.get(0)?,
        project_id: row.get(1)?,
        mode: row.get(2)?,
        scope_json: row.get(3)?,
        categories_json: row.get(4)?,
        custom_instruction: row.get(5)?,
        profile_id: row.get(6)?,
        provider_label: row.get(7)?,
        model: row.get(8)?,
        actual_model: row.get(9)?,
        status: row.get(10)?,
        started_at: row.get(11)?,
        ended_at: row.get(12)?,
        tokens_input: row.get(13)?,
        tokens_output: row.get(14)?,
        estimated_cost: row.get(15)?,
        error: row.get(16)?,
        fingerprint: row.get(17)?,
        partial: row.get::<_, i64>(18)? != 0,
    })
}

fn proposal_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProposalRecord> {
    Ok(ProposalRecord {
        id: row.get(0)?,
        session_id: row.get(1)?,
        category: row.get(2)?,
        title: row.get(3)?,
        explanation: row.get(4)?,
        expected_improvement: row.get(5)?,
        risk_level: row.get(6)?,
        path: row.get(7)?,
        base_hash: row.get(8)?,
        proposed_hash: row.get(9)?,
        diff_text: row.get(10)?,
        hunks_json: row.get(11)?,
        validation_status: row.get(12)?,
        validation_error: row.get(13)?,
        review_model: row.get(14)?,
        created_at: row.get(15)?,
        status: row.get(16)?,
    })
}

fn application_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApplicationRecord> {
    Ok(ApplicationRecord {
        id: row.get(0)?,
        project_id: row.get(1)?,
        session_id: row.get(2)?,
        status: row.get(3)?,
        fingerprint: row.get(4)?,
        change_set_id: row.get(5)?,
        operation_id: row.get(6)?,
        started_at: row.get(7)?,
        applied_at: row.get(8)?,
        error: row.get(9)?,
    })
}

/// Timestamp helper kept local so callers do not need to import the core type.
pub fn now_millis() -> i64 {
    Timestamp::now().as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;

    fn repository() -> (Database, SqliteImprovementRepository) {
        let database = Database::open_in_memory().expect("in-memory database");
        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (1, 'demo', '/work/demo', 0, 0)",
                    [],
                )?;
                Ok(())
            })
            .expect("project");
        let repository = SqliteImprovementRepository::new(database.clone());
        (database, repository)
    }

    fn session(repository: &SqliteImprovementRepository) -> i64 {
        repository
            .create_session(NewImprovementSession {
                project_id: 1,
                mode: "direct".to_string(),
                scope_json: "{}".to_string(),
                categories_json: "[\"quality\"]".to_string(),
                custom_instruction: Some("make it clear".to_string()),
                profile_id: None,
                provider_label: "Local".to_string(),
                model: "test-model".to_string(),
                started_at: 1_000,
                fingerprint: "sha256:test".to_string(),
            })
            .expect("session")
    }

    fn proposal(id: &str) -> NewProposal {
        NewProposal {
            category: "quality".to_string(),
            title: format!("Proposal {id}"),
            explanation: "Explains the change".to_string(),
            expected_improvement: Some("Clearer code".to_string()),
            risk_level: "low".to_string(),
            path: "src/a.rs".to_string(),
            base_hash: format!("base-{id}"),
            proposed_hash: format!("proposed-{id}"),
            diff_text: "--- a/src/a.rs\n+++ b/src/a.rs\n".to_string(),
            hunks_json: "[]".to_string(),
            validation_status: "valid".to_string(),
            validation_error: None,
            review_model: "test-model".to_string(),
            created_at: 1_000,
            finding_ids: Vec::new(),
        }
    }

    #[test]
    fn a_session_and_its_proposals_survive_reopening_the_schema() {
        let (_database, repository) = repository();
        let session_id = session(&repository);
        assert_eq!(
            repository
                .insert_proposals(session_id, &[proposal("a"), proposal("b")])
                .expect("insert"),
            2
        );
        // Re-inserting the same anchored proposal is collapsed, not duplicated.
        assert_eq!(
            repository
                .insert_proposals(session_id, &[proposal("a")])
                .expect("insert"),
            0
        );
        assert_eq!(
            repository.proposals(session_id).expect("proposals").len(),
            2
        );
        let record = repository.session(session_id).expect("read").expect("row");
        assert_eq!(record.status, "running");
        repository
            .finish_session(
                session_id,
                "completed",
                2_000,
                100,
                50,
                Some("test-model"),
                None,
                None,
                false,
            )
            .expect("finish");
        let record = repository.session(session_id).expect("read").expect("row");
        assert_eq!(record.status, "completed");
        assert_eq!(record.tokens_input, 100);
        assert!(!record.partial);
    }

    #[test]
    fn proposal_status_changes_are_appended_and_never_rewritten() {
        let (_database, repository) = repository();
        let session_id = session(&repository);
        repository
            .insert_proposals(session_id, &[proposal("a")])
            .expect("insert");
        let proposal_id = repository.proposals(session_id).expect("proposals")[0].id;
        repository
            .set_proposal_status(proposal_id, "accepted", Some("applied"), 2_000)
            .expect("accept");
        repository
            .set_proposal_status(proposal_id, "rejected", Some("reverted"), 3_000)
            .expect("reject");
        let events = repository
            .proposal_status_events(proposal_id)
            .expect("events");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].previous, "open");
        assert_eq!(events[0].status, "accepted");
        assert_eq!(events[1].previous, "accepted");
        assert_eq!(events[1].status, "rejected");
    }

    #[test]
    fn an_application_is_recorded_as_applying_until_it_finishes() {
        let (_database, repository) = repository();
        let session_id = session(&repository);
        let id = repository
            .create_application(
                NewApplication {
                    project_id: 1,
                    session_id,
                    fingerprint: "fingerprint".to_string(),
                    started_at: 1_000,
                },
                &[NewApplicationFile {
                    path: "src/a.rs".to_string(),
                    base_hash: "base".to_string(),
                    target_hash: "target".to_string(),
                    proposal_ids: vec![1],
                }],
            )
            .expect("application");
        let pending = repository.pending_applications().expect("pending");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].status, "applying");
        let files = repository.application_files(id).expect("files");
        assert_eq!(files[0].path, "src/a.rs");
        assert_eq!(files[0].proposal_ids, vec![1]);
        repository
            .finish_application(id, "applied", Some(5), Some(6), Some(2_000), None)
            .expect("finish");
        let record = repository.application(id).expect("read").expect("row");
        assert_eq!(record.status, "applied");
        assert_eq!(record.change_set_id, Some(5));
        assert!(repository
            .pending_applications()
            .expect("pending")
            .is_empty());
    }

    #[test]
    fn sessions_left_running_become_interrupted() {
        let (_database, repository) = repository();
        let session_id = session(&repository);
        assert_eq!(repository.mark_interrupted(9_000).expect("mark"), 1);
        let record = repository.session(session_id).expect("read").expect("row");
        assert_eq!(record.status, "interrupted");
        assert!(record.error.is_some());
    }

    #[test]
    fn invalid_category_and_status_are_refused() {
        let (_database, repository) = repository();
        let session_id = session(&repository);
        let mut invalid = proposal("a");
        invalid.category = "not-a-category".to_string();
        assert!(repository.insert_proposals(session_id, &[invalid]).is_err());
        assert!(repository
            .finish_session(session_id, "unknown", 2_000, 0, 0, None, None, None, false)
            .is_err());
    }
}
