// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: project_repository.rs
// Author: Ahmet Kiremitci
// Description: SQLite implementation of the core project repository contract

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use agentundo_core::{
    CoreError, CoreResult, Project, ProjectId, ProjectName, ProjectRepository, Timestamp,
};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

const SELECT_PROJECT_COLUMNS: &str =
    "SELECT id, name, root_path, created_at, updated_at FROM projects";

/// Project registry backed by SQLite.
#[derive(Clone)]
pub struct SqliteProjectRepository {
    database: Database,
}

impl SqliteProjectRepository {
    /// Creates a repository that uses the given database handle.
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

impl ProjectRepository for SqliteProjectRepository {
    fn register(&self, root: &Path, name: Option<&ProjectName>) -> CoreResult<Project> {
        self.database
            .with_connection(|connection| register_project(connection, root, name))
            .map_err(CoreError::from)
    }

    fn get(&self, id: ProjectId) -> CoreResult<Option<Project>> {
        self.database
            .with_connection(|connection| {
                connection
                    .query_row(
                        &format!("{SELECT_PROJECT_COLUMNS} WHERE id = ?1"),
                        [id.get()],
                        read_project_row,
                    )
                    .optional()?
                    .map(project_from_row)
                    .transpose()
            })
            .map_err(CoreError::from)
    }

    fn find_by_root(&self, root: &Path) -> CoreResult<Option<Project>> {
        let canonical = match canonicalize_if_exists(root)? {
            Some(canonical) => canonical,
            None => return Ok(None),
        };
        let root_path = canonical_path_to_string(&canonical)?;

        self.database
            .with_connection(|connection| {
                connection
                    .query_row(
                        &format!("{SELECT_PROJECT_COLUMNS} WHERE root_path = ?1"),
                        [root_path],
                        read_project_row,
                    )
                    .optional()?
                    .map(project_from_row)
                    .transpose()
            })
            .map_err(CoreError::from)
    }

