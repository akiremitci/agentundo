// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: ai_review.rs
// Author: Ahmet Kiremitci
// Description: Persistence of AI provider configuration, review runs and findings

//! Storage of AI provider configuration and review history.
//!
//! ## Secrets
//!
//! This module stores no secret. A provider row holds only the endpoint and the
//! model list; the API key lives in the operating system keychain under an
//! identifier derived from the row. A database copy therefore cannot leak a
//! token.
//!
//! ## Review immutability
//!
//! A finished review is a record, not a cache: the scope, categories, model and
//! findings are written once and never rewritten by a later run. Only the
//! lifecycle columns (`status`, `ended_at`, usage, error) change while a run is
//! in flight. Reviewing the same change with another model creates a new row.
//!
//! ## Stale detection
//!
//! A review is stale when a change set recorded after the review started
//! touches one of the reviewed paths. This is derived at read time from the
//! change set history, so it stays correct after a restart and never needs a
//! background job.

use std::collections::BTreeMap;

use agentundo_core::Timestamp;
use rusqlite::{params, params_from_iter, types::Value, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// Provider statuses allowed by the review layer.
pub const PROVIDER_KINDS: &[&str] = &["ollama", "openai-compatible", "openrouter"];

/// Review lifecycle states.
pub const REVIEW_STATUSES: &[&str] =
    &["running", "completed", "failed", "cancelled", "interrupted"];

/// Finding severities, most severe first.
pub const SEVERITIES: &[&str] = &["critical", "high", "medium", "low", "info"];

/// Finding lifecycle states.
pub const FINDING_STATUSES: &[&str] = &[
    "open",
    "acknowledged",
    "resolved",
    "dismissed",
    "false_positive",
];

/// Validation of a model reference, a path and a free text field.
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

/// One configured provider endpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderRecord {
    /// Row identifier.
    pub id: i64,
    /// `ollama`, `openai-compatible` or `openrouter`.
    pub kind: String,
    /// User visible label.
    pub label: String,
    /// Base URL the adapter calls.
    pub base_url: String,
    /// Model selected by default.
    pub default_model: Option<String>,
    /// Whether the provider may be used.
    pub enabled: bool,
    /// Whether the endpoint is a local address.
    pub is_local: bool,
    /// Whether an API key is required.
    pub requires_key: bool,
    /// Creation time in Unix milliseconds.
    pub created_at: i64,
    /// Last update time in Unix milliseconds.
    pub updated_at: i64,
}

/// Fields required to create a provider.
#[derive(Clone, Debug)]
pub struct NewAiProvider {
    /// Provider kind.
    pub kind: String,
    /// User visible label.
    pub label: String,
    /// Base URL.
    pub base_url: String,
    /// Default model.
    pub default_model: Option<String>,
    /// Whether the provider is enabled.
    pub enabled: bool,
    /// Whether the endpoint is local.
    pub is_local: bool,
    /// Whether an API key is required.
    pub requires_key: bool,
}

impl NewAiProvider {
    fn validate(&self) -> StorageResult<()> {
        validate_member(&self.kind, PROVIDER_KINDS, "provider kind")?;
        validate_text(&self.label, "provider label", 120)?;
        validate_text(&self.base_url, "provider base url", 2048)?;
        if !self.base_url.starts_with("http://") && !self.base_url.starts_with("https://") {
            return Err(StorageError::InvalidInput {
                message: "a provider base url must use http or https".to_string(),
            });
        }
        if let Some(model) = &self.default_model {
            validate_text(model, "default model", 200)?;
        }
        Ok(())
    }
}

/// One model declared for a provider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModelRecord {
    /// Provider specific model identifier.
    pub model: String,
    /// Whether the user declared the model free to use.
    pub verified_free: bool,
    /// Context window in tokens, when known.
    pub context_window: Option<i64>,
}

/// One file of a review with its snapshot hashes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFileRecord {
    /// Change set the file belongs to.
    pub change_set_id: i64,
    /// Project relative path.
    pub path: String,
    /// Hash of the content before the change, when one existed.
    pub before_hash: Option<String>,
    /// Hash of the content after the change, when one exists.
    pub after_hash: Option<String>,
}

