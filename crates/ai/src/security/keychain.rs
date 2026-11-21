// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: keychain.rs
// Author: Ahmet Kiremitci
// Description: Cross-platform secure secret storage using system keychain

//! Secure secret storage abstraction.
//!
//! Uses the `keyring` crate to store API keys and other secrets in the
//! platform's native credential store:
//! - macOS: Keychain Access
//! - Windows: Credential Manager
//! - Linux: Secret Service (libsecret)
//!
//! Falls back to an in-memory store for testing or when the system keychain
//! is unavailable. Secrets are never written to SQLite or logged.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use keyring::Entry;
use thiserror::Error;
use tracing;

/// Errors from keychain operations.
#[derive(Debug, Error)]
pub enum KeychainError {
    #[error("keychain unavailable: {0}")]
    Unavailable(String),
    #[error("secret not found: {0}")]
    NotFound(String),
    #[error("keyring error: {0}")]
    Keyring(#[from] keyring::Error),
    #[error("invalid service name: {0}")]
    InvalidService(String),
}

/// Trait for secret storage backends.
///
/// Allows swapping the real keychain for a mock in tests.
#[async_trait::async_trait]
pub trait SecretStore: Send + Sync {
    /// Stores a secret.
    async fn set(&self, key: &str, secret: &str) -> Result<(), KeychainError>;

    /// Retrieves a secret.
    async fn get(&self, key: &str) -> Result<String, KeychainError>;

    /// Deletes a secret.
    async fn delete(&self, key: &str) -> Result<(), KeychainError>;

    /// Checks if a secret exists.
    async fn exists(&self, key: &str) -> Result<bool, KeychainError>;
}

/// System keychain implementation using the `keyring` crate.
pub struct SystemKeychain {
    service: String,
}

impl SystemKeychain {
    /// Creates a new system keychain for the given service name.
    ///
    /// The service name identifies the application in the system keychain.
    pub fn new(service: &str) -> Result<Self, KeychainError> {
        if service.trim().is_empty() {
            return Err(KeychainError::InvalidService(
                "service name cannot be empty".into(),
            ));
        }
        Ok(Self {
            service: service.to_string(),
        })
    }

