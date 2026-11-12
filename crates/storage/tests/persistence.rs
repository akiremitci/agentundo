// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: persistence.rs
// Author: Ahmet Kiremitci
// Description: End-to-end persistence tests for schema, projects and snapshots

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use agentundo_core::{ContentHash, CoreError, ProjectName, ProjectRepository, SnapshotStore};
use agentundo_storage::{
    latest_version, DataPaths, Platform, Storage, DATABASE_FILE_NAME, DATA_DIR_ENV_VAR,
};

fn data_paths(temp: &tempfile::TempDir) -> DataPaths {
    DataPaths::from_root(temp.path().join("data")).expect("valid data paths")
}

fn open_storage(temp: &tempfile::TempDir) -> Storage {
    Storage::open(data_paths(temp)).expect("opens storage")
}

fn project_directory(temp: &tempfile::TempDir, name: &str) -> PathBuf {
    let path = temp.path().join(name);
    fs::create_dir_all(&path).expect("creates project directory");
    path
}

#[test]
fn migrations_run_on_first_open_and_are_idempotent() {
    let temp = tempfile::tempdir().expect("temp dir");
    let storage = open_storage(&temp);

    assert_eq!(storage.schema_version().expect("version"), latest_version());
    let database_path = storage.paths().database_path();
    assert!(database_path.is_file());

    let applied: i64 = storage
        .database()
        .with_connection(|connection| {
            connection
                .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                    row.get(0)
                })
                .map_err(Into::into)
        })
        .expect("migration rows");
    assert_eq!(applied, i64::from(latest_version()));
}

#[test]
fn schema_contains_phase_one_tables_and_durability_pragmas() {
    let temp = tempfile::tempdir().expect("temp dir");
    let storage = open_storage(&temp);

    storage
        .database()
        .with_connection(|connection| {
            for table in [
                "projects",
                "snapshots",
                "sessions",
                "operations",
                "change_sets",
                "file_changes",
            ] {
                let count: i64 = connection.query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |row| row.get(0),
                )?;
                assert_eq!(count, 1, "missing table {table}");
            }

            let journal_mode: String =
                connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
            assert_eq!(journal_mode.to_lowercase(), "wal");

            let foreign_keys: i64 =
                connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
            assert_eq!(foreign_keys, 1);

            Ok(())
        })
        .expect("schema inspection");
}

#[test]
fn projects_survive_reopening_the_database() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = project_directory(&temp, "demo-app");
    let name = ProjectName::new("Demo App").expect("name");

    let registered = {
        let storage = open_storage(&temp);
        let repository = storage.projects();
        repository.register(&root, Some(&name)).expect("registers")
    };

    let reopened = open_storage(&temp);
    let repository = reopened.projects();
    let listed = repository.list().expect("lists");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, registered.id);
    assert_eq!(
        listed[0].root,
        fs::canonicalize(&root).expect("canonical root")
    );

    let found = repository
        .find_by_root(&root)
        .expect("finds")
        .expect("present");
    assert_eq!(found, registered);
}

#[test]
fn duplicate_registration_reports_a_conflict() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = project_directory(&temp, "demo");
    let storage = open_storage(&temp);
    let repository = storage.projects();

    repository
        .register(&root, None)
        .expect("first registration");
    let error = repository
        .register(&root, None)
        .expect_err("second registration conflicts");
    assert!(matches!(error, CoreError::Conflict { .. }));
}

#[test]
fn snapshot_store_deduplicates_content_and_indexes_it() {
    let temp = tempfile::tempdir().expect("temp dir");
    let storage = open_storage(&temp);
    let snapshots = storage.snapshots().expect("snapshot store");

    let first = snapshots.store_bytes(b"same content").expect("stores");
    let second = snapshots
        .store_bytes(b"same content")
        .expect("stores again");

    assert_eq!(first.hash, second.hash);
    assert!(!first.existed);
    assert!(second.existed);
    assert_eq!(snapshots.snapshot_count().expect("count"), 1);

    let stored_blobs = fs::read_dir(storage.paths().blobs_dir())
        .expect("blobs dir")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_dir())
        .map(|shard| fs::read_dir(shard).expect("shard").count())
        .sum::<usize>();
    assert_eq!(stored_blobs, 1);

    let metadata = snapshots
        .metadata(&first.hash)
        .expect("metadata")
        .expect("indexed");
    assert_eq!(metadata.size, 12);
}

#[test]
fn snapshots_remain_readable_after_reopening() {
    let temp = tempfile::tempdir().expect("temp dir");
    let hash = {
        let storage = open_storage(&temp);
        let snapshots = storage.snapshots().expect("snapshot store");
        snapshots
            .store_bytes(b"durable content")
            .expect("stores")
            .hash
    };

    let reopened = open_storage(&temp);
    let snapshots = reopened.snapshots().expect("snapshot store");
    assert_eq!(
        snapshots.read(&hash).expect("reads"),
        b"durable content".to_vec()
    );
    assert!(snapshots.contains(&hash).expect("contains"));
}

#[test]
fn missing_snapshot_reports_not_found() {
    let temp = tempfile::tempdir().expect("temp dir");
    let storage = open_storage(&temp);
    let snapshots = storage.snapshots().expect("snapshot store");

    let error = snapshots
        .read(&ContentHash::from_bytes(b"absent"))
        .expect_err("missing");
    assert!(error.is_not_found());
}

#[cfg(unix)]
#[test]
fn opening_storage_tightens_existing_permissions() {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    let temp = tempfile::tempdir().expect("temp dir");
    let paths = data_paths(&temp);
    fs::create_dir_all(paths.root()).expect("data dir");
    fs::create_dir_all(paths.blobs_dir()).expect("snapshots dir");
    fs::write(paths.database_path(), b"").expect("database file");

    // Simulate a directory tree created by an older build or by hand.
    for path in [paths.root().to_path_buf(), paths.blobs_dir()] {
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("loosen directory");
    }
    fs::set_permissions(paths.database_path(), fs::Permissions::from_mode(0o644))
        .expect("loosen database");

    let storage = Storage::open(paths).expect("opens storage");
    let snapshots = storage.snapshots().expect("snapshot store");
    snapshots.store_bytes(b"owner only").expect("stores");

    let mode = |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;

    assert_eq!(mode(storage.paths().root()), 0o700);
    assert_eq!(mode(&storage.paths().blobs_dir()), 0o700);
    assert_eq!(mode(&storage.paths().database_path()), 0o600);

    let shard = fs::read_dir(storage.paths().blobs_dir())
        .expect("blobs dir")
        .map(|entry| entry.expect("entry").path())
        .find(|path| path.is_dir())
        .expect("shard directory");
    assert_eq!(mode(&shard), 0o700);
}

#[test]
fn data_dir_environment_override_is_used_end_to_end() {
    let temp = tempfile::tempdir().expect("temp dir");
    let override_dir = temp.path().join("custom-data");

    let environment: HashMap<String, String> = [(
        DATA_DIR_ENV_VAR.to_string(),
        override_dir.to_string_lossy().into_owned(),
    )]
    .into_iter()
    .collect();

    let paths = DataPaths::resolve_with(Platform::Linux, |key| environment.get(key).cloned())
        .expect("paths");
    assert_eq!(paths.root(), override_dir.as_path());

    let storage = Storage::open(paths).expect("opens storage");
    assert!(override_dir.join(DATABASE_FILE_NAME).is_file());
    assert_eq!(storage.schema_version().expect("version"), latest_version());
}