/// A review run as stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReviewRecord {
    /// Row identifier.
    pub id: i64,
    /// Project the review belongs to.
    pub project_id: i64,
    /// JSON encoded scope specification.
    pub scope_json: String,
    /// JSON encoded category list.
    pub categories_json: String,
    /// Standards profile used for the review.
    pub profile_id: Option<String>,
    /// Provider row, when it still exists.
    pub provider_id: Option<i64>,
    /// Provider label at the time of the review.
    pub provider_label: String,
    /// Model the user asked for.
    pub model: String,
    /// Model reported by the provider, when it differs.
    pub actual_model: Option<String>,
    /// `running`, `completed`, `failed`, `cancelled` or `interrupted`.
    pub status: String,
    /// Start time in Unix milliseconds.
    pub started_at: i64,
    /// End time in Unix milliseconds.
    pub ended_at: Option<i64>,
    /// Reported input tokens.
    pub tokens_input: i64,
    /// Reported output tokens.
    pub tokens_output: i64,
    /// Estimated cost, when the price is known.
    pub estimated_cost: Option<f64>,
    /// Readable failure reason.
    pub error: Option<String>,
    /// Fingerprint of the reviewed selection.
    pub fingerprint: String,
    /// Whether some batches succeeded and others failed.
    pub partial: bool,
}

/// Fields required to start a review.
#[derive(Clone, Debug)]
pub struct NewReview {
    /// Project.
    pub project_id: i64,
    /// JSON encoded scope.
    pub scope_json: String,
    /// JSON encoded categories.
    pub categories_json: String,
    /// Standards profile identifier.
    pub profile_id: Option<String>,
    /// Provider row.
    pub provider_id: Option<i64>,
    /// Provider label snapshot.
    pub provider_label: String,
    /// Requested model.
    pub model: String,
    /// Fingerprint of the reviewed selection.
    pub fingerprint: String,
    /// Start time.
    pub started_at: i64,
    /// Reviewed files.
    pub files: Vec<ReviewFileRecord>,
}

/// One finding to persist.
#[derive(Clone, Debug)]
pub struct NewFinding {
    /// Stable key inside the review.
    pub finding_key: String,
    /// Severity.
    pub severity: String,
    /// Category.
    pub category: String,
    /// Short title.
    pub title: String,
    /// Full description.
    pub description: String,
    /// Referenced path, when one was reported.
    pub path: Option<String>,
    /// First line of the range.
    pub line_start: Option<i64>,
    /// Last line of the range.
    pub line_end: Option<i64>,
    /// Change set the path belongs to.
    pub change_set_id: Option<i64>,
    /// Hunk index inside the diff.
    pub hunk_index: Option<i64>,
    /// Quoted evidence from the model.
    pub evidence: Option<String>,
    /// Why the model considers this a problem.
    pub explanation: Option<String>,
    /// Suggested fix; never applied automatically.
    pub suggested_fix: Option<String>,
    /// Model confidence, when reported.
    pub confidence: Option<f64>,
    /// `verified`, `unverified_file` or `unverified_range`.
    pub reference_status: String,
    /// Model that produced the finding.
    pub review_model: String,
    /// Creation time.
    pub created_at: i64,
}

/// One stored finding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingRecord {
    /// Row identifier.
    pub id: i64,
    /// Review the finding belongs to.
    pub review_id: i64,
    /// Stable key inside the review.
    pub finding_key: String,
    /// Severity.
    pub severity: String,
    /// Category.
    pub category: String,
    /// Short title.
    pub title: String,
    /// Full description.
    pub description: String,
    /// Referenced path.
    pub path: Option<String>,
    /// First line of the range.
    pub line_start: Option<i64>,
    /// Last line of the range.
    pub line_end: Option<i64>,
    /// Change set the path belongs to.
    pub change_set_id: Option<i64>,
    /// Hunk index inside the diff.
    pub hunk_index: Option<i64>,
    /// Quoted evidence.
    pub evidence: Option<String>,
    /// Explanation.
    pub explanation: Option<String>,
    /// Suggested fix.
    pub suggested_fix: Option<String>,
    /// Model confidence.
    pub confidence: Option<f64>,
    /// Reference verification result.
    pub reference_status: String,
    /// `open`, `acknowledged`, `resolved`, `dismissed` or `false_positive`.
    pub status: String,
    /// Model that produced the finding.
    pub review_model: String,
    /// Creation time.
    pub created_at: i64,
}

