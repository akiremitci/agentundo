// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: lib.rs
// Author: Ahmet Kiremitci
// Description: SQLite persistence and content-addressed snapshot storage

//! SQLite persistence and content-addressed snapshot storage for AgentUndo.
//!
//! The crate implements the contracts from `agentundo-core`:
//!
//! - [`SqliteProjectRepository`] for project registration.
//! - [`FileSnapshotStore`] and [`SqliteSnapshotStore`] for snapshot content.
//! - [`SqliteChangeRepository`] for sessions, operations and change sets.
//! - [`SqliteRecoveryJournalStore`] for the undo/redo recovery journal.
//! - [`ProjectLock`] for cross-process exclusive access to one project.
//! - [`SqliteStandardsProfileRepository`] for standards profiles and rules.
//!
//! [`Storage`] wires them together for a resolved [`DataPaths`] directory.
//! Schema changes are append-only migrations tracked in the
//! `schema_migrations` table. Migration 001 is still editable before the first
//! release; once a migration has shipped, never edit it again.

#![forbid(unsafe_code)]

pub mod ai_review;
pub mod app_settings;
pub mod change_repository;
pub mod data_dir;
pub mod database;
pub mod error;
pub mod event_sink;
pub mod hierarchy;
pub mod improvement;
pub mod integration_repository;
pub mod live;
pub mod migrations;
pub mod observe;
mod permissions;
pub mod project_lock;
pub mod project_repository;
pub mod recovery_journal;
pub mod snapshot_store;
pub mod standards_profiles;
pub mod storage;

pub use ai_review::{
    AiProviderRecord, AiReviewRecord, FindingRecord, FindingStatusEventRecord, NewAiProvider,
    NewFinding, NewReview, ProviderModelRecord, ReviewFileRecord, SqliteAiReviewRepository,
    FINDING_STATUSES, PROVIDER_KINDS, REVIEW_STATUSES, SEVERITIES,
};
pub use app_settings::SqliteSettingsRepository;
pub use change_repository::{
    OperationAttribution, OperationModelRecord, SessionTrackingRecord, SqliteChangeRepository,
};
pub use improvement::{
    ApplicationFileRecord, ApplicationRecord, ImprovementSessionRecord, NewApplication,
    NewApplicationFile, NewImprovementSession, NewProposal, ProposalRecord,
    ProposalStatusEventRecord, SqliteImprovementRepository, APPLICATION_STATUSES,
    IMPROVEMENT_CATEGORIES, IMPROVEMENT_STATUSES, PROPOSAL_STATUSES, RISK_LEVELS,
};
pub use integration_repository::{
    AdapterStatusRecord, AgentRecord, ChangeSetAttribution, IngestRequest, InstanceRecord,
    SegmentRecord, SqliteIntegrationRepository, ToolRecord,
};
pub use live::{
    LiveAgent, LiveBucket, LiveCounts, LiveDistribution, LiveFact, LiveModelSwitch, LiveOverview,
    LiveWindow, SqliteLiveRepository,
};

pub use data_dir::{DataPaths, Platform, BLOBS_DIR_NAME, DATABASE_FILE_NAME, DATA_DIR_ENV_VAR};
pub use database::Database;
pub use error::{StorageError, StorageResult};
pub use event_sink::StorageEventSink;
pub use migrations::{latest_version, MIGRATIONS};
pub use project_lock::{LockHolderInfo, LockLiveness, ProjectLock};
pub use project_repository::SqliteProjectRepository;
pub use recovery_journal::{
    NewFileAction, NewRecoveryOperation, RecoveryFileActionKind, RecoveryFileActionRecord,
    RecoveryFileActionStatus, RecoveryOperationKind, RecoveryOperationRecord,
    RecoveryOperationStatus, SqliteRecoveryJournalStore,
};
pub use snapshot_store::{FileSnapshotStore, SqliteSnapshotStore};
pub use standards_profiles::SqliteStandardsProfileRepository;
pub use storage::Storage;
