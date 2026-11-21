// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: standards_profiles.rs
// Author: Ahmet Kiremitci
// Description: SQLite storage for standards profiles and rules

use agentundo_core::standards::{Profile, ProfileId, ProfileName, Rule, RuleCategory};
use agentundo_core::Timestamp;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde_json;

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

const SELECT_PROFILE_COLUMNS: &str =
    "SELECT id, name, description, version, base_profile, is_builtin, created_at, updated_at FROM standards_profiles";

const SELECT_RULE_COLUMNS: &str =
    "SELECT id, profile_id, severity, enabled, title, description, category, params, rule_order FROM standards_rules";

/// Repository for standards profiles and rules.
#[derive(Clone)]
pub struct SqliteStandardsProfileRepository {
    database: Database,
}

impl SqliteStandardsProfileRepository {
    /// Creates a repository that uses the given database handle.
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    /// Lists all profiles (built-in and custom).
    pub fn list(&self) -> StorageResult<Vec<Profile>> {
        self.database.with_connection(|connection| {
            let mut stmt = connection.prepare(&format!(
                "{SELECT_PROFILE_COLUMNS} ORDER BY is_builtin DESC, name COLLATE NOCASE ASC"
            ))?;
            let rows = stmt.query_map([], read_profile_row)?;
            let mut profiles = Vec::new();
            for row in rows {
                profiles.push(profile_from_row(row?, connection)?);
            }
            Ok(profiles)
        })
    }

    /// Gets a profile by ID, including its rules.
    pub fn get(&self, id: &str) -> StorageResult<Option<Profile>> {
        self.database.with_connection(|connection| {
            let row = connection
                .query_row(
                    &format!("{SELECT_PROFILE_COLUMNS} WHERE id = ?1"),
                    [id],
                    read_profile_row,
                )
                .optional()?;
            if let Some(row) = row {
                Ok(Some(profile_from_row(row, connection)?))
            } else {
                Ok(None)
            }
        })
    }

    /// Gets the profile assigned to a project, or the default profile if none assigned.
    pub fn get_for_project(&self, project_id: i64) -> StorageResult<Profile> {
        self.database.with_connection(|connection| {
            // Check if project has a profile assigned
            let assigned: Option<String> = connection
                .query_row(
                    "SELECT profile_id FROM project_profiles WHERE project_id = ?1",
                    [project_id],
                    |row| row.get(0),
                )
                .optional()?;

            let profile_id = assigned.unwrap_or_else(|| "agentundo-default".to_string());

            // Load profile using the existing connection to avoid deadlock
            let row = connection
                .query_row(
                    &format!("{SELECT_PROFILE_COLUMNS} WHERE id = ?1"),
                    [&profile_id],
                    read_profile_row,
                )
                .optional()?
                .ok_or_else(|| StorageError::Corrupted {
                    message: format!("profile '{}' not found in database", profile_id),
                })?;

            profile_from_row(row, connection)
        })
    }

    /// Sets the active profile for a project.
    pub fn set_project_profile(
        &self,
        project_id: i64,
        profile_id: Option<&str>,
    ) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;

            if let Some(id) = profile_id {
                // Verify profile exists
                let exists: bool = transaction
                    .query_row(
                        "SELECT 1 FROM standards_profiles WHERE id = ?1",
                        [id],
                        |_| Ok(true),
                    )
                    .optional()?
                    .unwrap_or(false);
                if !exists {
                    return Err(StorageError::NotFound {
                        entity: "profile",
                        id: id.to_string(),
                    });
                }

                // Upsert project profile assignment
                transaction.execute(
                    "INSERT INTO project_profiles (project_id, profile_id, updated_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(project_id) DO UPDATE SET profile_id = ?2, updated_at = ?3",
                    params![project_id, id, Timestamp::now().as_millis()],
                )?;
            } else {
                // Unassign profile (use default)
                transaction.execute(
                    "DELETE FROM project_profiles WHERE project_id = ?1",
                    [project_id],
                )?;
            }

