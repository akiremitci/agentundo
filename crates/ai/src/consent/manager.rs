// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: manager.rs
// Author: Ahmet Kiremitci
// Description: User consent management for AI data transfers

//! User consent management for external AI data transfers.
//!
//! Tracks user consent for sending code/data to AI providers. Consent is
//! scoped by project, provider, model, purpose, and data scope. Consent
//! can be revoked at any time, which blocks future requests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Errors from consent operations.
#[derive(Debug, Error)]
pub enum ConsentError {
    #[error("consent required: {0}")]
    Required(String),
    #[error("consent not found: {0}")]
    NotFound(String),
    #[error("consent expired: {0}")]
    Expired(String),
    #[error("consent revoked: {0}")]
    Revoked(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("invalid consent data: {0}")]
    InvalidData(String),
}

/// Purpose of the AI operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentPurpose {
    CodeReview,
    CodeImprovement,
    StandardsCheck,
    Explanation,
    Generation,
    Other,
}

/// Scope of data being sent to the AI provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataScope {
    /// Only the specific file/function being reviewed.
    Selection,
    /// Entire project context.
    Project,
    /// Project plus dependencies.
    Workspace,
    /// Custom scope (specified in description).
    Custom,
}

/// A single consent record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsentRecord {
    /// Unique identifier for this consent.
    pub id: String,
    /// Project identifier.
    pub project_id: String,
    /// Provider identifier.
    pub provider_id: String,
    /// Model identifier.
    pub model_id: String,
    /// Purpose of the AI operation.
    pub purpose: ConsentPurpose,
    /// Scope of data being sent.
    pub data_scope: DataScope,
    /// Human-readable description of what data is sent.
    pub description: String,
    /// Whether consent is granted.
    pub granted: bool,
    /// When consent was granted/revoked.
    pub decided_at: u64,
    /// When consent expires (0 = never).
    pub expires_at: u64,
    /// Who granted the consent (user identifier).
    pub granted_by: Option<String>,
}

impl ConsentRecord {
    /// Creates a new consent request (not yet decided).
    pub fn new_request(
        project_id: &str,
        provider_id: &str,
        model_id: &str,
        purpose: ConsentPurpose,
        data_scope: DataScope,
        description: &str,
    ) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self {
            id: Uuid::new_v4().to_string(),
            project_id: project_id.to_string(),
            provider_id: provider_id.to_string(),
            model_id: model_id.to_string(),
            purpose,
            data_scope,
            description: description.to_string(),
            granted: false, // Not decided yet
            decided_at: now,
            expires_at: 0, // No expiry by default
            granted_by: None,
        }
    }

    /// Grants this consent.
    pub fn grant(&mut self, granted_by: Option<String>) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.granted = true;
        self.decided_at = now;
        self.granted_by = granted_by;
    }

    /// Revokes this consent.
    pub fn revoke(&mut self) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.granted = false;
        self.decided_at = now;
    }

    /// Sets an expiration time.
    pub fn with_expiry(mut self, duration: Duration) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.expires_at = now + duration.as_secs();
        self
    }

    /// Checks if this consent is currently valid.
    pub fn is_valid(&self) -> bool {
        if !self.granted {
            return false;
        }
        if self.expires_at > 0 {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if now >= self.expires_at {
                return false;
            }
        }
        true
    }

    /// Checks if this consent matches the given criteria.
    pub fn matches(
        &self,
        project_id: &str,
        provider_id: &str,
        model_id: &str,
        purpose: ConsentPurpose,
        data_scope: DataScope,
    ) -> bool {
        self.project_id == project_id
            && self.provider_id == provider_id
            && self.model_id == model_id
            && self.purpose == purpose
            && self.data_scope == data_scope
    }
}

impl std::fmt::Display for ConsentRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Consent({}/{}:{}:{:?})",
            self.project_id, self.provider_id, self.model_id, self.purpose
        )
    }
}

/// Consent decision for UI presentation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsentDecision {
    /// The consent record ID.
    pub consent_id: String,
    /// Whether consent was granted.
    pub granted: bool,
    /// Optional reason if denied.
    pub reason: Option<String>,
}

