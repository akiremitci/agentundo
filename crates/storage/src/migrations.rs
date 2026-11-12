// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: migrations.rs
// Author: Ahmet Kiremitci
// Description: Versioned SQL migration runner tracked in schema_migrations

use agentundo_core::Timestamp;
use rusqlite::{params, Connection, TransactionBehavior};

use crate::error::{StorageError, StorageResult};

/// A single numbered schema migration.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    /// Strictly increasing version, starting at 1.
    pub version: u32,
    /// Stable name recorded in `schema_migrations`.
    pub name: &'static str,
    /// SQL applied when the migration is first seen.
    pub sql: &'static str,
}

/// Every migration known to this build, in application order.
///
/// Migrations are append-only: never edit an applied migration, add a new one.
pub const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "initial_schema",
    sql: include_str!("migrations/001_initial_schema.sql"),
}];

const CREATE_SCHEMA_MIGRATIONS: &str = "
    CREATE TABLE IF NOT EXISTS schema_migrations (
        version    INTEGER PRIMARY KEY,
        name       TEXT    NOT NULL,
        applied_at INTEGER NOT NULL
    ) STRICT;
";

/// Returns the newest known schema version.
pub fn latest_version() -> u32 {
    MIGRATIONS.last().map_or(0, |migration| migration.version)
}

/// Applies all pending migrations and returns the resulting schema version.
///
/// Each migration runs in its own immediate transaction together with its
/// `schema_migrations` bookkeeping row, so a failed migration leaves the
/// database at the previous version instead of a half-applied schema.
pub fn apply(connection: &mut Connection) -> StorageResult<u32> {
    validate_sequence()?;
    connection.execute_batch(CREATE_SCHEMA_MIGRATIONS)?;

    let already_applied = current_version(connection)?;
    let latest = latest_version();

    // Refuse to touch a database written by a newer build: its schema may
    // contain tables or columns this binary does not understand, and applying
    // older migrations on top would corrupt it.
    if already_applied > latest {
        return Err(StorageError::Migration {
            version: already_applied,
            message: format!(
                "database schema version {already_applied} is newer than this build's {latest}"
            ),
        });
    }

    for migration in MIGRATIONS
        .iter()
        .filter(|migration| migration.version > already_applied)
    {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction
            .execute_batch(migration.sql)
            .map_err(|source| StorageError::Migration {
                version: migration.version,
                message: format!("{}: {source}", migration.name),
            })?;
        transaction.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            params![
                i64::from(migration.version),
                migration.name,
                Timestamp::now().as_millis()
            ],
        )?;
        transaction.commit()?;
    }

    current_version(connection)
}

/// Reads the highest applied migration version.
///
/// Callers must ensure `schema_migrations` exists, which [`apply`] guarantees
/// for every database opened through [`crate::Database`].
pub fn current_version(connection: &Connection) -> StorageResult<u32> {
    let version: i64 = connection.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;
    u32::try_from(version).map_err(|_| StorageError::Corrupted {
        message: format!("schema version {version} is out of range"),
    })
}

