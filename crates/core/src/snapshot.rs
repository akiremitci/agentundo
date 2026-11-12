// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: snapshot.rs
// Author: Ahmet Kiremitci
// Description: Content-addressed snapshot storage contract

use std::path::Path;

use crate::clock::Timestamp;
use crate::error::CoreResult;
use crate::hash::ContentHash;

/// Result of storing content in a snapshot store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSnapshot {
    /// Content hash that identifies the stored bytes.
    pub hash: ContentHash,
    /// Length of the stored content in bytes.
    pub size: u64,
    /// `true` when the content was already present and no write was needed.
    pub existed: bool,
}

impl StoredSnapshot {
    /// Creates a stored snapshot description.
    pub fn new(hash: ContentHash, size: u64, existed: bool) -> Self {
        Self {
            hash,
            size,
            existed,
        }
    }
}

/// Metadata recorded alongside a stored snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotMetadata {
    /// Content hash used as the primary key.
    pub hash: ContentHash,
    /// Content length in bytes.
    pub size: u64,
    /// Time the snapshot was first stored.
    pub created_at: Timestamp,
}

impl SnapshotMetadata {
    /// Creates snapshot metadata.
    pub fn new(hash: ContentHash, size: u64, created_at: Timestamp) -> Self {
        Self {
            hash,
            size,
            created_at,
        }
    }
}

/// Content-addressed blob storage used by recovery operations.
///
/// Implementations must be idempotent: storing the same bytes twice produces
/// exactly one blob, and the second call reports `existed = true`. Writes must
/// be atomic so that a crash never leaves a partially written snapshot behind.
pub trait SnapshotStore {
    /// Stores an in-memory buffer and returns its content hash.
    fn store_bytes(&self, content: &[u8]) -> CoreResult<StoredSnapshot>;

    /// Stores the content of a regular file located below `root`.
    ///
    /// `path` must be relative to `root`. Implementations must reject absolute
    /// paths, symlinked path components and any file whose canonical location
    /// is outside the canonical root: following a link would snapshot content
    /// that is not part of the project. Non-regular files are rejected too.
    fn store_file(&self, root: &Path, path: &Path) -> CoreResult<StoredSnapshot>;

    /// Returns `true` when content with this hash is stored.
    fn contains(&self, hash: &ContentHash) -> CoreResult<bool>;

    /// Reads stored content back, verifying it against `hash`.
    fn read(&self, hash: &ContentHash) -> CoreResult<Vec<u8>>;
}