/// In-memory consent storage (can be replaced with persistent storage).
#[derive(Debug, Default)]
struct MemoryConsentStorage {
    // Key: (project_id, provider_id, model_id, purpose, data_scope) -> ConsentRecord
    data: HashMap<ConsentKey, ConsentRecord>,
    // Also index by consent ID for revocation
    by_id: HashMap<String, ConsentKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct ConsentKey {
    project_id: String,
    provider_id: String,
    model_id: String,
    purpose: ConsentPurpose,
    data_scope: DataScope,
}

impl MemoryConsentStorage {
    fn make_key(
        project_id: &str,
        provider_id: &str,
        model_id: &str,
        purpose: ConsentPurpose,
        data_scope: DataScope,
    ) -> ConsentKey {
        ConsentKey {
            project_id: project_id.to_string(),
            provider_id: provider_id.to_string(),
            model_id: model_id.to_string(),
            purpose,
            data_scope,
        }
    }

    fn get(&self, key: &ConsentKey) -> Option<ConsentRecord> {
        self.data.get(key).cloned()
    }

    fn get_by_id(&self, id: &str) -> Option<ConsentRecord> {
        self.by_id
            .get(id)
            .and_then(|key| self.data.get(key).cloned())
    }

    fn insert(&mut self, record: ConsentRecord) {
        let key = Self::make_key(
            &record.project_id,
            &record.provider_id,
            &record.model_id,
            record.purpose,
            record.data_scope,
        );
        self.by_id.insert(record.id.clone(), key.clone());
        self.data.insert(key, record);
    }

    fn remove(&mut self, key: &ConsentKey) {
        if let Some(record) = self.data.remove(key) {
            self.by_id.remove(&record.id);
        }
    }

    fn list_for_project(&self, project_id: &str) -> Vec<ConsentRecord> {
        self.data
            .values()
            .filter(|r| r.project_id == project_id)
            .cloned()
            .collect()
    }
}

/// Consent manager for tracking user approvals.
pub struct ConsentManager {
    storage: Arc<Mutex<MemoryConsentStorage>>,
    /// Default expiry for new consents (None = no expiry).
    default_expiry: Option<Duration>,
}

impl ConsentManager {
    /// Creates a new consent manager.
    pub fn new() -> Self {
        Self {
            storage: Arc::new(Mutex::new(MemoryConsentStorage::default())),
            default_expiry: None,
        }
    }

    /// Creates a consent manager with default expiry.
    pub fn with_expiry(expiry: Duration) -> Self {
        Self {
            storage: Arc::new(Mutex::new(MemoryConsentStorage::default())),
            default_expiry: Some(expiry),
        }
    }

    /// Requests consent for an AI operation.
    ///
    /// Returns an existing valid consent if one exists, or creates a new
    /// pending consent request that must be decided by the user.
    pub fn request_consent(
        &self,
        project_id: &str,
        provider_id: &str,
        model_id: &str,
        purpose: ConsentPurpose,
        data_scope: DataScope,
        description: &str,
    ) -> Result<ConsentRecord, ConsentError> {
        let mut storage = self.storage.lock().unwrap();
        let key =
            MemoryConsentStorage::make_key(project_id, provider_id, model_id, purpose, data_scope);

        // Check for existing valid consent
        if let Some(record) = storage.get(&key) {
            if record.is_valid() {
                return Ok(record);
            }
            // Expired or revoked - remove and create new request
            storage.remove(&key);
        }

        // Create new consent request
        let mut record = ConsentRecord::new_request(
            project_id,
            provider_id,
            model_id,
            purpose,
            data_scope,
            description,
        );
        if let Some(expiry) = self.default_expiry {
            record = record.with_expiry(expiry);
        }
        storage.insert(record.clone());
        Ok(record)
    }

    /// Grants consent for a pending request.
    pub fn grant_consent(
        &self,
        consent_id: &str,
        granted_by: Option<String>,
    ) -> Result<ConsentRecord, ConsentError> {
        let mut storage = self.storage.lock().unwrap();

        let key = storage
            .by_id
            .get(consent_id)
            .cloned()
            .ok_or_else(|| ConsentError::NotFound(consent_id.to_string()))?;

        let mut record = storage
            .data
            .get_mut(&key)
            .ok_or_else(|| ConsentError::NotFound(consent_id.to_string()))?
            .clone();

        if record.granted {
            return Err(ConsentError::InvalidData("consent already granted".into()));
        }

        record.grant(granted_by);
        storage.insert(record.clone());
        Ok(record)
    }

