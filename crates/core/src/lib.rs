// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Core domain logic and inter-module contracts for AgentUndo

//! Core domain logic and inter-module contracts for AgentUndo.
//!
//! This crate contains no I/O beyond the pure helpers needed to validate domain
//! values. Persistence lives in `agentundo-storage`, which implements the traits
//! defined here:
//!
//! - [`ProjectRepository`] registers and lists monitored projects.
//! - [`SnapshotStore`] stores content-addressed file snapshots.
//! - [`ChangeTracker`] records before/after states of changed files.
//! - [`ActivityQuery`] and [`ActivityPage`] describe the paginated activity
//!   history that history screens browse.
//! - [`ActivityStats`] aggregates that history by agent, provider, model and
//!   task reference.
//!
//! Modules such as recovery and AI review depend on these contracts rather than
//! on a concrete database, which keeps the storage engine replaceable.

#![forbid(unsafe_code)]

pub mod activity;
pub mod change;
pub mod clock;
pub mod error;
pub mod hash;
pub mod id;
pub mod integration;
pub mod path;
pub mod project;
pub mod repository;
pub mod snapshot;
pub mod standards;
pub mod tracker;

pub use activity::{
    ActivityDimension, ActivityEntry, ActivityPage, ActivityQuery, ActivityStatBucket,
    ActivityStats,
};

pub use change::{
    ChangeKind, ChangeSet, DraftChangeSet, FileChange, FileState, LineStats, PathState,
};
pub use clock::Timestamp;
pub use error::{CoreError, CoreResult};
pub use hash::ContentHash;
pub use id::{
    AgentId, ChangeSetId, ExecutionSegmentId, OperationId, ProjectId, SessionId, ToolId,
    ToolInstanceId,
};
pub use project::{Project, ProjectName};
pub use repository::ProjectRepository;
pub use snapshot::{SnapshotMetadata, SnapshotStore, StoredSnapshot};
pub use standards::{
    CloneProfileError, Profile, ProfileId, ProfileIdError, ProfileName, ProfileNameError,
    ProfileRegistry, RemoveProfileError, Rule, RuleCategory,
};
pub use tracker::{ChangeScope, ChangeTracker};
