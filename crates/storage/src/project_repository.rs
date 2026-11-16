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

/// SQL predicate that matches only projects still present in the registry.
///
/// Removal is a soft delete, so every active-registry query must filter on this
/// predicate; history queries that take an explicit project id deliberately do
/// not, which keeps records of removed projects readable.
const ACTIVE_PROJECT_PREDICATE: &str = "removed_at IS NULL";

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
                        // A removed project must not resolve: this is what makes
                        // `init` reactivate it and what hides it from `changes`.
                        &format!(
                            "{SELECT_PROJECT_COLUMNS} WHERE root_path = ?1 AND {ACTIVE_PROJECT_PREDICATE}"
                        ),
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
                    "{SELECT_PROJECT_COLUMNS} WHERE {ACTIVE_PROJECT_PREDICATE} \
                     ORDER BY name COLLATE NOCASE ASC, id ASC"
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

    fn remove(&self, id: ProjectId) -> CoreResult<bool> {
        self.database
            .with_connection(|connection| remove_project(connection, id))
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

    let derived_name = match name {
        Some(name) => name.clone(),
        None => ProjectName::derive_from_path(&canonical)?,
    };
    let now = Timestamp::now();

    // An immediate transaction takes the write lock before the lookup, so two
    // concurrent registrations of the same directory serialize instead of both
    // passing the existence check.
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
    let existing: Option<(i64, Option<i64>, i64)> = transaction
        .query_row(
            "SELECT id, removed_at, created_at FROM projects WHERE root_path = ?1",
            [&root_path],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some((existing_id, removed_at, created_at)) = existing {
        if removed_at.is_none() {
            return Err(StorageError::Conflict {
                message: format!(
                    "project root {root_path} is already registered as project {existing_id}"
                ),
            });
        }
        // The root was soft-removed: revive the original row so the project
        // keeps its identifier and its history instead of becoming a new one.
        let project = reactivate_project(
            &transaction,
            existing_id,
            created_at,
            name.map(ProjectName::as_str),
            now,
        )?;
        transaction.commit()?;
        return Ok(project);
    }

    transaction
        .execute(
            "INSERT INTO projects (name, root_path, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
            params![derived_name.as_str(), root_path, now.as_millis()],
        )
        .map_err(|error| map_root_conflict(error, &root_path))?;
    let id = ProjectId::new(transaction.last_insert_rowid()).map_err(|error| {
        StorageError::Corrupted {
            message: format!("inserted project id is invalid: {error}"),
        }
    })?;

    let project = Project::new(id, derived_name, canonical, now)?;
    transaction.commit()?;
    Ok(project)
}

/// Reactivates a soft-removed project row for the same root path.
///
/// Clearing `removed_at` is the whole activation step; the row keeps its id,
/// `created_at` and every child record. Only a caller-supplied name replaces
/// the stored one, so a plain re-add (`init` without `--name`) keeps the name
/// the user chose originally.
fn reactivate_project(
    transaction: &Transaction<'_>,
    project_id: i64,
    stored_created_at: i64,
    name: Option<&str>,
    now: Timestamp,
) -> StorageResult<Project> {
    let created_at =
        Timestamp::from_millis(stored_created_at).map_err(|error| StorageError::Corrupted {
            message: format!("stored project created_at is invalid: {error}"),
        })?;
    // `Project` requires `updated_at >= created_at`; a clock that stepped back
    // must not make reactivation fail or move the timestamp backwards.
    let updated_at = now.max(created_at);

    transaction.execute(
        "UPDATE projects SET removed_at = NULL, updated_at = ?1, name = COALESCE(?2, name) \
         WHERE id = ?3",
        params![updated_at.as_millis(), name, project_id],
    )?;

    let row = transaction.query_row(
        &format!("{SELECT_PROJECT_COLUMNS} WHERE id = ?1"),
        [project_id],
        read_project_row,
    )?;
    project_from_row(row)
}

/// Soft-removes a project by clearing it from the active registry.
///
/// This function deliberately takes no path and performs no filesystem call:
/// removing a project must never delete the user's folder or any file inside
/// it, and the rows that reference the project (sessions, change sets,
/// recovery operations) must remain intact, which rules out a hard delete.
/// It returns `false` when the project is unknown or already removed.
fn remove_project(connection: &Connection, id: ProjectId) -> StorageResult<bool> {
    let now = Timestamp::now();
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
    let removed = transaction.execute(
        "UPDATE projects SET removed_at = ?1 WHERE id = ?2 AND removed_at IS NULL",
        params![now.as_millis(), id.get()],
    )?;
    transaction.commit()?;
    Ok(removed > 0)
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

    /// Opens a repository together with its database handle so a test can
    /// inspect the stored rows directly.
    fn repository_with_database() -> (tempfile::TempDir, Database, SqliteProjectRepository) {
        let temp = tempfile::tempdir().expect("temp dir");
        let database = Database::open_in_memory().expect("in-memory database");
        (
            temp,
            database.clone(),
            SqliteProjectRepository::new(database),
        )
    }

    /// Counts the rows of a child table that belong to `project_id`.
    fn child_row_count(database: &Database, table: &str, project_id: i64) -> i64 {
        database
            .with_connection(|connection| {
                connection
                    .query_row(
                        &format!("SELECT COUNT(*) FROM {table} WHERE project_id = ?1"),
                        [project_id],
                        |row| row.get(0),
                    )
                    .map_err(Into::into)
            })
            .expect("counts child rows")
    }

    /// Records every file and directory below `root` with its bytes and mode.
    ///
    /// Used by the removal test to prove that no write, delete or chmod reached
    /// the user's project folder.
    fn snapshot_tree(root: &Path) -> Vec<(PathBuf, Vec<u8>, u32)> {
        fn visit(root: &Path, directory: &Path, entries: &mut Vec<(PathBuf, Vec<u8>, u32)>) {
            let mut children: Vec<PathBuf> = fs::read_dir(directory)
                .expect("reads directory")
                .map(|entry| entry.expect("directory entry").path())
                .collect();
            children.sort();
            for path in children {
                let metadata = fs::symlink_metadata(&path).expect("metadata");
                let relative = path
                    .strip_prefix(root)
                    .expect("path is below root")
                    .to_path_buf();
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt;
                    metadata.permissions().mode()
                };
                #[cfg(not(unix))]
                let mode = 0u32;
                if metadata.is_dir() {
                    entries.push((relative, Vec::new(), mode));
                    visit(root, &path, entries);
                } else {
                    entries.push((relative, fs::read(&path).expect("reads file"), mode));
                }
            }
        }

        let mut entries = Vec::new();
        visit(root, root, &mut entries);
        entries
    }

    #[test]
    fn remove_marks_the_project_removed_and_hides_it_from_the_registry() {
        let (temp, database, repository) = repository_with_database();
        let root = project_dir(&temp, "demo");
        let project = repository.register(&root, None).expect("registers");

        assert!(repository.remove(project.id).expect("removes"));

        // The stored marker is a timestamp, not a hard delete.
        let removed_at: Option<i64> = database
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT removed_at FROM projects WHERE id = ?1",
                        [project.id.get()],
                        |row| row.get(0),
                    )
                    .map_err(Into::into)
            })
            .expect("reads marker");
        assert!(removed_at.is_some(), "removal must record removed_at");

        // The active registry hides the project everywhere...
        assert!(repository.list().expect("lists").is_empty());
        assert!(repository.find_by_root(&root).expect("looks up").is_none());
        // ...but the project itself stays readable by id, which is what keeps
        // its history reachable.
        assert_eq!(
            repository.get(project.id).expect("gets"),
            Some(project.clone())
        );
    }

    #[test]
    fn removal_preserves_sessions_change_sets_and_recovery_operations() {
        let (temp, database, repository) = repository_with_database();
        let root = project_dir(&temp, "demo");
        let project = repository.register(&root, None).expect("registers");

        database
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO sessions (id, project_id, started_at) VALUES (1, ?1, 1)",
                    [project.id.get()],
                )?;
                connection.execute(
                    "INSERT INTO operations (id, session_id, kind, created_at) VALUES (1, 1, 'agent', 1)",
                    [],
                )?;
                connection.execute(
                    "INSERT INTO change_sets (id, project_id, session_id, operation_id, created_at) VALUES (1, ?1, 1, 1, 1)",
                    [project.id.get()],
                )?;
                connection.execute(
                    "INSERT INTO file_changes (change_set_id, path, change_kind) VALUES (1, 'src/lib.rs', 'created')",
                    [],
                )?;
                connection.execute(
                    "INSERT INTO recovery_operations (id, project_id, kind, scope_json, fingerprint, created_at) VALUES (1, ?1, 'undo', '{}', 'fp', 1)",
                    [project.id.get()],
                )?;
                connection.execute(
                    "INSERT INTO recovery_file_actions (recovery_operation_id, path, action) VALUES (1, 'src/lib.rs', 'restore')",
                    [],
                )?;
                Ok(())
            })
            .expect("history rows");

        let tables = ["sessions", "change_sets", "recovery_operations"];
        let before: Vec<i64> = tables
            .iter()
            .map(|table| child_row_count(&database, table, project.id.get()))
            .collect();
        assert_eq!(
            before,
            vec![1, 1, 1],
            "fixture must have history to protect"
        );

        assert!(repository.remove(project.id).expect("removes"));

        // History preservation: a hard delete would cascade these rows away.
        let after: Vec<i64> = tables
            .iter()
            .map(|table| child_row_count(&database, table, project.id.get()))
            .collect();
        assert_eq!(after, before, "removal must not cascade into history");

        // The history is still complete and readable through its own tables.
        let file_changes: i64 = database
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT COUNT(*) FROM file_changes WHERE change_set_id = 1",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(Into::into)
            })
            .expect("counts file changes");
        assert_eq!(file_changes, 1);
    }

    #[test]
    fn removal_never_touches_the_project_folder_or_its_files() {
        let (temp, repository) = repository();
        let root = project_dir(&temp, "precious");
        fs::create_dir_all(root.join("src").join("nested")).expect("nested directory");
        fs::write(root.join("main.rs"), b"fn main() {}\n").expect("writes main");
        fs::write(root.join("src").join("nested").join("keep.txt"), b"keep me")
            .expect("writes keep");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root.join("main.rs"), fs::Permissions::from_mode(0o640))
                .expect("chmod main");
        }

        let project = repository.register(&root, None).expect("registers");
        let before = snapshot_tree(&root);
        assert_eq!(before.len(), 4, "two files and two directories");

        assert!(repository.remove(project.id).expect("removes"));

        let after = snapshot_tree(&root);
        // Byte-for-byte and mode-for-mode equality: removing a project is a
        // registry operation and must never delete or rewrite user files.
        assert_eq!(after, before, "removal wrote to the project folder");
        assert!(root.is_dir(), "the project folder must still exist");
        assert_eq!(
            fs::read(root.join("main.rs")).expect("main.rs still readable"),
            b"fn main() {}\n"
        );
        assert_eq!(
            fs::read(root.join("src").join("nested").join("keep.txt"))
                .expect("keep.txt still readable"),
            b"keep me"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(root.join("main.rs"))
                    .expect("main.rs metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o640,
                "removal must not change file permissions"
            );
        }
    }

    #[test]
    fn re_registering_a_removed_root_reactivates_the_same_project() {
        let (temp, repository) = repository();
        let root = project_dir(&temp, "demo");
        let original_name = ProjectName::new("Original").unwrap();
        let original = repository
            .register(&root, Some(&original_name))
            .expect("registers");
        assert!(repository.remove(original.id).expect("removes"));
        assert!(repository.find_by_root(&root).expect("looks up").is_none());

        // A re-add without a name keeps the stored name and the original id.
        let reactivated = repository
            .register(&root, None)
            .expect("re-adding a removed root reactivates it");
        assert_eq!(reactivated.id, original.id, "reactivation keeps the id");
        assert_eq!(reactivated.name, original_name);
        assert_eq!(reactivated.created_at, original.created_at);
        assert!(reactivated.updated_at >= original.updated_at);
        assert_eq!(
            repository.find_by_root(&root).expect("looks up"),
            Some(reactivated.clone())
        );
        assert_eq!(repository.list().expect("lists"), vec![reactivated.clone()]);

        // Once active again the root conflicts like any other registration.
        let error = repository
            .register(&root, None)
            .expect_err("an active root still conflicts");
        assert!(matches!(error, CoreError::Conflict { .. }));

        // An explicit name replaces the stored one on the same row.
        assert!(repository.remove(reactivated.id).expect("removes again"));
        let renamed_name = ProjectName::new("Renamed").unwrap();
        let renamed = repository
            .register(&root, Some(&renamed_name))
            .expect("reactivates with a new name");
        assert_eq!(renamed.id, original.id);
        assert_eq!(renamed.name, renamed_name);
        assert_eq!(repository.list().expect("lists").len(), 1);
    }

    #[test]
    fn removing_an_unknown_or_already_removed_project_returns_false() {
        let (temp, repository) = repository();
        assert!(!repository
            .remove(ProjectId::new(999).expect("id"))
            .expect("unknown id"));

        let root = project_dir(&temp, "demo");
        let project = repository.register(&root, None).expect("registers");
        assert!(repository.remove(project.id).expect("removes"));
        // Idempotent: a second removal is a no-op, not an error.
        assert!(!repository.remove(project.id).expect("removes again"));
        assert!(repository.list().expect("lists").is_empty());
    }
}