    /// Revokes consent.
    pub fn revoke_consent(&self, consent_id: &str) -> Result<ConsentRecord, ConsentError> {
        let mut storage = self.storage.lock().unwrap();

        let key = storage
            .by_id
            .get(consent_id)
            .cloned()
            .ok_or_else(|| ConsentError::NotFound(consent_id.to_string()))?;

        let mut record = storage
            .data
            .get_mut(&key)
            .ok_or_else(|| ConsentError::NotFound(consent_id.to_string()))?
            .clone();

        if !record.granted {
            return Err(ConsentError::InvalidData("consent not granted".into()));
        }

        record.revoke();
        storage.insert(record.clone());
        Ok(record)
    }

    /// Checks if consent is granted and valid for the given criteria.
    pub fn check_consent(
        &self,
        project_id: &str,
        provider_id: &str,
        model_id: &str,
        purpose: ConsentPurpose,
        data_scope: DataScope,
    ) -> Result<ConsentRecord, ConsentError> {
        let storage = self.storage.lock().unwrap();
        let key =
            MemoryConsentStorage::make_key(project_id, provider_id, model_id, purpose, data_scope);

        storage.get(&key).filter(|r| r.is_valid()).ok_or_else(|| {
            ConsentError::Required(format!(
                "consent required for {}/{} (purpose: {:?}, scope: {:?})",
                provider_id, model_id, purpose, data_scope
            ))
        })
    }

    /// Gets a consent record by ID.
    pub fn get_consent(&self, consent_id: &str) -> Result<ConsentRecord, ConsentError> {
        let storage = self.storage.lock().unwrap();
        storage
            .get_by_id(consent_id)
            .ok_or_else(|| ConsentError::NotFound(consent_id.to_string()))
    }

    /// Lists all consents for a project.
    pub fn list_consents(&self, project_id: &str) -> Vec<ConsentRecord> {
        let storage = self.storage.lock().unwrap();
        storage.list_for_project(project_id)
    }

    /// Removes expired/revoked consents (cleanup).
    pub fn cleanup(&self) {
        let mut storage = self.storage.lock().unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        // Collect keys to remove
        let keys_to_remove: Vec<ConsentKey> = storage
            .data
            .iter()
            .filter(|(_, record)| record.expires_at > 0 && now >= record.expires_at)
            .map(|(key, _)| key.clone())
            .collect();

        for key in keys_to_remove {
            storage.data.remove(&key);
        }

        // Rebuild by_id index
        storage.by_id.clear();
        let entries: Vec<(ConsentKey, ConsentRecord)> = storage
            .data
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (key, record) in entries {
            storage.by_id.insert(record.id.clone(), key.clone());
        }
    }