    /// Builds the full keyring entry key.
    fn entry(&self, key: &str) -> Result<Entry, KeychainError> {
        Entry::new(&self.service, key).map_err(KeychainError::Keyring)
    }
}

#[async_trait::async_trait]
impl SecretStore for SystemKeychain {
    async fn set(&self, key: &str, secret: &str) -> Result<(), KeychainError> {
        let entry = self.entry(key)?;
        entry.set_password(secret).map_err(KeychainError::Keyring)?;
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<String, KeychainError> {
        let entry = self.entry(key)?;
        entry.get_password().map_err(|e| match e {
            keyring::Error::NoEntry => KeychainError::NotFound(key.into()),
            other => KeychainError::Keyring(other),
        })
    }

    async fn delete(&self, key: &str) -> Result<(), KeychainError> {
        let entry = self.entry(key)?;
        entry.delete_credential().map_err(KeychainError::Keyring)?;
        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool, KeychainError> {
        let entry = self.entry(key)?;
        match entry.get_password() {
            Ok(_) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(e) => Err(KeychainError::Keyring(e)),
        }
    }
}

/// In-memory secret store for testing and fallback.
///
/// **Not secure** - only for tests or when system keychain is unavailable.
#[derive(Debug, Default, Clone)]
pub struct MemorySecretStore {
    data: Arc<Mutex<HashMap<String, String>>>,
}

#[async_trait::async_trait]
impl SecretStore for MemorySecretStore {
    async fn set(&self, key: &str, secret: &str) -> Result<(), KeychainError> {
        self.data
            .lock()
            .unwrap()
            .insert(key.to_string(), secret.to_string());
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<String, KeychainError> {
        self.data
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or_else(|| KeychainError::NotFound(key.into()))
    }

    async fn delete(&self, key: &str) -> Result<(), KeychainError> {
        self.data.lock().unwrap().remove(key);
        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool, KeychainError> {
        Ok(self.data.lock().unwrap().contains_key(key))
    }
}

/// High-level keychain manager for AgentUndo.
///
/// Provides a unified API for storing provider credentials.
/// Automatically falls back to memory store if system keychain fails.
pub struct KeychainManager {
    store: Arc<dyn SecretStore>,
    /// Whether we're using the fallback memory store.
    is_fallback: bool,
}

impl KeychainManager {
    /// Creates a new keychain manager.
    ///
    /// Attempts to use the system keychain; falls back to in-memory store
    /// if unavailable. The `service` parameter identifies the app in the keychain.
    pub async fn new(service: &str) -> Self {
        match SystemKeychain::new(service) {
            Ok(sys) => {
                // Test that the keychain actually works
                let test_key = "__agentundo_test__";
                let test_result = sys.set(test_key, "test").await;
                if test_result.is_ok() {
                    let _ = sys.delete(test_key).await;
                    tracing::info!("Using system keychain for secret storage");
                    Self {
                        store: Arc::new(sys),
                        is_fallback: false,
                    }
                } else {
                    tracing::warn!("System keychain test failed, falling back to memory store");
                    Self {
                        store: Arc::new(MemorySecretStore::default()),
                        is_fallback: true,
                    }
                }
            }
            Err(e) => {
                tracing::warn!(
                    "System keychain unavailable ({}), falling back to memory store",
                    e
                );
                Self {
                    store: Arc::new(MemorySecretStore::default()),
                    is_fallback: true,
                }
            }
        }
    }

    /// Creates a manager with a specific store (for testing).
    pub fn with_store(store: Arc<dyn SecretStore>) -> Self {
        Self {
            store,
            is_fallback: true, // Assume test store is fallback
        }
    }

    /// Returns true if using the fallback memory store.
    pub fn is_fallback(&self) -> bool {
        self.is_fallback
    }

    /// Stores an API key for a provider.
    ///
    /// The key is stored as `{provider_id}:apikey`.
    pub async fn set_api_key(&self, provider_id: &str, api_key: &str) -> Result<(), KeychainError> {
        let key = format!("{}:apikey", provider_id);
        self.store.set(&key, api_key).await
    }

    /// Retrieves an API key for a provider.
    pub async fn get_api_key(&self, provider_id: &str) -> Result<String, KeychainError> {
        let key = format!("{}:apikey", provider_id);
        self.store.get(&key).await
    }

    /// Deletes an API key for a provider.
    pub async fn delete_api_key(&self, provider_id: &str) -> Result<(), KeychainError> {
        let key = format!("{}:apikey", provider_id);
        self.store.delete(&key).await
    }

    /// Checks if an API key exists for a provider.
    pub async fn has_api_key(&self, provider_id: &str) -> Result<bool, KeychainError> {
        let key = format!("{}:apikey", provider_id);
        self.store.exists(&key).await
    }

    /// Stores a generic secret.
    pub async fn set_secret(&self, key: &str, secret: &str) -> Result<(), KeychainError> {
        self.store.set(key, secret).await
    }

    /// Retrieves a generic secret.
    pub async fn get_secret(&self, key: &str) -> Result<String, KeychainError> {
        self.store.get(key).await
    }

    /// Deletes a generic secret.
    pub async fn delete_secret(&self, key: &str) -> Result<(), KeychainError> {
        self.store.delete(key).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_store_roundtrip() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = KeychainManager::with_store(store);

        manager
            .set_api_key("test-provider", "secret-key-123")
            .await
            .unwrap();
        let retrieved = manager.get_api_key("test-provider").await.unwrap();
        assert_eq!(retrieved, "secret-key-123");

        assert!(manager.has_api_key("test-provider").await.unwrap());
        assert!(!manager.has_api_key("other-provider").await.unwrap());

        manager.delete_api_key("test-provider").await.unwrap();
        assert!(!manager.has_api_key("test-provider").await.unwrap());
    }

    #[tokio::test]
    async fn memory_store_generic_secret() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = KeychainManager::with_store(store);

        manager
            .set_secret("custom-key", "custom-value")
            .await
            .unwrap();
        let retrieved = manager.get_secret("custom-key").await.unwrap();
        assert_eq!(retrieved, "custom-value");
    }

    #[tokio::test]
    async fn memory_store_not_found() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = KeychainManager::with_store(store);

        let result = manager.get_api_key("nonexistent").await;
        assert!(matches!(result, Err(KeychainError::NotFound(_))));
    }
}