            transaction.commit()?;
            Ok(())
        })
    }

    /// Creates a new custom profile.
    pub fn create(&self, profile: &Profile) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;

            // Verify ID doesn't exist
            let exists: bool = transaction
                .query_row(
                    "SELECT 1 FROM standards_profiles WHERE id = ?1",
                    [&profile.id.as_str()],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
            if exists {
                return Err(StorageError::Conflict {
                    message: format!("profile '{}' already exists", profile.id),
                });
            }

            // Insert profile
            transaction.execute(
                "INSERT INTO standards_profiles (id, name, description, version, base_profile, is_builtin, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    &profile.id.as_str(),
                    &profile.name.as_str(),
                    &profile.description,
                    profile.version,
                    profile.base_profile.as_ref().map(|p| p.as_str()),
                    if profile.is_builtin { 1 } else { 0 },
                    profile.created_at,
                    profile.updated_at,
                ],
            )?;

            // Insert rules with proper order
            for (index, rule) in profile.rules.iter().enumerate() {
                let params_json = serde_json::to_string(&rule.params)
                    .map_err(|e| StorageError::Corrupted {
                        message: format!("failed to serialize rule params: {e}"),
                    })?;
                transaction.execute(
                    "INSERT INTO standards_rules (id, profile_id, severity, enabled, title, description, category, params, rule_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        &rule.id,
                        &profile.id.as_str(),
                        rule.severity.as_str(),
                        if rule.enabled { 1 } else { 0 },
                        &rule.title,
                        &rule.description,
                        rule.category.as_str(),
                        &params_json,
                        index as i32 + 1, // rule_order starts at 1
                    ],
                )?;
            }

            transaction.commit()?;
            Ok(())
        })
    }

    /// Updates an existing custom profile.
    pub fn update(&self, profile_id: &str, profile: &Profile) -> StorageResult<()> {
        self.database.with_connection(|connection| {
            let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;

            // Verify profile exists and is not built-in
            let is_builtin: bool = transaction
                .query_row(
                    "SELECT is_builtin FROM standards_profiles WHERE id = ?1",
                    [profile_id],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(false);
            if is_builtin {
                return Err(StorageError::Conflict {
                    message: "cannot modify built-in profile".to_string(),
                });
            }

            // Update profile
            let updated = transaction.execute(
                "UPDATE standards_profiles
                 SET name = ?1, description = ?2, version = ?3, base_profile = ?4, updated_at = ?5
                 WHERE id = ?6",
                params![
                    &profile.name.as_str(),
                    &profile.description,
                    profile.version,
                    profile.base_profile.as_ref().map(|p| p.as_str()),
                    profile.updated_at,
                    profile_id,
                ],
            )?;
            if updated == 0 {
                return Err(StorageError::NotFound {
                    entity: "profile",
                    id: profile_id.to_string(),
                });
            }

            // Delete old rules
            transaction.execute(
                "DELETE FROM standards_rules WHERE profile_id = ?1",
                [profile_id],
            )?;

            // Insert new rules with proper order
            for (index, rule) in profile.rules.iter().enumerate() {
                let params_json = serde_json::to_string(&rule.params)
                    .map_err(|e| StorageError::Corrupted {
                        message: format!("failed to serialize rule params: {e}"),
                    })?;
                transaction.execute(
                    "INSERT INTO standards_rules (id, profile_id, severity, enabled, title, description, category, params, rule_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        &rule.id,
                        profile_id,
                        rule.severity.as_str(),
                        if rule.enabled { 1 } else { 0 },
                        &rule.title,
                        &rule.description,
                        rule.category.as_str(),
                        &params_json,
                        index as i32 + 1, // rule_order starts at 1
                    ],
                )?;
            }

            transaction.commit()?;
            Ok(())
        })
    }

    /// Deletes a custom profile.
    pub fn delete(&self, profile_id: &str) -> StorageResult<bool> {
        self.database.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;

            // Verify profile exists and is not built-in
            let is_builtin: bool = transaction
                .query_row(
                    "SELECT is_builtin FROM standards_profiles WHERE id = ?1",
                    [profile_id],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(false);
            if is_builtin {
                return Err(StorageError::Conflict {
                    message: "cannot delete built-in profile".to_string(),
                });
            }

            // Check if any project is using this profile
            let in_use: bool = transaction
                .query_row(
                    "SELECT 1 FROM project_profiles WHERE profile_id = ?1 LIMIT 1",
                    [profile_id],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
            if in_use {
                return Err(StorageError::Conflict {
                    message: format!(
                        "profile '{}' is assigned to one or more projects",
                        profile_id
                    ),
                });
            }

            let deleted = transaction
                .execute("DELETE FROM standards_profiles WHERE id = ?1", [profile_id])?;

            transaction.commit()?;
            Ok(deleted > 0)
        })
    }

    /// Loads rules for a profile from the given connection.
    fn load_rules_for_profile(
        connection: &Connection,
        profile_id: &str,
    ) -> StorageResult<Vec<Rule>> {
        let mut stmt = connection.prepare(&format!(
            "{SELECT_RULE_COLUMNS} WHERE profile_id = ?1 ORDER BY rule_order"
        ))?;
        let rows = stmt.query_map([profile_id], read_rule_row)?;
        let mut rules = Vec::new();
        for row in rows {
            rules.push(row?);
        }
        Ok(rules)
    }
}

