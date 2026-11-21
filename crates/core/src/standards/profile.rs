// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: profile.rs
// Author: Ahmet Kiremitci
// Description: Standards profile types and validation

//! Standards profile domain types.
//!
//! A profile is a named collection of rules with severity and enabled state.
//! Profiles can be built-in (shipped with AgentUndo) or custom (user-created).

use std::collections::HashMap;
use std::fmt;

use crate::standards::Severity;
use crate::Timestamp;
use serde::{Deserialize, Serialize};

/// Unique profile identifier (slug-like, user-provided).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProfileId(String);

impl ProfileId {
    /// Creates a new profile ID after validation.
    ///
    /// Valid IDs are non-empty, ASCII, lowercase with hyphens/underscores,
    /// max 64 characters.
    pub fn new(id: impl Into<String>) -> Result<Self, ProfileIdError> {
        let id = id.into();
        validate_profile_id(&id)?;
        Ok(Self(id))
    }

    /// Returns the inner string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl AsRef<str> for ProfileId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Errors when creating a ProfileId.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileIdError {
    #[error("profile id must not be empty")]
    Empty,
    #[error("profile id must be 64 characters or fewer")]
    TooLong,
    #[error(
        "profile id must contain only lowercase ASCII letters, digits, hyphens and underscores"
    )]
    InvalidCharacters,
}

fn validate_profile_id(id: &str) -> Result<(), ProfileIdError> {
    if id.is_empty() {
        return Err(ProfileIdError::Empty);
    }
    if id.len() > 64 {
        return Err(ProfileIdError::TooLong);
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(ProfileIdError::InvalidCharacters);
    }
    Ok(())
}

/// Human-readable profile name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProfileName(String);

impl ProfileName {
    pub fn new(name: impl Into<String>) -> Result<Self, ProfileNameError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ProfileNameError::Empty);
        }
        if name.len() > 128 {
            return Err(ProfileNameError::TooLong);
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProfileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl AsRef<str> for ProfileName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileNameError {
    #[error("profile name must not be empty")]
    Empty,
    #[error("profile name must be 128 characters or fewer")]
    TooLong,
}

/// Rule categories for UI grouping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleCategory {
    FileHeader,
    Repository,
    CommitMessage,
    Language,
    Security,
    Custom,
}

impl RuleCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FileHeader => "file-header",
            Self::Repository => "repository",
            Self::CommitMessage => "commit-message",
            Self::Language => "language",
            Self::Security => "security",
            Self::Custom => "custom",
        }
    }
}

/// A single rule within a profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// Stable rule identifier.
    pub id: String, // RuleId as string for flexibility
    /// Severity of the findings the rule produces.
    pub severity: Severity,
    /// Whether the rule is active in this profile.
    pub enabled: bool,
    /// Short English title shown next to a finding.
    pub title: String,
    /// What the rule requires, in one or two sentences.
    pub description: String,
    /// Category for grouping in the UI.
    pub category: RuleCategory,
    /// Extensible parameters for future rule configuration.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
}

/// A complete standards profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// Unique profile identifier.
    pub id: ProfileId,
    /// Human-readable profile name.
    pub name: ProfileName,
    /// Description of what this profile checks.
    pub description: String,
    /// Profile schema version.
    pub version: u32,
    /// Optional base profile for inheritance (not yet implemented).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_profile: Option<ProfileId>,
    /// Rules in this profile.
    pub rules: Vec<Rule>,
    /// Whether this is a built-in profile (cannot be deleted).
    pub is_builtin: bool,
    /// Creation timestamp as milliseconds since epoch.
    pub created_at: i64,
    /// Last modification timestamp as milliseconds since epoch.
    pub updated_at: i64,
}

impl Profile {
    /// Returns only the enabled rules.
    pub fn enabled_rules(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|r| r.enabled)
    }
}

/// Profile registry with built-in defaults and custom profiles.
#[derive(Debug, Default)]
pub struct ProfileRegistry {
    builtins: HashMap<ProfileId, Profile>,
    customs: HashMap<ProfileId, Profile>,
}

impl ProfileRegistry {
    /// Creates a new registry with the built-in default profile.
    pub fn new() -> Self {
        let mut registry = Self::default();
        registry.register_builtin(default_profile());
        registry.register_builtin(neutral_profile());
        registry
    }

    /// Registers a built-in profile (cannot be deleted or modified).
    pub fn register_builtin(&mut self, profile: Profile) {
        self.builtins.insert(profile.id.clone(), profile);
    }

    /// Registers a custom profile.
    pub fn register_custom(&mut self, profile: Profile) {
        self.customs.insert(profile.id.clone(), profile);
    }