/// One audit entry of a finding status change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingStatusEventRecord {
    /// Previous status.
    pub from_status: String,
    /// New status.
    pub to_status: String,
    /// Optional user note.
    pub note: Option<String>,
    /// Time of the change.
    pub at: i64,
}

/// Repository over the AI review tables.
pub struct SqliteAiReviewRepository {
    database: Database,
}

impl SqliteAiReviewRepository {
    /// Creates a repository over an open database.
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    /// Inserts a provider and returns its row.
    pub fn create_provider(&self, provider: &NewAiProvider) -> StorageResult<AiProviderRecord> {
        provider.validate()?;
        let now = Timestamp::now().as_millis();
        self.database.with_connection(|connection| {
            connection.execute(
                "INSERT INTO ai_providers
                     (kind, label, base_url, default_model, enabled, is_local, requires_key,
                      created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![
                    provider.kind,
                    provider.label,
                    provider.base_url,
                    provider.default_model,
                    i64::from(provider.enabled),
                    i64::from(provider.is_local),
                    i64::from(provider.requires_key),
                    now
                ],
            )?;
            let id = connection.last_insert_rowid();
            provider_by_id(connection, id)?.ok_or_else(|| StorageError::Corrupted {
                message: "provider disappeared after insert".to_string(),
            })
        })
    }

    /// Updates an existing provider without touching its secret.
    pub fn update_provider(
        &self,
        id: i64,
        provider: &NewAiProvider,
    ) -> StorageResult<AiProviderRecord> {
        provider.validate()?;
        let now = Timestamp::now().as_millis();
        self.database.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE ai_providers
                 SET kind = ?2, label = ?3, base_url = ?4, default_model = ?5, enabled = ?6,
                     is_local = ?7, requires_key = ?8, updated_at = ?9
                 WHERE id = ?1",
                params![
                    id,
                    provider.kind,
                    provider.label,
                    provider.base_url,
                    provider.default_model,
                    i64::from(provider.enabled),
                    i64::from(provider.is_local),
                    i64::from(provider.requires_key),
                    now
                ],
            )?;
            if changed == 0 {
                return Err(StorageError::InvalidInput {
                    message: format!("provider {id} does not exist"),
                });
            }
            provider_by_id(connection, id)?.ok_or_else(|| StorageError::Corrupted {
                message: "provider disappeared after update".to_string(),
            })
        })
    }

    /// Deletes a provider. Review rows keep their label and set `provider_id` to
    /// NULL, so history stays readable.
    pub fn delete_provider(&self, id: i64) -> StorageResult<bool> {
        self.database.with_connection(|connection| {
            let removed = connection.execute("DELETE FROM ai_providers WHERE id = ?1", [id])?;
            Ok(removed > 0)
        })
    }

    /// Lists providers in creation order.
    pub fn list_providers(&self) -> StorageResult<Vec<AiProviderRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, kind, label, base_url, default_model, enabled, is_local,
                        requires_key, created_at, updated_at
                 FROM ai_providers ORDER BY id",
            )?;
            let rows = statement.query_map([], provider_row)?;
            let mut providers = Vec::new();
            for row in rows {
                providers.push(row?);
            }
            Ok(providers)
        })
    }

    /// Returns one provider.
    pub fn provider(&self, id: i64) -> StorageResult<Option<AiProviderRecord>> {
        self.database
            .with_connection(|connection| provider_by_id(connection, id))
    }

    /// Replaces the declared model list of a provider.
    pub fn replace_models(
        &self,
        provider_id: i64,
        models: &[ProviderModelRecord],
    ) -> StorageResult<()> {
        for model in models {
            validate_text(&model.model, "model id", 200)?;
            if model.context_window.is_some_and(|window| window <= 0) {
                return Err(StorageError::InvalidInput {
                    message: "a context window must be positive".to_string(),
                });
            }
        }
        self.database.with_connection(|connection| {
            let transaction = rusqlite::Transaction::new_unchecked(
                connection,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            transaction.execute(
                "DELETE FROM ai_provider_models WHERE provider_id = ?1",
                [provider_id],
            )?;
            for model in models {
                transaction.execute(
                    "INSERT INTO ai_provider_models
                         (provider_id, model, verified_free, context_window)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        provider_id,
                        model.model,
                        i64::from(model.verified_free),
                        model.context_window
                    ],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
    }

    /// Lists the declared models of a provider.
    pub fn models(&self, provider_id: i64) -> StorageResult<Vec<ProviderModelRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT model, verified_free, context_window
                 FROM ai_provider_models WHERE provider_id = ?1 ORDER BY model",
            )?;
            let rows = statement.query_map([provider_id], |row| {
                Ok(ProviderModelRecord {
                    model: row.get(0)?,
                    verified_free: row.get::<_, i64>(1)? != 0,
                    context_window: row.get(2)?,
                })
            })?;
            let mut models = Vec::new();
            for row in rows {
                models.push(row?);
            }
            Ok(models)
        })
    }

    /// Creates a running review together with its file list.
    pub fn create_review(&self, review: &NewReview) -> StorageResult<i64> {
        validate_text(&review.provider_label, "provider label", 120)?;
        validate_text(&review.model, "model", 200)?;
        validate_text(&review.fingerprint, "fingerprint", 200)?;
        if review.project_id <= 0 {
            return Err(StorageError::InvalidInput {
                message: "a review requires a positive project id".to_string(),
            });
        }
        let categories: Vec<String> =
            serde_json::from_str(&review.categories_json).map_err(|error| {
                StorageError::InvalidInput {
                    message: format!("categories must be a JSON list: {error}"),
                }
            })?;
        if categories.is_empty() {
            return Err(StorageError::InvalidInput {
                message: "a review requires at least one category".to_string(),
            });
        }
        self.database.with_connection(|connection| {
            let transaction = rusqlite::Transaction::new_unchecked(
                connection,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            transaction.execute(
                "INSERT INTO ai_reviews
                     (project_id, scope_json, categories_json, profile_id, provider_id,
                      provider_label, model, requested_model, status, started_at, fingerprint)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, 'running', ?8, ?9)",
                params![
                    review.project_id,
                    review.scope_json,
                    review.categories_json,
                    review.profile_id,
                    review.provider_id,
                    review.provider_label,
                    review.model,
                    review.started_at,
                    review.fingerprint
                ],
            )?;
            let id = transaction.last_insert_rowid();
            for file in &review.files {
                transaction.execute(
                    "INSERT OR IGNORE INTO ai_review_files
                         (review_id, change_set_id, path, before_hash, after_hash)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        id,
                        file.change_set_id,
                        file.path,
                        file.before_hash,
                        file.after_hash
                    ],
                )?;
            }
            transaction.commit()?;
            Ok(id)
        })
    }

    /// Completes a review. `partial` marks a run where only some batches were
    /// reviewed.
    #[allow(clippy::too_many_arguments)]
    pub fn finish_review(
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
        validate_member(status, REVIEW_STATUSES, "review status")?;
        if status == "running" {
            return Err(StorageError::InvalidInput {
                message: "a review cannot finish as running".to_string(),
            });
        }
        self.database.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE ai_reviews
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
                    i64::from(partial)
                ],
            )?;
            if changed == 0 {
                // Finishing twice is a no-op: a cancelled run may be recorded as
                // interrupted by the startup sweep after it already finished.
                return Ok(());
            }
            Ok(())
        })
    }

    /// Marks reviews that were still running when the process stopped.
    ///
    /// A `running` row can only survive a crash or a forced quit; reporting it
    /// as `interrupted` keeps the history honest instead of leaving a phantom
    /// review in progress forever.
    pub fn mark_interrupted(&self, at: i64) -> StorageResult<u64> {
        self.database.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE ai_reviews
                 SET status = 'interrupted', ended_at = ?1,
                     error = 'AgentUndo stopped before the review finished'
                 WHERE status = 'running'",
                [at],
            )?;
            Ok(changed as u64)
        })
    }

    /// Lists reviews of one project, newest first.
    pub fn list_reviews(
        &self,
        project_id: i64,
        limit: usize,
    ) -> StorageResult<Vec<AiReviewRecord>> {
        let limit = limit.clamp(1, 200) as i64;
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(&format!(
                "{REVIEW_COLUMNS} WHERE project_id = ?1 ORDER BY started_at DESC, id DESC LIMIT ?2"
            ))?;
            let rows = statement.query_map(params![project_id, limit], review_row)?;
            let mut reviews = Vec::new();
            for row in rows {
                reviews.push(row?);
            }
            Ok(reviews)
        })
    }

    /// Returns one review.
    pub fn review(&self, id: i64) -> StorageResult<Option<AiReviewRecord>> {
        self.database.with_connection(|connection| {
            Ok(connection
                .query_row(&format!("{REVIEW_COLUMNS} WHERE id = ?1"), [id], review_row)
                .optional()?)
        })
    }

    /// Returns the files a review covered.
    pub fn review_files(&self, review_id: i64) -> StorageResult<Vec<ReviewFileRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT change_set_id, path, before_hash, after_hash
                 FROM ai_review_files WHERE review_id = ?1
                 ORDER BY change_set_id, path",
            )?;
            let rows = statement.query_map([review_id], |row| {
                Ok(ReviewFileRecord {
                    change_set_id: row.get(0)?,
                    path: row.get(1)?,
                    before_hash: row.get(2)?,
                    after_hash: row.get(3)?,
                })
            })?;
            let mut files = Vec::new();
            for row in rows {
                files.push(row?);
            }
            Ok(files)
        })
    }

    /// Inserts the findings of a review.
    ///
    /// Re-inserting a finding with the same key inside one review is ignored, so
    /// a retried batch cannot duplicate a result.
    pub fn insert_findings(&self, review_id: i64, findings: &[NewFinding]) -> StorageResult<u64> {
        for finding in findings {
            validate_member(&finding.severity, SEVERITIES, "severity")?;
            validate_text(&finding.title, "finding title", 300)?;
            validate_text(&finding.category, "finding category", 60)?;
            validate_text(&finding.finding_key, "finding key", 200)?;
        }
        self.database.with_connection(|connection| {
            let transaction = rusqlite::Transaction::new_unchecked(
                connection,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            let mut inserted = 0u64;
            for finding in findings {
                let changed = transaction.execute(
                    "INSERT OR IGNORE INTO ai_review_findings
                         (review_id, finding_key, severity, category, title, description,
                          path, line_start, line_end, change_set_id, hunk_index, evidence,
                          explanation, suggested_fix, confidence, reference_status,
                          review_model, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                             ?15, ?16, ?17, ?18)",
                    params![
                        review_id,
                        finding.finding_key,
                        finding.severity,
                        finding.category,
                        finding.title,
                        finding.description,
                        finding.path,
                        finding.line_start,
                        finding.line_end,
                        finding.change_set_id,
                        finding.hunk_index,
                        finding.evidence,
                        finding.explanation,
                        finding.suggested_fix,
                        finding.confidence,
                        finding.reference_status,
                        finding.review_model,
                        finding.created_at
                    ],
                )?;
                inserted += changed as u64;
            }
            transaction.commit()?;
            Ok(inserted)
        })
    }

    /// Lists the findings of a review, most severe first.
    pub fn findings(&self, review_id: i64) -> StorageResult<Vec<FindingRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(&format!(
                "{FINDING_COLUMNS} WHERE review_id = ?1
                 ORDER BY CASE severity
                     WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2
                     WHEN 'low' THEN 3 ELSE 4 END, id"
            ))?;
            let rows = statement.query_map([review_id], finding_row)?;
            let mut findings = Vec::new();
            for row in rows {
                findings.push(row?);
            }
            Ok(findings)
        })
    }

    /// Loads one finding.
    pub fn finding(&self, id: i64) -> StorageResult<Option<FindingRecord>> {
        self.database.with_connection(|connection| {
            Ok(connection
                .query_row(
                    &format!("{FINDING_COLUMNS} WHERE id = ?1"),
                    [id],
                    finding_row,
                )
                .optional()?)
        })
    }

    /// Changes the user visible status of a finding and records the audit entry.
    ///
    /// The status is a user decision; it never claims that the code was fixed.
    pub fn set_finding_status(
        &self,
        finding_id: i64,
        status: &str,
        note: Option<&str>,
        at: i64,
    ) -> StorageResult<FindingRecord> {
        validate_member(status, FINDING_STATUSES, "finding status")?;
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
                    "SELECT status FROM ai_review_findings WHERE id = ?1",
                    [finding_id],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| StorageError::InvalidInput {
                    message: format!("finding {finding_id} does not exist"),
                })?;
            if previous != status {
                transaction.execute(
                    "UPDATE ai_review_findings SET status = ?2 WHERE id = ?1",
                    params![finding_id, status],
                )?;
                transaction.execute(
                    "INSERT INTO ai_finding_status_events
                         (finding_id, from_status, to_status, note, at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![finding_id, previous, status, note, at],
                )?;
            }
            transaction.commit()?;
            connection
                .query_row(
                    &format!("{FINDING_COLUMNS} WHERE id = ?1"),
                    [finding_id],
                    finding_row,
                )
                .optional()?
                .ok_or_else(|| StorageError::Corrupted {
                    message: "finding disappeared after status update".to_string(),
                })
        })
    }

    /// Returns the audit trail of one finding.
    pub fn finding_status_events(
        &self,
        finding_id: i64,
    ) -> StorageResult<Vec<FindingStatusEventRecord>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT from_status, to_status, note, at
                 FROM ai_finding_status_events WHERE finding_id = ?1 ORDER BY at, id",
            )?;
            let rows = statement.query_map([finding_id], |row| {
                Ok(FindingStatusEventRecord {
                    from_status: row.get(0)?,
                    to_status: row.get(1)?,
                    note: row.get(2)?,
                    at: row.get(3)?,
                })
            })?;
            let mut events = Vec::new();
            for row in rows {
                events.push(row?);
            }
            Ok(events)
        })
    }

    /// Returns whether a reviewed path changed after the review started.
    ///
    /// Only a later change set in the same project that touches a reviewed path
    /// makes the review stale; unrelated activity does not.
    pub fn is_stale(&self, review_id: i64) -> StorageResult<bool> {
        self.database.with_connection(|connection| {
            let count: i64 = connection.query_row(
                "SELECT EXISTS (
                     SELECT 1
                     FROM ai_reviews r
                     JOIN ai_review_files f ON f.review_id = r.id
                     JOIN change_sets cs ON cs.project_id = r.project_id
                     JOIN file_changes fc ON fc.change_set_id = cs.id
                     WHERE r.id = ?1
                       AND cs.created_at > r.started_at
                       AND fc.path = f.path
                 )",
                [review_id],
                |row| row.get(0),
            )?;
            Ok(count != 0)
        })
    }

    /// Counts the findings of a set of reviews by severity.
    pub fn severity_counts(&self, review_id: i64) -> StorageResult<BTreeMap<String, u64>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT severity, COUNT(*) FROM ai_review_findings
                 WHERE review_id = ?1 GROUP BY severity",
            )?;
            let rows = statement.query_map([review_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            let mut counts = BTreeMap::new();
            for row in rows {
                let (severity, count) = row?;
                counts.insert(severity, count.max(0) as u64);
            }
            Ok(counts)
        })
    }

    /// Returns the distinct paths of a project's change sets inside a scope.
    ///
    /// Used by the review context builder to know which files exist before a
    /// model answer is validated.
    pub fn paths_for_change_sets(
        &self,
        project_id: i64,
        change_sets: &[i64],
    ) -> StorageResult<Vec<(i64, String)>> {
        if change_sets.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; change_sets.len()].join(",");
        let sql = format!(
            "SELECT fc.change_set_id, fc.path
             FROM file_changes fc
             JOIN change_sets cs ON cs.id = fc.change_set_id
             WHERE cs.project_id = ? AND fc.change_set_id IN ({placeholders})"
        );
        let mut values = vec![Value::Integer(project_id)];
        values.extend(change_sets.iter().map(|id| Value::Integer(*id)));
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare(&sql)?;
            let rows = statement.query_map(params_from_iter(values), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut pairs = Vec::new();
            for row in rows {
                pairs.push(row?);
            }
            Ok(pairs)
        })
    }
}

