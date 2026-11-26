// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: app_settings.rs
// Author: Ahmet Kiremitci
// Description: Durable key/value settings owned by the desktop shell

//! Small durable key/value store for desktop preferences.
//!
//! The desktop shell must be able to answer questions such as "is monitoring
//! paused?" while no window exists, so these values cannot live in the webview's
//! `localStorage`. They are kept in the same SQLite database as the rest of the
//! state, which also gives them the same backup and locking behaviour.
//!
//! The store is deliberately untyped: it is a bounded bag of string values and
//! the caller owns the meaning of each key. Both keys and values are validated
//! so a caller cannot store an unbounded blob here.

use std::collections::BTreeMap;

use agentundo_core::Timestamp;
use rusqlite::{params, OptionalExtension};

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// Maximum accepted key length.
const MAX_KEY_LENGTH: usize = 128;
/// Maximum accepted value length.
const MAX_VALUE_LENGTH: usize = 4096;

/// SQLite-backed key/value store for desktop preferences.
#[derive(Clone)]
pub struct SqliteSettingsRepository {
    database: Database,
}

impl SqliteSettingsRepository {
    /// Creates a repository that uses the given database handle.
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    /// Reads the stored value of a key.
    pub fn get(&self, key: &str) -> StorageResult<Option<String>> {
        validate_key(key)?;
        self.database.with_connection(|connection| {
            let value = connection
                .query_row(
                    "SELECT value FROM app_settings WHERE key = ?1",
                    params![key],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            Ok(value)
        })
    }

    /// Stores a value, replacing any previous one.
    pub fn set(&self, key: &str, value: &str) -> StorageResult<()> {
        validate_key(key)?;
        validate_value(value)?;
        self.database.with_connection(|connection| {
            connection.execute(
                "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, \
                 updated_at = excluded.updated_at",
                params![key, value, Timestamp::now().as_millis()],
            )?;
            Ok(())
        })
    }

    /// Removes a key and reports whether a row was deleted.
    pub fn remove(&self, key: &str) -> StorageResult<bool> {
        validate_key(key)?;
        self.database.with_connection(|connection| {
            let removed =
                connection.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?;
            Ok(removed > 0)
        })
    }

    /// Reads a boolean setting, mapping the two stored spellings.
    ///
    /// Any other stored text is a corruption, not a silent `false`: treating an
    /// unreadable value as "off" could re-enable a watcher the user paused.
    pub fn get_bool(&self, key: &str) -> StorageResult<Option<bool>> {
        match self.get(key)?.as_deref() {
            None => Ok(None),
            Some("true") => Ok(Some(true)),
            Some("false") => Ok(Some(false)),
            Some(other) => Err(StorageError::Corrupted {
                message: format!("setting '{key}' holds a non-boolean value: {other}"),
            }),
        }
    }

    /// Stores a boolean setting in its canonical spelling.
    pub fn set_bool(&self, key: &str, value: bool) -> StorageResult<()> {
        self.set(key, if value { "true" } else { "false" })
    }

    /// Returns every stored setting as a key/value map.
    pub fn entries(&self) -> StorageResult<BTreeMap<String, String>> {
        self.database.with_connection(|connection| {
            let mut statement = connection.prepare("SELECT key, value FROM app_settings")?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut entries = BTreeMap::new();
            for row in rows {
                let (key, value) = row?;
                entries.insert(key, value);
            }
            Ok(entries)
        })
    }
}

fn validate_key(key: &str) -> StorageResult<()> {
    if key.trim().is_empty() {
        return Err(StorageError::InvalidInput {
            message: "setting key must not be empty".to_string(),
        });
    }
    if key.len() > MAX_KEY_LENGTH {
        return Err(StorageError::InvalidInput {
            message: format!("setting key is longer than {MAX_KEY_LENGTH} bytes"),
        });
    }
    Ok(())
}

fn validate_value(value: &str) -> StorageResult<()> {
    if value.len() > MAX_VALUE_LENGTH {
        return Err(StorageError::InvalidInput {
            message: format!("setting value is longer than {MAX_VALUE_LENGTH} bytes"),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_dir::DataPaths;
    use crate::storage::Storage;

    fn repository() -> (tempfile::TempDir, SqliteSettingsRepository) {
        let temp = tempfile::tempdir().expect("temp dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
        let storage = Storage::open(paths).expect("opens");
        let repository = SqliteSettingsRepository::new(storage.database().clone());
        (temp, repository)
    }

    #[test]
    fn values_round_trip_and_are_overwritten() {
        let (_temp, repository) = repository();
        assert_eq!(repository.get("monitor.paused").expect("reads"), None);

        repository.set("monitor.paused", "true").expect("writes");
        assert_eq!(
            repository.get("monitor.paused").expect("reads"),
            Some("true".to_string())
        );

        repository.set("monitor.paused", "false").expect("writes");
        assert_eq!(
            repository.get("monitor.paused").expect("reads"),
            Some("false".to_string())
        );
    }

    #[test]
    fn booleans_use_the_canonical_spelling() {
        let (_temp, repository) = repository();
        repository
            .set_bool("watcher.enabled", true)
            .expect("writes");
        assert_eq!(
            repository.get("watcher.enabled").expect("reads"),
            Some("true".to_string())
        );
        assert_eq!(
            repository.get_bool("watcher.enabled").expect("reads"),
            Some(true)
        );
        assert_eq!(repository.get_bool("missing").expect("reads"), None);
    }

    #[test]
    fn a_non_boolean_value_is_reported_as_corruption() {
        let (_temp, repository) = repository();
        repository.set("watcher.enabled", "yes").expect("writes");
        let error = repository
            .get_bool("watcher.enabled")
            .expect_err("must reject");
        assert!(matches!(error, StorageError::Corrupted { .. }), "{error:?}");
    }

    #[test]
    fn remove_reports_whether_a_row_existed() {
        let (_temp, repository) = repository();
        repository.set("key", "value").expect("writes");
        assert!(repository.remove("key").expect("removes"));
        assert!(!repository.remove("key").expect("removes"));
    }

    #[test]
    fn invalid_keys_and_oversized_values_are_rejected() {
        let (_temp, repository) = repository();
        assert!(matches!(
            repository.set("", "value"),
            Err(StorageError::InvalidInput { .. })
        ));
        assert!(matches!(
            repository.set("key", &"x".repeat(MAX_VALUE_LENGTH + 1)),
            Err(StorageError::InvalidInput { .. })
        ));
    }

    #[test]
    fn entries_lists_every_stored_value() {
        let (_temp, repository) = repository();
        repository.set("a", "1").expect("writes");
        repository.set("b", "2").expect("writes");
        let entries = repository.entries().expect("lists");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries.get("a").map(String::as_str), Some("1"));
        assert_eq!(entries.get("b").map(String::as_str), Some("2"));
    }
}