    /// Returns all profiles (built-in first, then custom, both sorted by name).
    pub fn list(&self) -> Vec<&Profile> {
        let mut profiles: Vec<_> = self
            .builtins
            .values()
            .chain(self.customs.values())
            .collect();
        profiles.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
        profiles
    }

    /// Returns a profile by ID (checks built-ins first, then customs).
    pub fn get(&self, id: &ProfileId) -> Option<&Profile> {
        self.builtins.get(id).or_else(|| self.customs.get(id))
    }

    /// Returns a mutable reference to a custom profile.
    pub fn get_custom_mut(&mut self, id: &ProfileId) -> Option<&mut Profile> {
        self.customs.get_mut(id)
    }

    /// Clones a profile (built-in or custom) as a new custom profile.
    pub fn clone_profile(
        &self,
        source_id: &ProfileId,
        new_id: ProfileId,
        new_name: ProfileName,
    ) -> Result<Profile, CloneProfileError> {
        let source = self
            .get(source_id)
            .ok_or(CloneProfileError::SourceNotFound)?;
        if self.builtins.contains_key(&new_id) || self.customs.contains_key(&new_id) {
            return Err(CloneProfileError::IdExists);
        }
        let now = Timestamp::now().as_millis();
        let mut clone = source.clone();
        clone.id = new_id;
        clone.name = new_name;
        clone.is_builtin = false;
        clone.base_profile = Some(source_id.clone());
        clone.created_at = now;
        clone.updated_at = now;
        Ok(clone)
    }

    /// Removes a custom profile (fails if built-in or not found).
    pub fn remove_custom(&mut self, id: &ProfileId) -> Result<Profile, RemoveProfileError> {
        if self.builtins.contains_key(id) {
            return Err(RemoveProfileError::IsBuiltin);
        }
        self.customs.remove(id).ok_or(RemoveProfileError::NotFound)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CloneProfileError {
    #[error("source profile not found")]
    SourceNotFound,
    #[error("profile with this ID already exists")]
    IdExists,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RemoveProfileError {
    #[error("cannot remove built-in profile")]
    IsBuiltin,
    #[error("profile not found")]
    NotFound,
}

/// Returns the built-in AgentUndo default profile.
pub fn default_profile() -> Profile {
    let now = Timestamp::now().as_millis();
    Profile {
        id: ProfileId::new("agentundo-default").expect("valid id"),
        name: ProfileName::new("AgentUndo Default").expect("valid name"),
        description: "Default standards profile shipped with AgentUndo. Checks file headers, LICENSE, and README.".to_string(),
        version: 1,
        base_profile: None,
        rules: vec![
            Rule {
                id: "AU-HDR-001".to_string(),
                severity: Severity::Error,
                enabled: true,
                title: "Missing source header".to_string(),
                description: "Every supported source or documentation file starts with the standards header block: Copyright, license notice, File, Author and Description.".to_string(),
                category: RuleCategory::FileHeader,
                params: serde_json::Value::Null,
            },
            Rule {
                id: "AU-HDR-002".to_string(),
                severity: Severity::Warning,
                enabled: true,
                title: "Header names another file".to_string(),
                description: "The File field of the header block must name the file that carries it.".to_string(),
                category: RuleCategory::FileHeader,
                params: serde_json::Value::Null,
            },
            Rule {
                id: "AU-REPO-001".to_string(),
                severity: Severity::Error,
                enabled: true,
                title: "Missing LICENSE".to_string(),
                description: "The project root contains a LICENSE file.".to_string(),
                category: RuleCategory::Repository,
                params: serde_json::Value::Null,
            },
            Rule {
                id: "AU-REPO-002".to_string(),
                severity: Severity::Warning,
                enabled: true,
                title: "Missing README".to_string(),
                description: "The project root contains a README.md.".to_string(),
                category: RuleCategory::Repository,
                params: serde_json::Value::Null,
            },
        ],
        is_builtin: true,
        created_at: now,
        updated_at: now,
    }
}

/// Returns a neutral, empty profile for projects that opt out of standards checks.
pub fn neutral_profile() -> Profile {
    let now = Timestamp::now().as_millis();
    Profile {
        id: ProfileId::new("neutral").expect("valid id"),
        name: ProfileName::new("Neutral (no checks)").expect("valid name"),
        description:
            "No standards checks. Use for projects that do not follow AgentUndo conventions."
                .to_string(),
        version: 1,
        base_profile: None,
        rules: vec![],
        is_builtin: true,
        created_at: now,
        updated_at: now,
    }
}