type ProfileRow = (String, String, String, i32, Option<String>, bool, i64, i64);
fn read_profile_row(row: &Row<'_>) -> rusqlite::Result<ProfileRow> {
    Ok((
        row.get(0)?, // id
        row.get(1)?, // name
        row.get(2)?, // description
        row.get(3)?, // version
        row.get(4)?, // base_profile
        row.get(5)?, // is_builtin
        row.get(6)?, // created_at
        row.get(7)?, // updated_at
    ))
}

fn read_rule_row(row: &Row<'_>) -> rusqlite::Result<Rule> {
    let id: String = row.get(0)?;
    let _profile_id: String = row.get(1)?;
    let severity_str: String = row.get(2)?;
    let enabled: bool = row.get(3)?;
    let title: String = row.get(4)?;
    let description: String = row.get(5)?;
    let category_str: String = row.get(6)?;
    let params_json: String = row.get(7)?;
    let _rule_order: i32 = row.get(8)?;

    let severity = match severity_str.as_str() {
        "error" => agentundo_core::standards::Severity::Error,
        "warning" => agentundo_core::standards::Severity::Warning,
        _ => {
            return Err(rusqlite::Error::InvalidColumnType(
                2,
                "severity".into(),
                rusqlite::types::Type::Text,
            ))
        }
    };

    let category = match category_str.as_str() {
        "file-header" => RuleCategory::FileHeader,
        "repository" => RuleCategory::Repository,
        "commit-message" => RuleCategory::CommitMessage,
        "language" => RuleCategory::Language,
        "security" => RuleCategory::Security,
        "custom" => RuleCategory::Custom,
        _ => {
            return Err(rusqlite::Error::InvalidColumnType(
                6,
                "category".into(),
                rusqlite::types::Type::Text,
            ))
        }
    };

    let params = serde_json::from_str(&params_json).unwrap_or(serde_json::Value::Null);

    Ok(Rule {
        id, // RuleId is just a string here, will be validated on use
        severity,
        enabled,
        title,
        description,
        category,
        params,
    })
}

fn profile_from_row(
    row: (String, String, String, i32, Option<String>, bool, i64, i64),
    connection: &Connection,
) -> StorageResult<Profile> {
    let (id, name, description, version, base_profile, is_builtin, created_at, updated_at) = row;

    let rules = SqliteStandardsProfileRepository::load_rules_for_profile(connection, &id)?;

    Ok(Profile {
        id: ProfileId::new(id).map_err(|e| StorageError::Corrupted {
            message: e.to_string(),
        })?,
        name: ProfileName::new(name).map_err(|e| StorageError::Corrupted {
            message: e.to_string(),
        })?,
        description,
        version: version as u32,
        base_profile: base_profile.and_then(|bp| ProfileId::new(bp).ok()),
        rules,
        is_builtin,
        created_at,
        updated_at,
    })
}