    fn list(&self) -> CoreResult<Vec<Project>> {
        self.database
            .with_connection(|connection| {
                let mut statement = connection.prepare(&format!(
                    "{SELECT_PROJECT_COLUMNS} ORDER BY name COLLATE NOCASE ASC, id ASC"
                ))?;
                let rows = statement.query_map([], read_project_row)?;
                let mut projects = Vec::new();
                for row in rows {
                    projects.push(project_from_row(row?)?);
                }
                Ok(projects)
            })
            .map_err(CoreError::from)
    }
}

/// Raw column values as stored in SQLite, before domain validation.
struct ProjectRow {
    id: i64,
    name: String,
    root_path: String,
    created_at: i64,
    updated_at: i64,
}

fn read_project_row(row: &Row<'_>) -> rusqlite::Result<ProjectRow> {
    Ok(ProjectRow {
        id: row.get(0)?,
        name: row.get(1)?,
        root_path: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn project_from_row(row: ProjectRow) -> StorageResult<Project> {
    let id = ProjectId::new(row.id).map_err(|error| StorageError::Corrupted {
        message: format!("stored project id is invalid: {error}"),
    })?;
    let name = ProjectName::new(row.name).map_err(|error| StorageError::Corrupted {
        message: format!("stored project name is invalid: {error}"),
    })?;
    let created_at =
        Timestamp::from_millis(row.created_at).map_err(|error| StorageError::Corrupted {
            message: format!("stored project created_at is invalid: {error}"),
        })?;
    let updated_at =
        Timestamp::from_millis(row.updated_at).map_err(|error| StorageError::Corrupted {
            message: format!("stored project updated_at is invalid: {error}"),
        })?;

    Project::new(id, name, PathBuf::from(row.root_path), created_at)
        .and_then(|project| project.with_updated_at(updated_at))
        .map_err(|error| StorageError::Corrupted {
            message: format!("stored project is invalid: {error}"),
        })
}

fn register_project(
    connection: &Connection,
    root: &Path,
    name: Option<&ProjectName>,
) -> StorageResult<Project> {
    let canonical = canonicalize_project_root(root)?;
    let root_path = canonical_path_to_string(&canonical)?;

    let name = match name {
        Some(name) => name.clone(),
        None => ProjectName::derive_from_path(&canonical)?,
    };
    let now = Timestamp::now();

    // An immediate transaction takes the write lock before the lookup, so two
    // concurrent registrations of the same directory serialize instead of both
    // passing the existence check.
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
    let existing: Option<i64> = transaction
        .query_row(
            "SELECT id FROM projects WHERE root_path = ?1",
            [&root_path],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(existing_id) = existing {
        return Err(StorageError::Conflict {
            message: format!(
                "project root {root_path} is already registered as project {existing_id}"
            ),
        });
    }

    transaction
        .execute(
            "INSERT INTO projects (name, root_path, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
            params![name.as_str(), root_path, now.as_millis()],
        )
        .map_err(|error| map_root_conflict(error, &root_path))?;
    let id = ProjectId::new(transaction.last_insert_rowid()).map_err(|error| {
        StorageError::Corrupted {
            message: format!("inserted project id is invalid: {error}"),
        }
    })?;

    let project = Project::new(id, name, canonical, now)?;
    transaction.commit()?;
    Ok(project)
}

/// Maps a UNIQUE violation on `projects.root_path` to a domain conflict.
///
/// The transactional existence check normally catches duplicates, but a
/// concurrent writer can still win the race between the check and the insert.
/// SQLite reports that case as a constraint violation, which callers must see
/// as a conflict rather than an opaque database error.
fn map_root_conflict(error: rusqlite::Error, root_path: &str) -> StorageError {
    if is_unique_root_violation(&error) {
        return StorageError::Conflict {
            message: format!("project root {root_path} is already registered"),
        };
    }
    StorageError::from(error)
}

fn is_unique_root_violation(error: &rusqlite::Error) -> bool {
    match error {
        rusqlite::Error::SqliteFailure(failure, message) => {
            failure.code == rusqlite::ErrorCode::ConstraintViolation
                && (failure.extended_code == 2067 // SQLITE_CONSTRAINT_UNIQUE
                    || message
                        .as_deref()
                        .is_some_and(|message| message.contains("projects.root_path")))
        }
        _ => false,
    }
}

fn canonicalize_project_root(root: &Path) -> StorageResult<PathBuf> {
    let metadata = fs::metadata(root).map_err(|source| match source.kind() {
        io::ErrorKind::NotFound => StorageError::InvalidPath {
            path: root.to_path_buf(),
            reason: "project root does not exist",
        },
        _ => StorageError::io("inspect project root", source),
    })?;
    if !metadata.is_dir() {
        return Err(StorageError::InvalidPath {
            path: root.to_path_buf(),
            reason: "project root is not a directory",
        });
    }

    fs::canonicalize(root).map_err(|source| StorageError::io("canonicalize project root", source))
}

fn canonicalize_if_exists(root: &Path) -> StorageResult<Option<PathBuf>> {
    match fs::canonicalize(root) {
        Ok(canonical) => Ok(Some(canonical)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(StorageError::io("canonicalize project root", source)),
    }
}

fn canonical_path_to_string(path: &Path) -> StorageResult<String> {
    path.to_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| StorageError::InvalidPath {
            path: path.to_path_buf(),
            reason: "project root is not valid UTF-8",
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository() -> (tempfile::TempDir, SqliteProjectRepository) {
        let temp = tempfile::tempdir().expect("temp dir");
        let database = Database::open_in_memory().expect("in-memory database");
        (temp, SqliteProjectRepository::new(database))
    }

    fn project_dir(temp: &tempfile::TempDir, name: &str) -> PathBuf {
        let path = temp.path().join(name);
        fs::create_dir_all(&path).expect("project directory");
        path
    }

    #[test]
    fn register_get_and_list_round_trip() {
        let (temp, repository) = repository();
        let root = project_dir(&temp, "demo");
        let name = ProjectName::new("Demo App").unwrap();

        let registered = repository.register(&root, Some(&name)).expect("registers");
        assert_eq!(registered.name, name);
        assert_eq!(registered.root, fs::canonicalize(&root).unwrap());
        assert_eq!(registered.created_at, registered.updated_at);

        let fetched = repository
            .get(registered.id)
            .expect("gets")
            .expect("present");
        assert_eq!(fetched, registered);

        let listed = repository.list().expect("lists");
        assert_eq!(listed, vec![registered]);
    }

    #[test]
    fn registering_the_same_root_twice_conflicts() {
        let (temp, repository) = repository();
        let root = project_dir(&temp, "demo");

        repository.register(&root, None).expect("first");
        let error = repository
            .register(&root, None)
            .expect_err("second must conflict");
        assert!(matches!(error, CoreError::Conflict { .. }));
    }

    #[test]
    fn registration_derives_a_name_when_none_is_given() {
        let (temp, repository) = repository();
        let root = project_dir(&temp, "derived-name");

        let project = repository.register(&root, None).expect("registers");
        assert_eq!(project.name.as_str(), "derived-name");
    }

    #[test]
    fn find_by_root_canonicalizes_the_lookup_path() {
        let (temp, repository) = repository();
        let root = project_dir(&temp, "demo");
        let project = repository.register(&root, None).expect("registers");

        let lookup = temp.path().join(".").join("demo").join(".");
        let found = repository.find_by_root(&lookup).expect("looks up");
        assert_eq!(found, Some(project));

        let missing = repository
            .find_by_root(&temp.path().join("does-not-exist"))
            .expect("missing root is not an error");
        assert!(missing.is_none());
    }

    #[test]
    fn registration_rejects_missing_paths_and_files() {
        let (temp, repository) = repository();

        let error = repository
            .register(&temp.path().join("missing"), None)
            .expect_err("missing path");
        assert!(matches!(error, CoreError::InvalidInput { .. }));

        let file = temp.path().join("file.txt");
        fs::write(&file, b"content").expect("write file");
        let error = repository.register(&file, None).expect_err("file path");
        assert!(matches!(error, CoreError::InvalidInput { .. }));
    }

    #[test]
    fn list_is_ordered_by_name_case_insensitively() {
        let (temp, repository) = repository();
        for (directory, name) in [("a", "zeta"), ("b", "Alpha"), ("c", "beta"), ("d", "Alpha")] {
            let root = project_dir(&temp, directory);
            let name = ProjectName::new(name).unwrap();
            repository.register(&root, Some(&name)).expect("registers");
        }

        let names: Vec<String> = repository
            .list()
            .expect("lists")
            .into_iter()
            .map(|project| project.name.to_string())
            .collect();
        assert_eq!(names, vec!["Alpha", "Alpha", "beta", "zeta"]);
    }

    #[test]
    fn get_returns_none_for_unknown_ids() {
        let (_temp, repository) = repository();
        assert!(repository
            .get(ProjectId::new(999).unwrap())
            .expect("gets")
            .is_none());
    }

    #[test]
    fn registered_projects_are_visible_through_a_cloned_repository() {
        let (temp, repository) = repository();
        let root = project_dir(&temp, "demo");
        repository.register(&root, None).expect("registers");

        let clone = repository.clone();
        assert_eq!(clone.list().expect("lists").len(), 1);
    }

    #[test]
    fn unique_root_violations_are_reported_as_conflicts() {
        let database = Database::open_in_memory().expect("database");
        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO projects (name, root_path, created_at, updated_at) VALUES ('demo', '/work/demo', 1, 1)",
                    [],
                )?;
                let error = connection
                    .execute(
                        "INSERT INTO projects (name, root_path, created_at, updated_at) VALUES ('other', '/work/demo', 1, 1)",
                        [],
                    )
                    .expect_err("duplicate root must violate the unique index");

                assert!(is_unique_root_violation(&error));
                assert!(matches!(
                    map_root_conflict(error, "/work/demo"),
                    StorageError::Conflict { .. }
                ));
                Ok(())
            })
            .expect("constraint mapping");
    }
}