/// Verifies that migrations are unique and contiguous starting at 1.
fn validate_sequence() -> StorageResult<()> {
    for (index, migration) in MIGRATIONS.iter().enumerate() {
        let expected = u32::try_from(index)
            .map(|index| index + 1)
            .unwrap_or(u32::MAX);
        if migration.version != expected {
            return Err(StorageError::Migration {
                version: migration.version,
                message: format!("expected migration version {expected} at position {index}"),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn migrated_connection() -> Connection {
        let mut connection = Connection::open_in_memory().expect("in-memory database");
        apply(&mut connection).expect("migrations apply");
        connection
    }

    #[test]
    fn migrations_are_contiguous_starting_at_one() {
        validate_sequence().expect("valid sequence");
        assert_eq!(latest_version(), 1);
    }

    #[test]
    fn applying_migrations_records_the_latest_version() {
        let connection = migrated_connection();
        assert_eq!(
            current_version(&connection).expect("version"),
            latest_version()
        );
    }

    #[test]
    fn applying_twice_is_idempotent() {
        let mut connection = migrated_connection();
        apply(&mut connection).expect("second apply");
        assert_eq!(
            current_version(&connection).expect("version"),
            latest_version()
        );

        let recorded: i64 = connection
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(recorded, i64::from(latest_version()));
    }

    #[test]
    fn refuses_a_database_written_by_a_newer_build() {
        let mut connection = migrated_connection();
        let future_version = latest_version() + 1;
        connection
            .execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, 'future_schema', 0)",
                [i64::from(future_version)],
            )
            .expect("simulate newer build");

        let error = apply(&mut connection).expect_err("newer schema must be rejected");
        assert!(error.to_string().contains("newer than this build"));
        assert!(
            matches!(error, StorageError::Migration { version, .. } if version == future_version)
        );
        assert_eq!(
            current_version(&connection).expect("version"),
            future_version
        );
    }

    #[test]
    fn change_tracking_tables_enforce_the_core_contract() {
        let connection = migrated_connection();
        connection
            .execute_batch("PRAGMA foreign_keys = ON;")
            .expect("enable foreign keys");

        connection
            .execute(
                "INSERT INTO projects (id, name, root_path, created_at, updated_at) VALUES (1, 'demo', '/work/demo', 1, 1)",
                [],
            )
            .expect("project");
        connection
            .execute(
                "INSERT INTO sessions (id, project_id, started_at) VALUES (1, 1, 1)",
                [],
            )
            .expect("session");
        connection
            .execute(
                "INSERT INTO operations (id, session_id, kind, created_at) VALUES (1, 1, 'agent', 1)",
                [],
            )
            .expect("operation");
        connection
            .execute(
                "INSERT INTO change_sets (id, project_id, session_id, operation_id, created_at) VALUES (1, 1, 1, 1, 1)",
                [],
            )
            .expect("change set");

        // session_id and operation_id are mandatory, matching `ChangeSet`.
        let error = connection
            .execute(
                "INSERT INTO change_sets (project_id, session_id, operation_id, created_at) VALUES (1, NULL, 1, 1)",
                [],
            )
            .expect_err("null session must be rejected");
        assert!(error.to_string().to_lowercase().contains("not null"));

        connection
            .execute(
                "INSERT INTO file_changes (change_set_id, path, change_kind, before_size, after_size, before_executable, after_executable) VALUES (1, 'src/lib.rs', 'modified', 1, 2, 0, 1)",
                [],
            )
            .expect("file change");

        // A path appears at most once per change set.
        let error = connection
            .execute(
                "INSERT INTO file_changes (change_set_id, path, change_kind) VALUES (1, 'src/lib.rs', 'modified')",
                [],
            )
            .expect_err("duplicate path must be rejected");
        assert!(error.to_string().to_lowercase().contains("unique"));

        // Sizes must be non-negative when present.
        let error = connection
            .execute(
                "INSERT INTO file_changes (change_set_id, path, change_kind, before_size) VALUES (1, 'src/other.rs', 'modified', -1)",
                [],
            )
            .expect_err("negative size must be rejected");
        assert!(error.to_string().to_lowercase().contains("check"));

        // Executable flags are booleans and recorded per side.
        let error = connection
            .execute(
                "INSERT INTO file_changes (change_set_id, path, change_kind, after_executable) VALUES (1, 'src/third.rs', 'created', 2)",
                [],
            )
            .expect_err("non-boolean executable flag must be rejected");
        assert!(error.to_string().to_lowercase().contains("check"));
    }

    #[test]
    fn initial_schema_creates_the_phase_one_tables() {
        let connection = migrated_connection();
        for table in [
            "projects",
            "snapshots",
            "sessions",
            "operations",
            "change_sets",
            "file_changes",
            "schema_migrations",
        ] {
            let found: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |row| row.get(0),
                )
                .expect("query sqlite_master");
            assert_eq!(found, 1, "missing table {table}");
        }
    }

    #[test]
    fn foreign_keys_are_enforced_after_connection_setup() {
        let connection = migrated_connection();
        connection
            .execute_batch("PRAGMA foreign_keys = ON;")
            .expect("enable foreign keys");
        let error = connection
            .execute(
                "INSERT INTO sessions (project_id, started_at) VALUES (9999, 0)",
                [],
            )
            .expect_err("orphan session must be rejected");
        assert!(error.to_string().to_lowercase().contains("foreign key"));
    }
}