const REVIEW_COLUMNS: &str = "SELECT id, project_id, scope_json, categories_json, profile_id,
        provider_id, provider_label, model, actual_model, status, started_at, ended_at,
        tokens_input, tokens_output, estimated_cost, error, fingerprint, partial
     FROM ai_reviews";

const FINDING_COLUMNS: &str = "SELECT id, review_id, finding_key, severity, category, title,
        description, path, line_start, line_end, change_set_id, hunk_index, evidence,
        explanation, suggested_fix, confidence, reference_status, status, review_model,
        created_at
     FROM ai_review_findings";

fn provider_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiProviderRecord> {
    Ok(AiProviderRecord {
        id: row.get(0)?,
        kind: row.get(1)?,
        label: row.get(2)?,
        base_url: row.get(3)?,
        default_model: row.get(4)?,
        enabled: row.get::<_, i64>(5)? != 0,
        is_local: row.get::<_, i64>(6)? != 0,
        requires_key: row.get::<_, i64>(7)? != 0,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn provider_by_id(
    connection: &rusqlite::Connection,
    id: i64,
) -> StorageResult<Option<AiProviderRecord>> {
    connection
        .query_row(
            "SELECT id, kind, label, base_url, default_model, enabled, is_local,
                    requires_key, created_at, updated_at
             FROM ai_providers WHERE id = ?1",
            [id],
            provider_row,
        )
        .optional()
        .map_err(Into::into)
}

fn review_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiReviewRecord> {
    Ok(AiReviewRecord {
        id: row.get(0)?,
        project_id: row.get(1)?,
        scope_json: row.get(2)?,
        categories_json: row.get(3)?,
        profile_id: row.get(4)?,
        provider_id: row.get(5)?,
        provider_label: row.get(6)?,
        model: row.get(7)?,
        actual_model: row.get(8)?,
        status: row.get(9)?,
        started_at: row.get(10)?,
        ended_at: row.get(11)?,
        tokens_input: row.get(12)?,
        tokens_output: row.get(13)?,
        estimated_cost: row.get(14)?,
        error: row.get(15)?,
        fingerprint: row.get(16)?,
        partial: row.get::<_, i64>(17)? != 0,
    })
}

fn finding_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<FindingRecord> {
    Ok(FindingRecord {
        id: row.get(0)?,
        review_id: row.get(1)?,
        finding_key: row.get(2)?,
        severity: row.get(3)?,
        category: row.get(4)?,
        title: row.get(5)?,
        description: row.get(6)?,
        path: row.get(7)?,
        line_start: row.get(8)?,
        line_end: row.get(9)?,
        change_set_id: row.get(10)?,
        hunk_index: row.get(11)?,
        evidence: row.get(12)?,
        explanation: row.get(13)?,
        suggested_fix: row.get(14)?,
        confidence: row.get(15)?,
        reference_status: row.get(16)?,
        status: row.get(17)?,
        review_model: row.get(18)?,
        created_at: row.get(19)?,
    })
}
