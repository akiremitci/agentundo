// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: storage.rs
// Author: Ahmet Kiremitci
// Description: Facade wiring the data directory, database and blob store together

use crate::ai_review::SqliteAiReviewRepository;
use crate::app_settings::SqliteSettingsRepository;
use crate::change_repository::SqliteChangeRepository;
use crate::data_dir::DataPaths;
use crate::database::Database;
use crate::error::StorageResult;
use crate::hierarchy::SqliteHierarchyRepository;
use crate::improvement::SqliteImprovementRepository;
use crate::integration_repository::SqliteIntegrationRepository;
use crate::live::SqliteLiveRepository;
use crate::project_repository::SqliteProjectRepository;
use crate::recovery_journal::SqliteRecoveryJournalStore;
use crate::snapshot_store::{FileSnapshotStore, SqliteSnapshotStore};
use crate::standards_profiles::SqliteStandardsProfileRepository;

/// Entry point to all persistent AgentUndo state.
///
/// Opening the storage creates the data directory, opens (or creates) the
/// SQLite database and applies pending migrations. The facade hands out
/// repositories and stores that implement the core contracts; callers never
/// touch SQL directly.
#[derive(Clone)]
pub struct Storage {
    paths: DataPaths,
    database: Database,
}

impl Storage {
    /// Opens storage rooted at `paths`.
    ///
    /// After the migrations the connection refreshes the planner statistics
    /// with `PRAGMA optimize`. Without persisted statistics SQLite cannot tell
    /// a selective filter from a sequential one and picks the ordered index for
    /// every history query, which measurably slows the filtered views down. The
    /// call is cheap (about 15 ms on a 100k change set history) and SQLite only
    /// re-analyses a table when it has changed enough to matter.
    pub fn open(paths: DataPaths) -> StorageResult<Self> {
        paths.ensure_created()?;
        let database = Database::open(paths.database_path())?;
        database.with_connection(|connection| {
            connection.execute_batch("PRAGMA optimize;")?;
            Ok(())
        })?;
        Ok(Self { paths, database })
    }

    /// Returns the resolved data locations.
    pub fn paths(&self) -> &DataPaths {
        &self.paths
    }

    /// Returns the database handle for repositories that need it.
    pub fn database(&self) -> &Database {
        &self.database
    }

    /// Returns the applied schema version.
    pub fn schema_version(&self) -> StorageResult<u32> {
        self.database.schema_version()
    }

    /// Returns the project registry.
    pub fn projects(&self) -> SqliteProjectRepository {
        SqliteProjectRepository::new(self.database.clone())
    }

    /// Returns the content-addressed snapshot store.
    pub fn snapshots(&self) -> StorageResult<SqliteSnapshotStore> {
        let blobs = FileSnapshotStore::open(self.paths.blobs_dir())?;
        Ok(SqliteSnapshotStore::new(self.database.clone(), blobs))
    }

    /// Returns the recovery journal store.
    pub fn recovery_journal(&self) -> SqliteRecoveryJournalStore {
        SqliteRecoveryJournalStore::new(&self.database)
    }

    /// Returns the change set repository.
    pub fn changes(&self) -> SqliteChangeRepository {
        SqliteChangeRepository::new(&self.database)
    }

    /// Returns the tool-agnostic integration identity and ingest repository.
    pub fn integrations(&self) -> SqliteIntegrationRepository {
        SqliteIntegrationRepository::new(&self.database)
    }

    /// Returns the hierarchical tracking repository.
    pub fn hierarchy(&self) -> SqliteHierarchyRepository {
        SqliteHierarchyRepository::new(&self.database)
    }

    /// Returns the live monitoring query repository.
    pub fn live(&self) -> SqliteLiveRepository {
        SqliteLiveRepository::new(&self.database)
    }

    /// Returns the standards profiles repository.
    pub fn standards_profiles(&self) -> SqliteStandardsProfileRepository {
        SqliteStandardsProfileRepository::new(self.database.clone())
    }

    /// Returns the code improvement session, proposal and application repository.
    pub fn improvements(&self) -> SqliteImprovementRepository {
        SqliteImprovementRepository::new(self.database.clone())
    }

    /// Returns the AI provider configuration and review history repository.
    pub fn ai_reviews(&self) -> SqliteAiReviewRepository {
        SqliteAiReviewRepository::new(self.database.clone())
    }

    /// Returns the durable desktop settings store.
    pub fn settings(&self) -> SqliteSettingsRepository {
        SqliteSettingsRepository::new(self.database.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentundo_core::ProjectRepository;

    #[test]
    fn open_creates_the_data_directory_and_schema() {
        let temp = tempfile::tempdir().expect("temp dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");

        let storage = Storage::open(paths.clone()).expect("opens");
        assert!(paths.database_path().is_file());
        assert!(paths.blobs_dir().is_dir());
        assert_eq!(
            storage.schema_version().expect("version"),
            crate::migrations::latest_version()
        );
    }

    #[test]
    fn recovery_journal_is_available_through_the_facade() {
        use agentundo_core::ProjectId;

        let temp = tempfile::tempdir().expect("temp dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
        let storage = Storage::open(paths).expect("opens");

        let journal = storage.recovery_journal();
        assert!(journal
            .list_recent_operations(ProjectId::new(1).expect("id"), 10)
            .expect("lists")
            .is_empty());
    }

    #[test]
    fn change_repository_is_available_through_the_facade() {
        use agentundo_core::ProjectId;

        let temp = tempfile::tempdir().expect("temp dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
        let storage = Storage::open(paths).expect("opens");

        let changes = storage.changes();
        assert!(changes
            .change_sets_for_project(ProjectId::new(1).expect("id"), 10)
            .expect("lists")
            .is_empty());
        assert!(changes
            .latest_change_set_id(ProjectId::new(1).expect("id"))
            .expect("reads")
            .is_none());
    }

    #[test]
    fn standards_profiles_is_available_through_the_facade() {
        let temp = tempfile::tempdir().expect("temp dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
        let storage = Storage::open(paths).expect("opens");

        let profiles = storage.standards_profiles();
        let list = profiles.list().expect("lists profiles");
        // Should have at least the two built-in profiles
        assert!(list.iter().any(|p| p.id.as_str() == "agentundo-default"));
        assert!(list.iter().any(|p| p.id.as_str() == "neutral"));
    }

    #[test]
    fn cloned_storage_handles_share_one_database() {
        let temp = tempfile::tempdir().expect("temp dir");
        let paths = DataPaths::from_root(temp.path().join("data")).expect("valid paths");
        let root = temp.path().join("project");
        std::fs::create_dir(&root).expect("project dir");

        let storage = Storage::open(paths).expect("opens");
        let clone = storage.clone();

        clone.projects().register(&root, None).expect("registers");
        assert_eq!(storage.projects().list().expect("lists").len(), 1);
        assert_eq!(
            clone.schema_version().expect("version"),
            storage.schema_version().expect("version")
        );
    }
}
