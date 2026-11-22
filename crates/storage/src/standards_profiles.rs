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

/// Fallback profile used when a project has no explicit profile assignment.
///
/// The neutral profile carries no rules, so projects without a selection never
/// receive AgentUndo-specific findings.
const FALLBACK_PROFILE_ID: &str = "neutral";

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
        self.database
            .with_connection(|connection| Self::load_profile(connection, id))
    }

    /// Gets the profile assigned to a project, or the neutral profile (no checks)
    /// when none is assigned.
    pub fn get_for_project(&self, project_id: i64) -> StorageResult<Profile> {
        self.database.with_connection(|connection| {
            let profile_id = Self::assigned_profile_id(connection, project_id)?
                .unwrap_or_else(|| FALLBACK_PROFILE_ID.to_string());

            Self::load_profile(connection, &profile_id)?.ok_or_else(|| StorageError::Corrupted {
                message: format!("profile '{}' not found in database", profile_id),
            })
        })
    }

    /// Returns the raw profile assignment of a project.
    ///
    /// Unlike [`Self::get_for_project`], this distinguishes "no selection"
    /// (`None`) from an explicit assignment to any profile, including the
    /// fallback profile.
    pub fn project_profile_id(&self, project_id: i64) -> StorageResult<Option<String>> {
        self.database
            .with_connection(|connection| Self::assigned_profile_id(connection, project_id))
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

    /// Reads the raw profile assignment row for a project, if any.
    ///
    /// Takes a borrowed connection so callers that already hold one (for example
    /// inside [`Database::with_connection`]) never acquire it twice.
    fn assigned_profile_id(
        connection: &Connection,
        project_id: i64,
    ) -> StorageResult<Option<String>> {
        connection
            .query_row(
                "SELECT profile_id FROM project_profiles WHERE project_id = ?1",
                [project_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(StorageError::from)
    }

    /// Loads a complete profile (with rules) by ID using the given connection.
    fn load_profile(connection: &Connection, id: &str) -> StorageResult<Option<Profile>> {
        let row = connection
            .query_row(
                &format!("{SELECT_PROFILE_COLUMNS} WHERE id = ?1"),
                [id],
                read_profile_row,
            )
            .optional()?;
        match row {
            Some(row) => Ok(Some(profile_from_row(row, connection)?)),
            None => Ok(None),
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_dir::DataPaths;
    use crate::storage::Storage;
    use agentundo_core::standards::Severity;
    use agentundo_core::ProjectRepository;

    /// Opens a fresh temporary database seeded by migrations and registers one
    /// project, because `project_profiles.project_id` is a foreign key.
    fn fixture() -> (tempfile::TempDir, Storage, i64) {
        let temp = tempfile::tempdir().expect("temp dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
        let storage = Storage::open(paths).expect("opens");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project dir");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("registers project");
        (temp, storage, project.id.get())
    }

    /// Builds a custom (non-builtin) profile carrying the given rules.
    fn custom_profile(id: &str, name: &str, rule_ids: &[&str]) -> Profile {
        let now = Timestamp::now().as_millis();
        Profile {
            id: ProfileId::new(id).expect("valid id"),
            name: ProfileName::new(name).expect("valid name"),
            description: format!("{name} description"),
            version: 1,
            base_profile: None,
            rules: rule_ids
                .iter()
                .map(|rule_id| Rule {
                    id: (*rule_id).to_string(),
                    severity: Severity::Warning,
                    enabled: true,
                    title: "Test rule".to_string(),
                    description: "Rule used by storage tests".to_string(),
                    category: RuleCategory::Custom,
                    params: serde_json::Value::Null,
                })
                .collect(),
            is_builtin: false,
            created_at: now,
            updated_at: now,
        }
    }

    fn enabled_rule_ids(profile: &Profile) -> Vec<String> {
        let mut ids: Vec<String> = profile
            .enabled_rules()
            .map(|rule| rule.id.clone())
            .collect();
        ids.sort();
        ids
    }

    #[test]
    fn unassigned_project_falls_back_to_the_neutral_profile_without_rules() {
        // Requirements (a) and (b): AgentUndo rules are not forced on projects
        // without a selection, and such projects produce no findings.
        let (_temp, storage, project_id) = fixture();
        let repository = storage.standards_profiles();

        let profile = repository
            .get_for_project(project_id)
            .expect("reads profile");
        assert_eq!(profile.id.as_str(), "neutral");
        assert_eq!(profile.enabled_rules().count(), 0);
        assert!(profile.rules.is_empty());
    }

    #[test]
    fn explicit_assignment_drives_the_active_rules_of_the_selected_profile() {
        // Requirement (c): the selected profile's active rules are what a scan consumes.
        let (_temp, storage, project_id) = fixture();
        let repository = storage.standards_profiles();

        repository
            .set_project_profile(project_id, Some("agentundo-default"))
            .expect("assigns profile");

        let profile = repository
            .get_for_project(project_id)
            .expect("reads profile");
        assert_eq!(profile.id.as_str(), "agentundo-default");
        assert_eq!(
            enabled_rule_ids(&profile),
            vec![
                "AU-HDR-001".to_string(),
                "AU-HDR-002".to_string(),
                "AU-REPO-001".to_string(),
                "AU-REPO-002".to_string(),
            ]
        );
    }

    #[test]
    fn project_profile_id_distinguishes_unassigned_from_explicit_assignment() {
        // Requirement (d): callers can tell "no selection" apart from an explicit
        // assignment, even when the assigned profile is the fallback one.
        let (_temp, storage, project_id) = fixture();
        let repository = storage.standards_profiles();

        assert_eq!(
            repository
                .project_profile_id(project_id)
                .expect("reads assignment"),
            None
        );

        repository
            .set_project_profile(project_id, Some("agentundo-default"))
            .expect("assigns default profile");
        assert_eq!(
            repository
                .project_profile_id(project_id)
                .expect("reads assignment"),
            Some("agentundo-default".to_string())
        );

        repository
            .set_project_profile(project_id, Some("neutral"))
            .expect("assigns neutral profile");
        assert_eq!(
            repository
                .project_profile_id(project_id)
                .expect("reads assignment"),
            Some("neutral".to_string())
        );
        // An explicit neutral assignment is not the same as being unassigned.
        assert_eq!(
            repository
                .get_for_project(project_id)
                .expect("reads profile")
                .id
                .as_str(),
            "neutral"
        );

        repository
            .set_project_profile(project_id, None)
            .expect("unassigns profile");
        assert_eq!(
            repository
                .project_profile_id(project_id)
                .expect("reads assignment"),
            None
        );
    }

    #[test]
    fn custom_profile_crud_roundtrip_and_assignment_lifecycle() {
        let (_temp, storage, project_id) = fixture();
        let repository = storage.standards_profiles();

        // Create a custom profile with rules.
        let created = custom_profile("team-rust", "Team Rust", &["TR-001", "TR-002"]);
        repository.create(&created).expect("creates profile");

        let stored = repository
            .get("team-rust")
            .expect("reads profile")
            .expect("profile exists");
        assert_eq!(stored.name.as_str(), "Team Rust");
        assert!(!stored.is_builtin);
        assert_eq!(enabled_rule_ids(&stored), vec!["TR-001", "TR-002"]);

        // Update the name and the rule set.
        let mut updated = custom_profile("team-rust", "Team Rust Updated", &["TR-003"]);
        updated.version = 2;
        repository
            .update("team-rust", &updated)
            .expect("updates profile");

        let stored = repository
            .get("team-rust")
            .expect("reads profile")
            .expect("profile exists");
        assert_eq!(stored.name.as_str(), "Team Rust Updated");
        assert_eq!(stored.version, 2);
        assert_eq!(enabled_rule_ids(&stored), vec!["TR-003"]);

        // Assigning the profile makes it the effective profile of the project.
        repository
            .set_project_profile(project_id, Some("team-rust"))
            .expect("assigns profile");
        let effective = repository
            .get_for_project(project_id)
            .expect("reads profile");
        assert_eq!(effective.id.as_str(), "team-rust");
        assert_eq!(enabled_rule_ids(&effective), vec!["TR-003"]);

        // A profile that is still assigned cannot be deleted.
        let in_use_error = repository
            .delete("team-rust")
            .expect_err("assigned profile cannot be deleted");
        assert!(matches!(in_use_error, StorageError::Conflict { .. }));

        // After unassigning, deletion succeeds and the profile is gone.
        repository
            .set_project_profile(project_id, None)
            .expect("unassigns profile");
        assert!(repository.delete("team-rust").expect("deletes profile"));
        assert!(repository
            .get("team-rust")
            .expect("reads profile")
            .is_none());

        // Assigning a deleted profile is rejected.
        let assign_error = repository
            .set_project_profile(project_id, Some("team-rust"))
            .expect_err("deleted profile cannot be assigned");
        match assign_error {
            StorageError::NotFound { entity, id } => {
                assert_eq!(entity, "profile");
                assert_eq!(id, "team-rust");
            }
            other => panic!("expected NotFound, got {other:?}"),
        }
    }

    #[test]
    fn builtin_profiles_cannot_be_modified_or_deleted() {
        let (_temp, storage, _project_id) = fixture();
        let repository = storage.standards_profiles();

        let mut builtin = custom_profile("agentundo-default", "Renamed", &["X-001"]);
        builtin.is_builtin = true;
        let update_error = repository
            .update("agentundo-default", &builtin)
            .expect_err("built-in profile cannot be updated");
        assert!(matches!(update_error, StorageError::Conflict { .. }));

        let delete_error = repository
            .delete("agentundo-default")
            .expect_err("built-in profile cannot be deleted");
        assert!(matches!(delete_error, StorageError::Conflict { .. }));

        // The built-in profile and its rules are untouched.
        let stored = repository
            .get("agentundo-default")
            .expect("reads profile")
            .expect("profile exists");
        assert!(stored.is_builtin);
        assert_eq!(stored.name.as_str(), "AgentUndo Default");
        assert_eq!(
            enabled_rule_ids(&stored),
            vec![
                "AU-HDR-001".to_string(),
                "AU-HDR-002".to_string(),
                "AU-REPO-001".to_string(),
                "AU-REPO-002".to_string(),
            ]
        );
    }
}
