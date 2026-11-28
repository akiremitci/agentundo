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
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_schema",
        sql: include_str!("migrations/001_initial_schema.sql"),
    },
    Migration {
        version: 2,
        name: "recovery_journal",
        sql: include_str!("migrations/002_recovery_journal.sql"),
    },
    Migration {
        version: 3,
        name: "file_permissions",
        sql: include_str!("migrations/003_file_permissions.sql"),
    },
    Migration {
        version: 4,
        name: "project_removal",
        sql: include_str!("migrations/004_project_removal.sql"),
    },
    Migration {
        version: 5,
        name: "standards_profiles",
        sql: include_str!("migrations/005_standards_profiles.sql"),
    },
    Migration {
        version: 6,
        name: "fix_rules_primary_key",
        sql: include_str!("migrations/006_fix_rules_primary_key.sql"),
    },
    Migration {
        version: 7,
        name: "agent_model_tracking",
        sql: include_str!("migrations/007_agent_model_tracking.sql"),
    },
    Migration {
        version: 8,
        name: "app_settings",
        sql: include_str!("migrations/008_app_settings.sql"),
    },
    Migration {
        version: 9,
        name: "universal_integration",
        sql: include_str!("migrations/009_universal_integration.sql"),
    },
    Migration {
        version: 10,
        name: "integration_runtime",
        sql: include_str!("migrations/010_integration_runtime.sql"),
    },
    Migration {
        version: 11,
        name: "adapter_cursors",
        sql: include_str!("migrations/011_adapter_cursors.sql"),
    },
    Migration {
        version: 12,
        name: "hierarchical_tracking",
        sql: include_str!("migrations/012_hierarchical_tracking.sql"),
    },
    Migration {
        version: 13,
        name: "partial_recovery",
        sql: include_str!("migrations/013_partial_recovery.sql"),
    },
    Migration {
        version: 14,
        name: "ai_review",
        sql: include_str!("migrations/014_ai_review.sql"),
    },
    Migration {
        version: 15,
        name: "improvement",
        sql: include_str!("migrations/015_improvement.sql"),
    },
    Migration {
        version: 16,
        name: "query_indexes",
        sql: include_str!("migrations/016_query_indexes.sql"),
    },
    Migration {
        version: 17,
        name: "change_set_facts",
        sql: include_str!("migrations/017_change_set_facts.sql"),
    },
];

/// Version of the migration that declares "at most one change set per operation".
const CHANGE_SET_UNIQUENESS_VERSION: u32 = 7;

/// Index statement used when no operation has more than one change set.
const CHANGE_SET_OPERATION_UNIQUE_INDEX_SQL: &str =
    "CREATE UNIQUE INDEX change_sets_operation_unique ON change_sets (operation_id);";

/// Fallback statement used when duplicate change sets already exist.
///
/// The rule cannot be enforced on such a database without deleting rows, and a
/// migration must never destroy recorded history. The plain index under a
/// separate name still accelerates the per-operation lookup and makes the
/// skipped enforcement visible to anyone inspecting the schema.
const CHANGE_SET_OPERATION_PLAIN_INDEX_SQL: &str =
    "CREATE INDEX change_sets_operation_plain ON change_sets (operation_id);";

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
        apply_index_guards(&transaction, migration.version)?;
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

/// Runs the extra, data-dependent statements of a migration.
///
/// Some schema rules can only be added when the existing rows already satisfy
/// them. Such a rule is decided here, inside the migration's own transaction, so
/// that a failed check rolls the migration back together with its bookkeeping
/// row instead of leaving a half-applied schema.
fn apply_index_guards(transaction: &rusqlite::Transaction<'_>, version: u32) -> StorageResult<()> {
    if version != CHANGE_SET_UNIQUENESS_VERSION {
        return Ok(());
    }

    let has_duplicates = has_duplicate_change_set_operations(transaction)?;
    transaction.execute_batch(change_set_operation_index_sql(has_duplicates))?;
    Ok(())
}

/// Chooses the index statement that records the "one change set per operation"
/// rule.
///
/// A unique index is only created when every operation has at most one change
/// set today. When duplicates already exist, the migration must not delete or
/// rewrite them, so it creates the plain index instead and leaves the rule
/// unenforced at the schema level. The caller decides `has_duplicates` from the
/// stored rows, which keeps this decision testable without having to produce an
/// already-broken database.
fn change_set_operation_index_sql(has_duplicates: bool) -> &'static str {
    if has_duplicates {
        CHANGE_SET_OPERATION_PLAIN_INDEX_SQL
    } else {
        CHANGE_SET_OPERATION_UNIQUE_INDEX_SQL
    }
}