    /// Resets all consents (for testing).
    pub fn reset(&self) {
        let mut storage = self.storage.lock().unwrap();
        storage.data.clear();
        storage.by_id.clear();
    }
}

impl Default for ConsentManager {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for ConsentManager {
    fn clone(&self) -> Self {
        Self {
            storage: self.storage.clone(),
            default_expiry: self.default_expiry,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn consent_request_creates_pending() {
        let manager = ConsentManager::new();

        let record = manager
            .request_consent(
                "project-1",
                "ollama:local",
                "llama3.1:8b",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                "Reviewing function foo()",
            )
            .unwrap();

        assert!(!record.granted);
        assert_eq!(record.project_id, "project-1");
        assert_eq!(record.provider_id, "ollama:local");
        assert_eq!(record.model_id, "llama3.1:8b");
        assert_eq!(record.purpose, ConsentPurpose::CodeReview);
        assert_eq!(record.data_scope, DataScope::Selection);
    }

    #[test]
    fn consent_grant_and_check() {
        let manager = ConsentManager::new();

        let record = manager
            .request_consent(
                "project-1",
                "ollama:local",
                "llama3.1:8b",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                "Reviewing function foo()",
            )
            .unwrap();

        let consent_id = record.id.clone();

        // Grant consent
        let granted = manager
            .grant_consent(&consent_id, Some("user-1".to_string()))
            .unwrap();
        assert!(granted.granted);
        assert_eq!(granted.granted_by, Some("user-1".into()));

        // Check consent - should succeed
        let checked = manager
            .check_consent(
                "project-1",
                "ollama:local",
                "llama3.1:8b",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
            )
            .unwrap();
        assert!(checked.granted);
    }

    #[test]
    fn consent_revoked_blocks_future() {
        let manager = ConsentManager::new();

        let record = manager
            .request_consent(
                "project-1",
                "ollama:local",
                "llama3.1:8b",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                "Reviewing function foo()",
            )
            .unwrap();

        let consent_id = record.id.clone();
        manager.grant_consent(&consent_id, None).unwrap();

        // Revoke
        manager.revoke_consent(&consent_id).unwrap();

        // Check should fail
        let result = manager.check_consent(
            "project-1",
            "ollama:local",
            "llama3.1:8b",
            ConsentPurpose::CodeReview,
            DataScope::Selection,
        );
        assert!(matches!(result, Err(ConsentError::Required(_))));
    }

    #[test]
    fn consent_expired_blocks_future() {
        let manager = ConsentManager::with_expiry(Duration::from_secs(1)); // 1 second expiry

        let record = manager
            .request_consent(
                "project-1",
                "ollama:local",
                "llama3.1:8b",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                "Reviewing function foo()",
            )
            .unwrap();

        let consent_id = record.id.clone();
        manager.grant_consent(&consent_id, None).unwrap();

        // Wait for expiry
        std::thread::sleep(Duration::from_secs(2));

        // Check should fail
        let result = manager.check_consent(
            "project-1",
            "ollama:local",
            "llama3.1:8b",
            ConsentPurpose::CodeReview,
            DataScope::Selection,
        );
        assert!(matches!(result, Err(ConsentError::Required(_))));
    }

    #[test]
    fn consent_scope_mismatch_blocks() {
        let manager = ConsentManager::new();

        // Grant for Selection scope
        let record = manager
            .request_consent(
                "project-1",
                "ollama:local",
                "llama3.1:8b",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                "Reviewing function foo()",
            )
            .unwrap();
        manager.grant_consent(&record.id, None).unwrap();

        // Request for Project scope - should fail
        let result = manager.check_consent(
            "project-1",
            "ollama:local",
            "llama3.1:8b",
            ConsentPurpose::CodeReview,
            DataScope::Project,
        );
        assert!(matches!(result, Err(ConsentError::Required(_))));
    }

    #[test]
    fn consent_purpose_mismatch_blocks() {
        let manager = ConsentManager::new();

        // Grant for CodeReview
        let record = manager
            .request_consent(
                "project-1",
                "ollama:local",
                "llama3.1:8b",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                "Reviewing function foo()",
            )
            .unwrap();
        manager.grant_consent(&record.id, None).unwrap();

        // Request for CodeImprovement - should fail
        let result = manager.check_consent(
            "project-1",
            "ollama:local",
            "llama3.1:8b",
            ConsentPurpose::CodeImprovement,
            DataScope::Selection,
        );
        assert!(matches!(result, Err(ConsentError::Required(_))));
    }

    #[test]
    fn consent_list_for_project() {
        let manager = ConsentManager::new();

        manager
            .request_consent(
                "project-1",
                "p1",
                "m1",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                "d1",
            )
            .unwrap();
        manager
            .request_consent(
                "project-1",
                "p2",
                "m2",
                ConsentPurpose::CodeImprovement,
                DataScope::Project,
                "d2",
            )
            .unwrap();
        manager
            .request_consent(
                "project-2",
                "p1",
                "m1",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                "d3",
            )
            .unwrap();

        let project1_consents = manager.list_consents("project-1");
        assert_eq!(project1_consents.len(), 2);

        let project2_consents = manager.list_consents("project-2");
        assert_eq!(project2_consents.len(), 1);
    }
}
