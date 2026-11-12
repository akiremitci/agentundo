// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: database.rs
// Author: Ahmet Kiremitci
// Description: SQLite connection management, pragmas and migration bootstrap

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::Connection;

use crate::error::{StorageError, StorageResult};
use crate::migrations;
use crate::permissions::restrict_to_owner;

/// Number of seconds SQLite waits for a competing writer before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// A cloneable handle to the application database.
///
/// The connection is guarded by a mutex: SQLite connections are not `Sync`, and
/// the desktop shell and the CLI both call repositories from arbitrary threads.
/// Clone the handle instead of opening a second connection for the same file.
#[derive(Clone)]
pub struct Database {
    connection: Arc<Mutex<Connection>>,
    path: Option<PathBuf>,
}

impl Database {
    /// Opens (or creates) the database at `path` and applies pending migrations.
    pub fn open(path: impl AsRef<Path>) -> StorageResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|source| StorageError::io("create database directory", source))?;
            }
        }

        let mut connection = Connection::open(&path)?;
        // The database contains project paths and snapshot metadata; keep it
        // owner-only even when the file already existed with looser modes.
        restrict_to_owner(&path, 0o600)?;
        configure(&connection)?;
        migrations::apply(&mut connection)?;

        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            path: Some(path),
        })
    }

    /// Opens a private in-memory database, primarily for tests.
    ///
    /// The schema is identical to a file-backed database, but nothing is
    /// persisted when the last handle is dropped.
    pub fn open_in_memory() -> StorageResult<Self> {
        let mut connection = Connection::open_in_memory()?;
        configure(&connection)?;
        migrations::apply(&mut connection)?;

        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            path: None,
        })
    }

    /// Returns the database file path, or `None` for in-memory databases.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Returns the highest applied schema migration version.
    pub fn schema_version(&self) -> StorageResult<u32> {
        self.with_connection(migrations::current_version)
    }

    /// Runs `action` while holding exclusive access to the connection.
    pub fn with_connection<T>(
        &self,
        action: impl FnOnce(&Connection) -> StorageResult<T>,
    ) -> StorageResult<T> {
        let guard = self.lock()?;
        action(&guard)
    }

    fn lock(&self) -> StorageResult<MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| StorageError::LockPoisoned)
    }
}

/// Applies the durability and integrity pragmas used by every connection.
fn configure(connection: &Connection) -> StorageResult<()> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    // Foreign key enforcement is per connection in SQLite and off by default.
    connection.pragma_update(None, "foreign_keys", "ON")?;
    // WAL keeps readers from blocking the writing recovery path.
    connection.pragma_update(None, "journal_mode", "WAL")?;
    // Data safety first: a committed transaction must survive a power loss.
    connection.pragma_update(None, "synchronous", "FULL")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_in_memory_migrates_the_schema() {
        let database = Database::open_in_memory().expect("opens");
        assert!(database.path().is_none());
        assert_eq!(
            database.schema_version().expect("version"),
            migrations::latest_version()
        );
    }

    #[test]
    fn file_database_persists_schema_and_reopens_cleanly() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("nested").join("agentundo.sqlite3");

        {
            let database = Database::open(&path).expect("opens");
            assert_eq!(database.path(), Some(path.as_path()));
        }

        let reopened = Database::open(&path).expect("reopens");
        assert_eq!(
            reopened.schema_version().expect("version"),
            migrations::latest_version()
        );
    }

    #[test]
    fn foreign_keys_are_enabled_on_every_connection() {
        let database = Database::open_in_memory().expect("opens");
        database
            .with_connection(|connection| {
                let enabled: i64 =
                    connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
                assert_eq!(enabled, 1);
                Ok(())
            })
            .expect("pragma readable");
    }

    #[test]
    fn cloned_handles_share_one_connection_and_see_each_others_writes() {
        let database = Database::open_in_memory().expect("opens");
        let clone = database.clone();

        clone
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO projects (name, root_path, created_at, updated_at) VALUES ('demo', '/work/demo', 1, 1)",
                    [],
                )?;
                Ok(())
            })
            .expect("insert through clone");

        // The write is visible through the original handle, which only holds if
        // both handles share one connection.
        let name: String = database
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT name FROM projects WHERE root_path = '/work/demo'",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(Into::into)
            })
            .expect("read through original");
        assert_eq!(name, "demo");

        // Constraint enforcement behaves identically through either handle.
        let error = clone
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO projects (name, root_path, created_at, updated_at) VALUES ('other', '/work/demo', 2, 2)",
                    [],
                )?;
                Ok(())
            })
            .expect_err("duplicate root path");
        assert!(error.to_string().to_lowercase().contains("unique"));
    }
}