/// Reports whether any operation is referenced by more than one change set.
///
/// The query only reads: it never repairs, merges or deletes anything, because a
/// duplicate change set is still recorded history that the user may need.
fn has_duplicate_change_set_operations(connection: &Connection) -> StorageResult<bool> {
    let duplicates: bool = connection.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM change_sets GROUP BY operation_id HAVING COUNT(*) > 1
         )",
        [],
        |row| row.get(0),
    )?;
    Ok(duplicates)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn migrated_connection() -> Connection {
        let mut connection = Connection::open_in_memory().expect("in-memory database");
        apply(&mut connection).expect("migrations apply");
        connection
    }

    /// Reads the column names of `table` through `PRAGMA table_info`.
    fn table_columns(connection: &Connection, table: &str) -> Vec<String> {
        let mut statement = connection
            .prepare(&format!("PRAGMA table_info({table})"))
            .expect("prepare table_info");
        statement
            .query_map([], |row| row.get::<_, String>(1))
            .expect("query table_info")
            .collect::<Result<Vec<_>, _>>()
            .expect("read table_info")
    }

    /// Reads `(name, notnull, dflt_value)` of `table` through `PRAGMA table_info`.
    fn table_column_specs(
        connection: &Connection,
        table: &str,
    ) -> Vec<(String, i64, Option<String>)> {
        let mut statement = connection
            .prepare(&format!("PRAGMA table_info({table})"))
            .expect("prepare table_info");
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })
            .expect("query table_info")
            .collect::<Result<Vec<_>, _>>()
            .expect("read table_info")
    }

    fn table_exists(connection: &Connection, table: &str) -> bool {
        let found: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .expect("query sqlite_master");
        found == 1
    }

    #[test]
    fn migrations_are_contiguous_starting_at_one() {
        validate_sequence().expect("valid sequence");
        // Migration 002 registers the Phase 2 recovery journal, 003 adds
        // recorded file permission bits, 004 adds the soft project removal
        // marker, 005 the standards profiles, 006 fixes their rules primary key,
        // 007 adds agent, model and task tracking, 008 the durable desktop
        // settings, 009 the universal integration identity tables, 010 the
        // integration runtime state, token usage and change set annotations and
        // 011 the durable adapter cursors, 012 hierarchical tracking, 013
        // partial recovery, 014 the AI review tables, 015 the code improvement
        // tables, 016 the read-path indexes measured by P3-16 and 017 the
        // per-change-set read model for the tracking tree.
        assert_eq!(latest_version(), 17);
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
    fn recovery_journal_migration_is_additive_and_adds_expected_schema() {
        let connection = migrated_connection();

        // The journal tables are created by migration 002.
        for table in ["recovery_operations", "recovery_file_actions"] {
            assert!(table_exists(&connection, table), "missing table {table}");
        }

        // Both tables carry every documented column.
        assert_eq!(
            table_columns(&connection, "recovery_operations"),
            [
                "id",
                "project_id",
                "kind",
                "scope_json",
                "status",
                "fingerprint",
                "target_change_set_id",
                "redo_of",
                "created_at",
                "started_at",
                "finished_at",
                "error_message",
                "partial",
            ]
        );
        assert_eq!(
            table_columns(&connection, "recovery_file_actions"),
            [
                "id",
                "recovery_operation_id",
                "path",
                "action",
                "expected_current_hash",
                "target_hash",
                "status",
                "conflict_reason",
                "applied_at",
            ]
        );

        // Phase 2 extends the Phase 1 tables instead of replacing them.
        let session_columns = table_columns(&connection, "sessions");
        for column in ["agent_name", "external_ref"] {
            assert!(
                session_columns.iter().any(|existing| existing == column),
                "sessions is missing column {column}"
            );
        }
        let operation_columns = table_columns(&connection, "operations");
        for column in ["source", "instruction"] {
            assert!(
                operation_columns.iter().any(|existing| existing == column),
                "operations is missing column {column}"
            );
        }

        // The Phase 1 tables are still present: migration 002 only adds.
        for table in [
            "projects",
            "snapshots",
            "sessions",
            "operations",
            "change_sets",
            "file_changes",
        ] {
            assert!(
                table_exists(&connection, table),
                "migration 002 dropped {table}"
            );
        }

        // The recorded migration rows are append-only in version order.
        let recorded: Vec<(i64, String)> = connection
            .prepare("SELECT version, name FROM schema_migrations ORDER BY version")
            .expect("prepare")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query")
            .collect::<Result<Vec<_>, _>>()
            .expect("rows");
        assert_eq!(
            recorded,
            vec![
                (1, "initial_schema".to_string()),
                (2, "recovery_journal".to_string()),
                (3, "file_permissions".to_string()),
                (4, "project_removal".to_string()),
                (5, "standards_profiles".to_string()),
                (6, "fix_rules_primary_key".to_string()),
                (7, "agent_model_tracking".to_string()),
                (8, "app_settings".to_string()),
                (9, "universal_integration".to_string()),
                (10, "integration_runtime".to_string()),
                (11, "adapter_cursors".to_string()),
                (12, "hierarchical_tracking".to_string()),
                (13, "partial_recovery".to_string()),
                (14, "ai_review".to_string()),
                (15, "improvement".to_string()),
                (16, "query_indexes".to_string()),
                (17, "change_set_facts".to_string()),
            ]
        );
    }

    #[test]
    fn file_permissions_migration_is_additive_and_adds_nullable_modes() {
        let connection = migrated_connection();

        assert_eq!(latest_version(), 17);
        assert_eq!(
            current_version(&connection).expect("version"),
            17,
            "every migration up to 017 must be applied"
        );

        // Both mode columns exist, are nullable and carry no default: NULL means
        // "permission bits were never recorded", which legacy rows must keep.
        let specs = table_column_specs(&connection, "file_changes");
        for column in ["before_mode", "after_mode"] {
            let (_, notnull, default) = specs
                .iter()
                .find(|(name, _, _)| name == column)
                .unwrap_or_else(|| panic!("file_changes is missing column {column}"));
            assert_eq!(*notnull, 0, "{column} must be nullable");
            assert_eq!(*default, None, "{column} must have no default");
        }

        // The columns migration 001 and 002 created are untouched: 003 only adds.
        let columns = table_columns(&connection, "file_changes");
        for column in [
            "id",
            "change_set_id",
            "path",
            "change_kind",
            "before_hash",
            "after_hash",
            "before_size",
            "after_size",
            "before_executable",
            "after_executable",
        ] {
            assert!(
                columns.iter().any(|existing| existing == column),
                "migration 003 dropped or renamed {column}"
            );
        }
        for table in [
            "projects",
            "snapshots",
            "sessions",
            "operations",
            "change_sets",
            "recovery_operations",
            "recovery_file_actions",
        ] {
            assert!(
                table_exists(&connection, table),
                "migration 003 dropped {table}"
            );
        }

        // The recorded migration rows are append-only in version order.
        let recorded: Vec<(i64, String)> = connection
            .prepare("SELECT version, name FROM schema_migrations ORDER BY version")
            .expect("prepare")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query")
            .collect::<Result<Vec<_>, _>>()
            .expect("rows");
        assert_eq!(
            recorded,
            vec![
                (1, "initial_schema".to_string()),
                (2, "recovery_journal".to_string()),
                (3, "file_permissions".to_string()),
                (4, "project_removal".to_string()),
                (5, "standards_profiles".to_string()),
                (6, "fix_rules_primary_key".to_string()),
                (7, "agent_model_tracking".to_string()),
                (8, "app_settings".to_string()),
                (9, "universal_integration".to_string()),
                (10, "integration_runtime".to_string()),
                (11, "adapter_cursors".to_string()),
                (12, "hierarchical_tracking".to_string()),
                (13, "partial_recovery".to_string()),
                (14, "ai_review".to_string()),
                (15, "improvement".to_string()),
                (16, "query_indexes".to_string()),
                (17, "change_set_facts".to_string()),
            ]
        );
    }

    #[test]
    fn file_permissions_migration_upgrades_a_database_that_already_has_rows() {
        // Simulate a database written before this change: apply only the first
        // two migrations, insert a legacy change, then let `apply` run 003.
        let mut connection = Connection::open_in_memory().expect("in-memory database");
        connection
            .execute_batch(CREATE_SCHEMA_MIGRATIONS)
            .expect("schema_migrations");
        for migration in MIGRATIONS.iter().filter(|migration| migration.version < 3) {
            connection
                .execute_batch(migration.sql)
                .expect("earlier migration");
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, 0)",
                    params![i64::from(migration.version), migration.name],
                )
                .expect("record earlier migration");
        }
        assert_eq!(current_version(&connection).expect("version"), 2);

        connection
            .execute_batch(
                "INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (1, 'demo', '/work/demo', 1, 1);
                 INSERT INTO snapshots (hash, size, created_at) VALUES ('legacy-hash', 3, 1);
                 INSERT INTO sessions (id, project_id, started_at) VALUES (1, 1, 1);
                 INSERT INTO operations (id, session_id, kind, created_at) VALUES (1, 1, 'agent', 1);
                 INSERT INTO change_sets (id, project_id, session_id, operation_id, created_at)
                     VALUES (1, 1, 1, 1, 1);
                 INSERT INTO file_changes
                     (change_set_id, path, change_kind, after_hash, after_size, after_executable)
                     VALUES (1, 'src/secret.rs', 'created', 'legacy-hash', 3, 0);",
            )
            .expect("legacy rows");

        assert_eq!(apply(&mut connection).expect("applies 003 through 017"), 17);

        // The legacy row survived and its modes stayed NULL.
        let modes: (Option<i64>, Option<i64>) = connection
            .query_row(
                "SELECT before_mode, after_mode FROM file_changes WHERE path = 'src/secret.rs'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("legacy row is readable after the upgrade");
        assert_eq!(modes, (None, None));
    }

    #[test]
    fn recovery_journal_tables_enforce_their_check_constraints() {
        let connection = migrated_connection();
        connection
            .execute(
                "INSERT INTO projects (id, name, root_path, created_at, updated_at) VALUES (1, 'demo', '/work/demo', 1, 1)",
                [],
            )
            .expect("project");

        // `kind` only accepts the two recovery directions.
        let error = connection
            .execute(
                "INSERT INTO recovery_operations (project_id, kind, scope_json, fingerprint, created_at) VALUES (1, 'frobnicate', '{}', 'fp', 1)",
                [],
            )
            .expect_err("invalid kind must be rejected");
        assert!(error.to_string().to_lowercase().contains("check"));

        // The journal starts in the `planned` state with the expected defaults.
        connection
            .execute(
                "INSERT INTO recovery_operations (project_id, kind, scope_json, fingerprint, created_at) VALUES (1, 'undo', '{}', 'fp', 1)",
                [],
            )
            .expect("valid operation");
        let status: String = connection
            .query_row(
                "SELECT status FROM recovery_operations WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .expect("status default");
        assert_eq!(status, "planned");

        // A path appears at most once per recovery operation.
        connection
            .execute(
                "INSERT INTO recovery_file_actions (recovery_operation_id, path, action) VALUES (1, 'src/lib.rs', 'restore')",
                [],
            )
            .expect("file action");
        let error = connection
            .execute(
                "INSERT INTO recovery_file_actions (recovery_operation_id, path, action) VALUES (1, 'src/lib.rs', 'restore')",
                [],
            )
            .expect_err("duplicate path must be rejected");
        assert!(error.to_string().to_lowercase().contains("unique"));

        // Per-file status is constrained to the journal state machine.
        let error = connection
            .execute(
                "UPDATE recovery_file_actions SET status = 'half-done' WHERE id = 1",
                [],
            )
            .expect_err("invalid file status must be rejected");
        assert!(error.to_string().to_lowercase().contains("check"));
    }

    #[test]
    fn project_removal_migration_upgrades_a_v3_database_without_rewriting_rows() {
        // A database written before soft removal: migrations 001-003 are
        // recorded and projects already exist when `apply` runs 004.
        let mut connection = Connection::open_in_memory().expect("in-memory database");
        connection
            .execute_batch(CREATE_SCHEMA_MIGRATIONS)
            .expect("schema_migrations");
        for migration in MIGRATIONS.iter().filter(|migration| migration.version < 4) {
            connection
                .execute_batch(migration.sql)
                .expect("earlier migration");
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, 0)",
                    params![i64::from(migration.version), migration.name],
                )
                .expect("record earlier migration");
        }
        assert_eq!(current_version(&connection).expect("version"), 3);

        connection
            .execute_batch(
                "INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (1, 'demo', '/work/demo', 10, 20);
                 INSERT INTO sessions (id, project_id, started_at) VALUES (1, 1, 10);",
            )
            .expect("legacy rows");

        assert_eq!(apply(&mut connection).expect("applies 004 through 017"), 17);

        // The existing project row is untouched and starts active: removal is a
        // marker, not a rewrite of the registry.
        let row: (String, String, i64, i64, Option<i64>) = connection
            .query_row(
                "SELECT name, root_path, created_at, updated_at, removed_at FROM projects WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .expect("legacy row is readable after the upgrade");
        assert_eq!(
            row,
            ("demo".to_string(), "/work/demo".to_string(), 10, 20, None)
        );

        // The child record survived too: soft removal preserves history.
        let sessions: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE project_id = 1",
                [],
                |row| row.get(0),
            )
            .expect("sessions count");
        assert_eq!(sessions, 1);

        // The marker is nullable and carries no default so that legacy rows read
        // as active.
        let specs = table_column_specs(&connection, "projects");
        let (_, notnull, default) = specs
            .iter()
            .find(|(name, _, _)| name == "removed_at")
            .expect("projects is missing column removed_at");
        assert_eq!(*notnull, 0, "removed_at must be nullable");
        assert_eq!(*default, None, "removed_at must have no default");

        // Reapplying is idempotent: no migration row is repeated and the
        // version stays at the latest one.
        assert_eq!(
            apply(&mut connection).expect("second apply"),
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

    /// Reads `(name, is_unique)` of every index on `table`.
    fn table_indexes(connection: &Connection, table: &str) -> Vec<(String, i64)> {
        let mut statement = connection
            .prepare(&format!("PRAGMA index_list({table})"))
            .expect("prepare index_list");
        statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(1)?, row.get::<_, i64>(2)?))
            })
            .expect("query index_list")
            .collect::<Result<Vec<_>, _>>()
            .expect("read index_list")
    }

    /// Builds a database exactly as an older build left it: every migration
    /// below `stop` is applied and recorded, the rest are still pending.
    fn connection_at_version(stop: u32) -> Connection {
        let connection = Connection::open_in_memory().expect("in-memory database");
        connection
            .execute_batch(CREATE_SCHEMA_MIGRATIONS)
            .expect("schema_migrations");
        for migration in MIGRATIONS
            .iter()
            .filter(|migration| migration.version < stop)
        {
            connection
                .execute_batch(migration.sql)
                .expect("earlier migration");
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, 0)",
                    params![i64::from(migration.version), migration.name],
                )
                .expect("record earlier migration");
        }
        assert_eq!(
            current_version(&connection).expect("version"),
            stop - 1,
            "the fixture must stop before migration {stop}"
        );
        connection
    }

    /// Seeds one project, one session and one operation, then the requested
    /// number of change sets that all reference that single operation.
    fn seed_change_sets(connection: &Connection, same_operation: usize) {
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (1, 'demo', '/work/demo', 1, 1);
                 INSERT INTO sessions (id, project_id, started_at) VALUES (1, 1, 1);
                 INSERT INTO operations (id, session_id, kind, created_at)
                     VALUES (1, 1, 'agent', 1);",
            )
            .expect("legacy owners");
        for index in 0..same_operation {
            connection
                .execute(
                    "INSERT INTO change_sets (project_id, session_id, operation_id, created_at)
                     VALUES (1, 1, 1, ?1)",
                    [i64::try_from(index).expect("fits")],
                )
                .expect("legacy change set");
        }
    }

    /// Asserts that `table` carries the named index with the expected uniqueness.
    fn assert_index(connection: &Connection, table: &str, name: &str, unique: i64) {
        let indexes = table_indexes(connection, table);
        let (_, is_unique) = indexes
            .iter()
            .find(|(index, _)| index == name)
            .unwrap_or_else(|| panic!("{table} is missing index {name}; found {indexes:?}"));
        assert_eq!(*is_unique, unique, "index {name} has the wrong uniqueness");
    }

    #[test]
    fn agent_model_tracking_migration_adds_nullable_columns_and_the_unique_index() {
        let connection = migrated_connection();

        // Every new column is nullable and carries no default: an absent value
        // means "not recorded" and must never be filled in with a guess.
        for (table, column) in [
            ("sessions", "parent_session_id"),
            ("sessions", "task_ref"),
            ("operations", "provider"),
            ("operations", "model"),
        ] {
            let specs = table_column_specs(&connection, table);
            let (_, notnull, default) = specs
                .iter()
                .find(|(name, _, _)| name == column)
                .unwrap_or_else(|| panic!("{table} is missing column {column}"));
            assert_eq!(*notnull, 0, "{table}.{column} must be nullable");
            assert_eq!(*default, None, "{table}.{column} must have no default");
        }

        // The parent link is indexed so a session tree can be walked cheaply.
        assert_index(&connection, "sessions", "sessions_parent_session_id_idx", 0);

        // A fresh database has no duplicates, so the rule is enforced.
        assert!(
            !has_duplicate_change_set_operations(&connection).expect("reads duplicates"),
            "a migrated empty database cannot hold duplicates"
        );
        assert_index(
            &connection,
            "change_sets",
            "change_sets_operation_unique",
            1,
        );

        // The columns migration 001 and 002 created are untouched.
        let session_columns = table_columns(&connection, "sessions");
        for column in [
            "id",
            "project_id",
            "started_at",
            "ended_at",
            "agent_name",
            "external_ref",
        ] {
            assert!(
                session_columns.iter().any(|existing| existing == column),
                "migration 007 dropped or renamed sessions.{column}"
            );
        }
        let operation_columns = table_columns(&connection, "operations");
        for column in [
            "id",
            "session_id",
            "kind",
            "created_at",
            "source",
            "instruction",
        ] {
            assert!(
                operation_columns.iter().any(|existing| existing == column),
                "migration 007 dropped or renamed operations.{column}"
            );
        }

        // One operation may carry one change set, and the database says so.
        seed_change_sets(&connection, 1);
        let error = connection
            .execute(
                "INSERT INTO change_sets (project_id, session_id, operation_id, created_at)
                 VALUES (1, 1, 1, 2)",
                [],
            )
            .expect_err("a second change set for one operation must be rejected");
        assert!(error.to_string().to_lowercase().contains("unique"));

        // The recorded migration rows stay append-only in version order.
        let recorded: Vec<(i64, String)> = connection
            .prepare("SELECT version, name FROM schema_migrations ORDER BY version")
            .expect("prepare")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query")
            .collect::<Result<Vec<_>, _>>()
            .expect("rows");
        assert_eq!(
            recorded,
            vec![
                (1, "initial_schema".to_string()),
                (2, "recovery_journal".to_string()),
                (3, "file_permissions".to_string()),
                (4, "project_removal".to_string()),
                (5, "standards_profiles".to_string()),
                (6, "fix_rules_primary_key".to_string()),
                (7, "agent_model_tracking".to_string()),
                (8, "app_settings".to_string()),
                (9, "universal_integration".to_string()),
                (10, "integration_runtime".to_string()),
                (11, "adapter_cursors".to_string()),
                (12, "hierarchical_tracking".to_string()),
                (13, "partial_recovery".to_string()),
                (14, "ai_review".to_string()),
                (15, "improvement".to_string()),
                (16, "query_indexes".to_string()),
                (17, "change_set_facts".to_string()),
            ]
        );
    }

    #[test]
    fn the_duplicate_guard_selects_the_index_for_both_outcomes() {
        // No duplicates: the rule is enforced with the unique index.
        let unique = change_set_operation_index_sql(false);
        assert!(unique.contains("CREATE UNIQUE INDEX change_sets_operation_unique"));
        assert!(unique.contains("ON change_sets (operation_id)"));

        // Duplicates: the unique index is skipped entirely and a plain index
        // under a distinct name is created instead.
        let plain = change_set_operation_index_sql(true);
        assert!(plain.contains("CREATE INDEX change_sets_operation_plain"));
        assert!(!plain.contains("UNIQUE"));
    }

    #[test]
    fn agent_model_tracking_migration_keeps_rows_and_skips_the_unique_index_on_duplicates() {
        // A database written by an older build that already holds two change sets
        // for one operation: the rule cannot be added without deleting rows.
        let mut connection = connection_at_version(7);
        seed_change_sets(&connection, 2);
        assert!(has_duplicate_change_set_operations(&connection).expect("reads duplicates"));

        assert_eq!(apply(&mut connection).expect("applies 007 through 017"), 17);

        // Both rows are still there: a migration never destroys history.
        let stored: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM change_sets WHERE operation_id = 1",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(stored, 2);
        let owners: (i64, i64) = connection
            .query_row(
                "SELECT MIN(project_id), MAX(session_id) FROM change_sets",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("row owners");
        assert_eq!(owners, (1, 1));

        // Only the unique statement was skipped: the plain index is in place.
        assert_index(&connection, "change_sets", "change_sets_operation_plain", 0);
        let indexes = table_indexes(&connection, "change_sets");
        assert!(
            !indexes
                .iter()
                .any(|(name, _)| name == "change_sets_operation_unique"),
            "the unique index must be skipped when duplicates exist: {indexes:?}"
        );

        // The new columns still arrive, and legacy rows read as not recorded.
        let specs = table_column_specs(&connection, "operations");
        assert!(specs.iter().any(|(name, _, _)| name == "provider"));
        assert!(specs.iter().any(|(name, _, _)| name == "model"));
        let tracking: (Option<i64>, Option<String>, Option<String>, Option<String>) = connection
            .query_row(
                "SELECT s.parent_session_id, s.task_ref, o.provider, o.model
                 FROM sessions s JOIN operations o ON o.session_id = s.id WHERE s.id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("legacy row is readable");
        assert_eq!(tracking, (None, None, None, None));

        // The schema admits another duplicate, matching the non-unique index:
        // existing data is preserved, not retroactively constrained.
        connection
            .execute(
                "INSERT INTO change_sets (project_id, session_id, operation_id, created_at)
                 VALUES (1, 1, 1, 3)",
                [],
            )
            .expect("a plain index does not reject a duplicate");

        // Reapplying is idempotent and does not try the unique index again.
        assert_eq!(
            apply(&mut connection).expect("second apply"),
            latest_version()
        );
    }

    #[test]
    fn agent_model_tracking_migration_upgrades_a_v6_database_without_rewriting_rows() {
        // The normal upgrade path: a v6 database with one change set per
        // operation, exactly what this build writes today.
        let mut connection = connection_at_version(7);
        seed_change_sets(&connection, 1);

        assert_eq!(apply(&mut connection).expect("applies 007 through 017"), 17);

        // The legacy row survived byte for byte and its new columns stay NULL.
        let row: (i64, i64, i64, i64, Option<i64>, Option<String>) = connection
            .query_row(
                "SELECT cs.id, cs.project_id, cs.session_id, cs.operation_id,
                        s.parent_session_id, s.task_ref
                 FROM change_sets cs JOIN sessions s ON s.id = cs.session_id",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .expect("legacy row is readable after the upgrade");
        assert_eq!(row, (1, 1, 1, 1, None, None));

        // No duplicates existed, so the rule is enforced at the schema level.
        assert_index(
            &connection,
            "change_sets",
            "change_sets_operation_unique",
            1,
        );
    }

    /// A populated v15 database upgrades to v16 without losing or rewriting a
    /// single row.
    ///
    /// This is the real upgrade path every existing installation takes: history
    /// recorded by earlier phases, including unknown attribution (`tool_id` on
    /// the operation only, `router` NULL), a finished AI review and an
    /// improvement session with an applied patch. Migration 016 only adds
    /// indexes, so every count must be identical afterwards and every legacy
    /// record must still be readable through the same query.
    #[test]
    fn populated_v15_database_upgrades_to_v16_without_data_loss() {
        let mut connection = connection_at_version(16);
        connection
            .execute_batch(
                "INSERT INTO snapshots (hash, size, created_at) VALUES ('h1', 1, 100), ('h2', 2, 100), ('h3', 3, 100);
                 INSERT INTO projects (id, name, root_path, created_at, updated_at)
                 VALUES (1, 'legacy', '/tmp/legacy', 100, 100), (2, 'other', '/tmp/other', 100, 100);
                 INSERT INTO sessions (id, project_id, started_at, agent_name)
                 VALUES (1, 1, 100, 'claude'), (2, 2, 100, NULL);
                 INSERT INTO operations (id, session_id, kind, created_at, model, provider)
                 VALUES (1, 1, 'agent', 100, 'model-a', 'provider-a'),
                        (2, 2, 'agent', 100, NULL, NULL);
                 INSERT INTO change_sets (id, project_id, session_id, operation_id, created_at)
                 VALUES (1, 1, 1, 1, 100), (2, 2, 2, 2, 200);
                 INSERT INTO file_changes (change_set_id, path, change_kind, before_hash, after_hash, before_size, after_size)
                 VALUES (1, 'src/a.rs', 'modified', 'h1', 'h2', 1, 2),
                        (1, 'src/b.rs', 'created', NULL, 'h2', NULL, 2),
                        (2, 'src/c.rs', 'deleted', 'h3', NULL, 3, NULL);
                 INSERT INTO ai_reviews (id, project_id, scope_json, categories_json, provider_label,
                        model, status, started_at, fingerprint)
                 VALUES (1, 1, '{}', '[]', 'Ollama', 'qwen', 'completed', 100, 'fp');
                 INSERT INTO improvement_sessions (id, project_id, mode, scope_json, categories_json,
                        provider_label, model, status, started_at, fingerprint)
                 VALUES (1, 1, 'improve', '{}', '[]', 'Ollama', 'qwen', 'completed', 100, 'fp2');",
            )
            .expect("legacy rows");

        let before: Vec<i64> = [
            "projects",
            "sessions",
            "operations",
            "change_sets",
            "file_changes",
            "ai_reviews",
            "improvement_sessions",
        ]
        .iter()
        .map(|table| {
            connection
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect("count before")
        })
        .collect();

        assert_eq!(apply(&mut connection).expect("applies 016 and 017"), 17);

        let after: Vec<i64> = [
            "projects",
            "sessions",
            "operations",
            "change_sets",
            "file_changes",
            "ai_reviews",
            "improvement_sessions",
        ]
        .iter()
        .map(|table| {
            connection
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect("count after")
        })
        .collect();
        assert_eq!(
            before, after,
            "the upgrade must not drop or duplicate a row"
        );

        // Legacy attribution is untouched: a change set recorded without a tool
        // and with NULL provider stays exactly that.
        let legacy: (Option<i64>, Option<String>, Option<String>) = connection
            .query_row(
                "SELECT o.tool_id, o.provider, o.model FROM change_sets cs
                 JOIN operations o ON o.id = cs.operation_id WHERE cs.id = 2",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("legacy attribution");
        assert_eq!(legacy, (None, None, None));

        // The new indexes exist and the ordered project scan uses them.
        for (table, index) in [
            ("file_changes", "file_changes_change_set_id_idx"),
            ("change_sets", "change_sets_project_created_idx"),
        ] {
            let present: bool = connection
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type='index' AND name=?1)",
                    params![index],
                    |row| row.get(0),
                )
                .expect("index lookup");
            assert!(present, "{table} is missing index {index}");
        }
        let plan: String = connection
            .query_row(
                "EXPLAIN QUERY PLAN SELECT id FROM file_changes WHERE change_set_id = 1",
                [],
                |row| row.get(3),
            )
            .expect("plan");
        assert!(
            plan.contains("file_changes_change_set_id_idx"),
            "the file change lookup must use the new index: {plan}"
        );

        // Reapplying is a no-op and keeps the version.
        assert_eq!(apply(&mut connection).expect("second apply"), 17);
    }

    #[test]
    fn universal_integration_migration_adds_scoped_identity_tables() {
        let connection = migrated_connection();

        for table in [
            "tools",
            "tool_instances",
            "tool_capabilities",
            "agents",
            "execution_segments",
            "adapter_sessions",
            "integration_events",
        ] {
            assert!(
                table_exists(&connection, table),
                "migration 009 is missing table {table}"
            );
        }

        // Attribution columns are nullable and have no default: NULL means the
        // integration did not report the value.
        for column in [
            "tool_id",
            "tool_instance_id",
            "agent_id",
            "execution_segment_id",
            "router",
            "external_ref",
            "attribution_source",
            "attribution_confidence",
        ] {
            let specs = table_column_specs(&connection, "operations");
            let (_, notnull, default) = specs
                .iter()
                .find(|(name, _, _)| name == column)
                .unwrap_or_else(|| panic!("operations is missing column {column}"));
            assert_eq!(*notnull, 0, "operations.{column} must be nullable");
            assert_eq!(*default, None, "operations.{column} must have no default");
        }

        // The earlier schema is untouched: 009 only adds.
        for table in [
            "projects",
            "snapshots",
            "sessions",
            "operations",
            "change_sets",
            "file_changes",
            "recovery_operations",
            "app_settings",
        ] {
            assert!(
                table_exists(&connection, table),
                "migration 009 dropped {table}"
            );
        }

        // A tool key is unique, and agent uniqueness is scoped by project, tool
        // and instance key rather than being global.
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (1, 'demo', '/work/demo', 1, 1);
                 INSERT INTO tools (id, key, display_name, created_at)
                     VALUES (1, 'opencode', 'OpenCode', 1);",
            )
            .expect("tool fixture");

        let error = connection
            .execute(
                "INSERT INTO tools (key, display_name, created_at)
                 VALUES ('opencode', 'OpenCode again', 2)",
                [],
            )
            .expect_err("duplicate tool key must be rejected");
        assert!(error.to_string().to_lowercase().contains("unique"));

        connection
            .execute_batch(
                "INSERT INTO tool_instances (project_id, tool_id, instance_key, created_at)
                     VALUES (1, 1, 'workspace-a', 1);
                 INSERT INTO agents
                     (project_id, tool_id, tool_instance_id, instance_key, name, kind, created_at)
                     VALUES (1, 1, 1, 'workspace-a', 'main', 'main', 1);
                 INSERT INTO sessions (id, project_id, started_at) VALUES (1, 1, 1);
                 INSERT INTO execution_segments
                     (project_id, session_id, agent_id, ordinal, provider, model, started_at)
                     VALUES (1, 1, 1, 1, 'deepseek', 'deepseek-v4.1', 1);",
            )
            .expect("identity fixture");

        let error = connection
            .execute(
                "INSERT INTO agents
                    (project_id, tool_id, tool_instance_id, instance_key, name, kind, created_at)
                 VALUES (1, 1, 1, 'workspace-a', 'main', 'main', 2)",
                [],
            )
            .expect_err("agent name must be unique inside its scope");
        assert!(error.to_string().to_lowercase().contains("unique"));

        let error = connection
            .execute(
                "INSERT INTO execution_segments
                    (project_id, session_id, agent_id, ordinal, started_at)
                 VALUES (1, 1, 1, 1, 2)",
                [],
            )
            .expect_err("segment ordinals must be unique inside a session");
        assert!(error.to_string().to_lowercase().contains("unique"));

        // A run state outside the documented vocabulary is rejected.
        let error = connection
            .execute(
                "UPDATE execution_segments SET run_state = 'vibing' WHERE id = 1",
                [],
            )
            .expect_err("invalid run state must be rejected");
        assert!(error.to_string().to_lowercase().contains("check"));

        // The recorded migration rows stay append-only in version order.
        let recorded: Vec<(i64, String)> = connection
            .prepare("SELECT version, name FROM schema_migrations ORDER BY version")
            .expect("prepare")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query")
            .collect::<Result<Vec<_>, _>>()
            .expect("rows");
        assert_eq!(recorded.last(), Some(&(17, "change_set_facts".to_string())));
    }

    /// The derived facts row is maintained by triggers on every write path the
    /// application uses: change set insert and delete, file change insert,
    /// update and delete, annotation insert and delete, and an operation
    /// maintenance update.
    #[test]
    fn change_set_facts_follow_every_write_path() {
        let connection = migrated_connection();
        connection
            .execute_batch(
                "INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (1, 'demo', '/work/demo', 1, 1);
                 INSERT INTO tools (id, key, display_name, created_at)
                     VALUES (1, 'opencode', 'OpenCode', 1);
                 INSERT INTO tool_instances (id, project_id, tool_id, instance_key, created_at)
                     VALUES (1, 1, 1, 'window-1', 1);
                 INSERT INTO sessions (id, project_id, started_at) VALUES (1, 1, 1);
                 INSERT INTO agents
                     (id, project_id, tool_id, tool_instance_id, instance_key, name, kind, created_at)
                     VALUES (1, 1, 1, 1, 'window-1', 'main', 'main', 1);
                 INSERT INTO execution_segments
                     (id, project_id, session_id, agent_id, ordinal, router, provider, model,
                      started_at)
                     VALUES (1, 1, 1, 1, 1, 'router-a', 'provider-a', 'model-a', 1);
                 INSERT INTO operations
                     (id, session_id, kind, created_at, tool_id, tool_instance_id, agent_id,
                      execution_segment_id, router, provider, model)
                     VALUES (1, 1, 'agent', 1, 1, 1, 1, 1, 'router-a', 'provider-a', 'model-a');
                 INSERT INTO change_sets (id, project_id, session_id, operation_id, created_at)
                     VALUES (1, 1, 1, 1, 100);",
            )
            .expect("fixture");

        fn facts(
            connection: &Connection,
        ) -> (
            Option<i64>,
            Option<String>,
            Option<String>,
            i64,
            i64,
            i64,
            i64,
        ) {
            connection
                .query_row(
                    "SELECT tool_id, provider, model, file_count, insertions, deletions,
                            missing_line_stats
                     FROM change_set_facts WHERE change_set_id = 1",
                    [],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                            row.get(6)?,
                        ))
                    },
                )
                .expect("facts row")
        }

        // The change set insert copies the operation attribution.
        assert_eq!(
            facts(&connection),
            (
                Some(1),
                Some("provider-a".to_string()),
                Some("model-a".to_string()),
                0,
                0,
                0,
                0
            )
        );

        // File changes accumulate exact totals; a NULL line count is recorded
        // as missing instead of being treated as zero.
        connection
            .execute_batch(
                "INSERT INTO file_changes (change_set_id, path, change_kind, insertions, deletions)
                     VALUES (1, 'a.rs', 'modified', 3, 1);
                 INSERT INTO file_changes (change_set_id, path, change_kind)
                     VALUES (1, 'b.rs', 'created');",
            )
            .expect("file changes");
        assert_eq!(
            facts(&connection),
            (
                Some(1),
                Some("provider-a".to_string()),
                Some("model-a".to_string()),
                2,
                3,
                1,
                1
            )
        );

        // An annotation wins per field over the operation columns.
        connection
            .execute(
                "INSERT INTO change_set_annotations
                     (change_set_id, tool_id, agent_id, provider, model, created_at)
                 VALUES (1, 1, NULL, 'provider-b', 'model-b', 100)",
                [],
            )
            .expect("annotation");
        assert_eq!(
            facts(&connection),
            (
                Some(1),
                Some("provider-b".to_string()),
                Some("model-b".to_string()),
                2,
                3,
                1,
                1
            )
        );

        // A later operation update must not overwrite the annotation.
        connection
            .execute(
                "UPDATE operations SET provider = 'provider-c', model = 'model-c',
                        router = 'router-c' WHERE id = 1",
                [],
            )
            .expect("operation update");
        assert_eq!(
            facts(&connection),
            (
                Some(1),
                Some("provider-b".to_string()),
                Some("model-b".to_string()),
                2,
                3,
                1,
                1
            )
        );

        // Removing the annotation falls back to the operation's own columns.
        connection
            .execute(
                "DELETE FROM change_set_annotations WHERE change_set_id = 1",
                [],
            )
            .expect("annotation delete");
        assert_eq!(
            facts(&connection),
            (
                Some(1),
                Some("provider-c".to_string()),
                Some("model-c".to_string()),
                2,
                3,
                1,
                1
            )
        );

        // A corrected line count and a deleted file keep the totals exact.
        connection
            .execute(
                "UPDATE file_changes SET insertions = 5, deletions = 2 WHERE path = 'a.rs'",
                [],
            )
            .expect("stat correction");
        connection
            .execute("DELETE FROM file_changes WHERE path = 'b.rs'", [])
            .expect("file delete");
        assert_eq!(
            facts(&connection),
            (
                Some(1),
                Some("provider-c".to_string()),
                Some("model-c".to_string()),
                1,
                5,
                2,
                0
            )
        );

        // Deleting the change set removes its derived row.
        connection
            .execute("DELETE FROM change_sets WHERE id = 1", [])
            .expect("change set delete");
        let remaining: i64 = connection
            .query_row("SELECT COUNT(*) FROM change_set_facts", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(remaining, 0);
    }

    /// The backfill reconstructs the derived row for history that was recorded
    /// before migration 017, including a watcher record whose attribution lives
    /// only on the operation.
    #[test]
    fn change_set_facts_backfill_reconstructs_existing_history() {
        let mut connection = connection_at_version(16);
        connection
            .execute_batch(
                "INSERT INTO projects (id, name, root_path, created_at, updated_at)
                     VALUES (1, 'legacy', '/tmp/legacy', 1, 1);
                 INSERT INTO sessions (id, project_id, started_at) VALUES (1, 1, 1);
                 INSERT INTO operations (id, session_id, kind, created_at, provider, model)
                     VALUES (1, 1, 'agent', 1, 'provider-a', 'model-a');
                 INSERT INTO change_sets (id, project_id, session_id, operation_id, created_at)
                     VALUES (1, 1, 1, 1, 100);
                 INSERT INTO file_changes (change_set_id, path, change_kind, insertions, deletions)
                     VALUES (1, 'a.rs', 'modified', 3, 1), (1, 'b.rs', 'created', NULL, NULL);",
            )
            .expect("legacy rows");

        assert_eq!(apply(&mut connection).expect("applies 017"), 17);

        let row: (
            Option<i64>,
            Option<String>,
            Option<String>,
            i64,
            i64,
            i64,
            i64,
        ) = connection
            .query_row(
                "SELECT tool_id, provider, model, file_count, insertions, deletions,
                        missing_line_stats
                 FROM change_set_facts WHERE change_set_id = 1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .expect("backfilled row");
        assert_eq!(
            row,
            (
                None,
                Some("provider-a".to_string()),
                Some("model-a".to_string()),
                2,
                3,
                1,
                1
            )
        );
    }
}
