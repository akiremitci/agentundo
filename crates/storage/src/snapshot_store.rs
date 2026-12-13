// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: snapshot_store.rs
// Author: Ahmet Kiremitci
// Description: Content-addressed blob store with atomic deduplicated writes

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use agentundo_core::path::normalize_relative;
use agentundo_core::{
    ContentHash, CoreError, CoreResult, SnapshotMetadata, SnapshotStore, StoredSnapshot, Timestamp,
};
use rusqlite::{params, OptionalExtension};

use crate::database::Database;
use crate::error::{StorageError, StorageResult};
use crate::permissions::restrict_to_owner;

/// Maximum number of blobs per shard directory is bounded by the two-character
/// prefix, which keeps directory listings fast on large projects.
const SHARD_PREFIX_LENGTH: usize = 2;

/// Filesystem-backed content-addressed blob store.
///
/// Blobs are stored once per SHA-256 hash under `<blobs_dir>/<prefix>/<rest>`
/// and written atomically: content is written to a temporary file in the
/// destination shard, verified, fsynced, made read-only and then renamed into
/// place. A crash therefore leaves either the old state or a complete blob,
/// never a truncated one.
pub struct FileSnapshotStore {
    blobs_dir: PathBuf,
    temp_counter: AtomicU64,
}

impl FileSnapshotStore {
    /// Opens the blob store in `blobs_dir`, creating it when missing.
    ///
    /// The directory must be absolute and must not be a symlink, so that stored
    /// snapshots cannot be redirected outside the application data directory.
    pub fn open(blobs_dir: impl Into<PathBuf>) -> StorageResult<Self> {
        let blobs_dir = blobs_dir.into();
        if !blobs_dir.is_absolute() {
            return Err(StorageError::InvalidPath {
                path: blobs_dir,
                reason: "snapshot directory must be absolute",
            });
        }

        fs::create_dir_all(&blobs_dir)
            .map_err(|source| StorageError::io("create snapshot directory", source))?;

        let metadata = fs::symlink_metadata(&blobs_dir)
            .map_err(|source| StorageError::io("inspect snapshot directory", source))?;
        if metadata.file_type().is_symlink() {
            return Err(StorageError::InvalidPath {
                path: blobs_dir,
                reason: "snapshot directory must not be a symlink",
            });
        }
        if !metadata.is_dir() {
            return Err(StorageError::InvalidPath {
                path: blobs_dir,
                reason: "snapshot directory path is not a directory",
            });
        }

        // Snapshots contain project source code; tighten the mode even when the
        // directory already existed with looser permissions.
        restrict_to_owner(&blobs_dir, 0o700)?;

        Ok(Self {
            blobs_dir,
            temp_counter: AtomicU64::new(0),
        })
    }

    /// Root directory holding the stored blobs.
    pub fn blobs_dir(&self) -> &Path {
        &self.blobs_dir
    }

    fn shard_dir(&self, hash: &ContentHash) -> PathBuf {
        self.blobs_dir.join(&hash.as_str()[..SHARD_PREFIX_LENGTH])
    }

    fn blob_path(&self, hash: &ContentHash) -> PathBuf {
        self.shard_dir(hash)
            .join(&hash.as_str()[SHARD_PREFIX_LENGTH..])
    }

    /// Inspects the shard directory holding `hash`, rejecting a tampered shard.
    ///
    /// Returns `None` when the shard does not exist yet.
    fn existing_shard(&self, hash: &ContentHash) -> StorageResult<Option<PathBuf>> {
        let shard = self.shard_dir(hash);
        match fs::symlink_metadata(&shard) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(StorageError::InvalidPath {
                        path: shard,
                        reason: "snapshot shard must not be a symlink",
                    });
                }
                if !metadata.is_dir() {
                    return Err(StorageError::InvalidPath {
                        path: shard,
                        reason: "snapshot shard is not a directory",
                    });
                }
                Ok(Some(shard))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(StorageError::io("inspect snapshot shard", source)),
        }
    }

    /// Returns the validated blob path and metadata, or `None` when absent.
    ///
    /// Both the shard directory and the final file must be real (non-symlink)
    /// entries, and the canonical blob location must stay inside the store. A
    /// tampered store therefore cannot redirect a read outside `blobs_dir`,
    /// even when only an ancestor directory was replaced with a link.
    fn blob_metadata(&self, hash: &ContentHash) -> StorageResult<Option<(PathBuf, fs::Metadata)>> {
        let Some(shard) = self.existing_shard(hash)? else {
            return Ok(None);
        };

        let path = shard.join(&hash.as_str()[SHARD_PREFIX_LENGTH..]);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(StorageError::io("inspect snapshot blob", source)),
        };

        if metadata.file_type().is_symlink() {
            return Err(StorageError::InvalidPath {
                path,
                reason: "snapshot blob must not be a symlink",
            });
        }
        if !metadata.is_file() {
            return Err(StorageError::InvalidPath {
                path,
                reason: "snapshot blob is not a regular file",
            });
        }

        self.ensure_inside_store(&path)?;
        Ok(Some((path, metadata)))
    }

    /// Rejects a blob whose canonical location escapes the store directory.
    fn ensure_inside_store(&self, path: &Path) -> StorageResult<()> {
        let canonical_path = fs::canonicalize(path)
            .map_err(|source| StorageError::io("resolve snapshot blob", source))?;
        let canonical_root = fs::canonicalize(&self.blobs_dir)
            .map_err(|source| StorageError::io("resolve snapshot directory", source))?;

        if !canonical_path.starts_with(&canonical_root) {
            return Err(StorageError::InvalidPath {
                path: path.to_path_buf(),
                reason: "snapshot blob resolves outside the snapshot directory",
            });
        }
        Ok(())
    }

    /// Returns the size of an existing blob, or `None` when it is absent.
    fn existing_size(&self, hash: &ContentHash) -> StorageResult<Option<u64>> {
        Ok(self
            .blob_metadata(hash)?
            .map(|(_, metadata)| metadata.len()))
    }

    /// Reads a stored blob, refusing one larger than `max_bytes`.
    ///
    /// Returns `None` when the blob is absent. The bound keeps a caller from
    /// loading a huge generated file into memory; the review context builder
    /// treats an oversized file as unsupported and says so in its report
    /// instead of silently truncating it into a misleading diff.
    pub fn read_bytes_limited(
        &self,
        hash: &ContentHash,
        max_bytes: usize,
    ) -> StorageResult<Option<Vec<u8>>> {
        let Some((path, metadata)) = self.blob_metadata(hash)? else {
            return Ok(None);
        };
        if metadata.len() > max_bytes as u64 {
            return Err(StorageError::Unsupported {
                message: format!(
                    "snapshot {} is larger than the {max_bytes} byte read limit",
                    hash.short(12)
                ),
            });
        }
        let bytes =
            fs::read(&path).map_err(|source| StorageError::io("read snapshot blob", source))?;
        Ok(Some(bytes))
    }

    fn store_bytes_impl(&self, content: &[u8]) -> StorageResult<StoredSnapshot> {
        let hash = ContentHash::from_bytes(content);
        let size = content.len() as u64;

        if let Some(existing_size) = self.existing_size(&hash)? {
            if existing_size != size {
                return Err(size_mismatch(&hash, existing_size, size));
            }
            return Ok(StoredSnapshot::new(hash, existing_size, true));
        }

        let written = self.write_atomic(&hash, size, |file| file.write_all(content))?;
        if !written {
            let existing_size =
                self.existing_size(&hash)?
                    .ok_or_else(|| StorageError::Corrupted {
                        message: format!(
                            "snapshot {} disappeared after a concurrent write",
                            hash.short(12)
                        ),
                    })?;
            if existing_size != size {
                return Err(size_mismatch(&hash, existing_size, size));
            }
            return Ok(StoredSnapshot::new(hash, existing_size, true));
        }

        Ok(StoredSnapshot::new(hash, size, false))
    }

    fn store_file_impl(&self, root: &Path, path: &Path) -> StorageResult<StoredSnapshot> {
        // Paths are project-relative by contract: reject absolute paths and any
        // `..` traversal before touching the filesystem.
        let relative = normalize_relative(path).map_err(StorageError::Core)?;
        let canonical_root = canonical_project_root(root)?;
        let file = resolve_tracked_file(&canonical_root, &relative, path)?;

        let metadata = fs::symlink_metadata(&file)
            .map_err(|source| StorageError::io("inspect file before snapshot", source))?;
        let size = metadata.len();
        let hash = ContentHash::from_reader(
            File::open(&file)
                .map_err(|source| StorageError::io("open file for hashing", source))?,
        )?;

        if let Some(existing_size) = self.existing_size(&hash)? {
            if existing_size != size {
                return Err(size_mismatch(&hash, existing_size, size));
            }
            return Ok(StoredSnapshot::new(hash, existing_size, true));
        }

        let written = self.write_atomic(&hash, size, |file_handle| {
            let mut source = File::open(&file)?;
            io::copy(&mut source, file_handle)?;
            Ok(())
        })?;

        if !written {
            let existing_size =
                self.existing_size(&hash)?
                    .ok_or_else(|| StorageError::Corrupted {
                        message: format!(
                            "snapshot {} disappeared after a concurrent write",
                            hash.short(12)
                        ),
                    })?;
            if existing_size != size {
                return Err(size_mismatch(&hash, existing_size, size));
            }
            return Ok(StoredSnapshot::new(hash, existing_size, true));
        }

        Ok(StoredSnapshot::new(hash, size, false))
    }

    fn read_impl(&self, hash: &ContentHash) -> StorageResult<Vec<u8>> {
        let Some((path, _)) = self.blob_metadata(hash)? else {
            return Err(StorageError::NotFound {
                entity: "snapshot",
                id: hash.to_string(),
            });
        };

        let content =
            fs::read(&path).map_err(|source| StorageError::io("read snapshot blob", source))?;

        // Verify on read: a mutated blob must never be restored silently.
        let actual = ContentHash::from_bytes(&content);
        if actual != *hash {
            return Err(StorageError::Corrupted {
                message: format!(
                    "snapshot {} does not match its content hash (found {})",
                    hash.short(12),
                    actual.short(12)
                ),
            });
        }

        Ok(content)
    }

    fn contains_impl(&self, hash: &ContentHash) -> StorageResult<bool> {
        Ok(self.existing_size(hash)?.is_some())
    }

    /// Writes `hash` atomically, returning `true` when this call created it.
    ///
    /// The closure fills the temporary file. The written bytes are re-hashed and
    /// compared with `hash` before the rename, so a source file that changed
    /// between hashing and copying is detected instead of being stored under a
    /// wrong address.
    fn write_atomic(
        &self,
        hash: &ContentHash,
        expected_size: u64,
        write: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> StorageResult<bool> {
        if self.existing_size(hash)?.is_some() {
            return Ok(false);
        }

        let shard = self.shard_dir(hash);
        fs::create_dir_all(&shard)
            .map_err(|source| StorageError::io("create snapshot shard", source))?;
        let shard_metadata = fs::symlink_metadata(&shard)
            .map_err(|source| StorageError::io("inspect snapshot shard", source))?;
        if shard_metadata.file_type().is_symlink() {
            return Err(StorageError::InvalidPath {
                path: shard,
                reason: "snapshot shard must not be a symlink",
            });
        }
        if !shard_metadata.is_dir() {
            return Err(StorageError::InvalidPath {
                path: shard,
                reason: "snapshot shard is not a directory",
            });
        }
        // Shards hold immutable project content, so they are owner-only even
        // when they already existed with a looser mode.
        restrict_to_owner(&shard, 0o700)?;

        let temp_path = shard.join(format!(
            ".tmp-{}-{}-{}",
            hash.short(16),
            std::process::id(),
            self.temp_counter.fetch_add(1, Ordering::Relaxed)
        ));
        let mut guard = TempFileGuard::new(&temp_path);

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp_path)
            .map_err(|source| StorageError::io("create temporary snapshot file", source))?;

        write(&mut file).map_err(|source| StorageError::io("write snapshot blob", source))?;
        file.flush()
            .map_err(|source| StorageError::io("flush snapshot blob", source))?;
        file.sync_all()
            .map_err(|source| StorageError::io("sync snapshot blob", source))?;
        drop(file);

        let written_size = fs::metadata(&temp_path)
            .map_err(|source| StorageError::io("inspect temporary snapshot", source))?
            .len();
        if written_size != expected_size {
            return Err(StorageError::Corrupted {
                message: format!(
                    "snapshot {} expected {expected_size} bytes but wrote {written_size}",
                    hash.short(12)
                ),
            });
        }

        let written_hash = ContentHash::from_reader(
            File::open(&temp_path)
                .map_err(|source| StorageError::io("reopen temporary snapshot", source))?,
        )?;
        if written_hash != *hash {
            return Err(StorageError::Corrupted {
                message: format!(
                    "snapshot {} changed while it was being captured",
                    hash.short(12)
                ),
            });
        }

        // Blobs are immutable and shared between snapshots.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&temp_path, fs::Permissions::from_mode(0o444))
                .map_err(|source| StorageError::io("make snapshot blob read-only", source))?;
        }

        match fs::rename(&temp_path, self.blob_path(hash)) {
            Ok(()) => {
                guard.persist();
                sync_directory(&shard);
                Ok(true)
            }
            Err(source) => {
                // Another process may have created the blob first; that is a
                // successful deduplication, not a failure.
                if self.existing_size(hash)?.is_some() {
                    Ok(false)
                } else {
                    Err(StorageError::io("publish snapshot blob", source))
                }
            }
        }
    }
}

impl SnapshotStore for FileSnapshotStore {
    fn store_bytes(&self, content: &[u8]) -> CoreResult<StoredSnapshot> {
        self.store_bytes_impl(content).map_err(CoreError::from)
    }

    fn store_file(&self, root: &Path, path: &Path) -> CoreResult<StoredSnapshot> {
        self.store_file_impl(root, path).map_err(CoreError::from)
    }

    fn contains(&self, hash: &ContentHash) -> CoreResult<bool> {
        self.contains_impl(hash).map_err(CoreError::from)
    }

    fn read(&self, hash: &ContentHash) -> CoreResult<Vec<u8>> {
        self.read_impl(hash).map_err(CoreError::from)
    }
}

fn size_mismatch(hash: &ContentHash, stored: u64, expected: u64) -> StorageError {
    StorageError::Corrupted {
        message: format!(
            "snapshot {} holds {stored} bytes but {expected} bytes were expected",
            hash.short(12)
        ),
    }
}

/// Resolves the canonical project root and verifies that it is a directory.
fn canonical_project_root(root: &Path) -> StorageResult<PathBuf> {
    let canonical = fs::canonicalize(root).map_err(|source| match source.kind() {
        io::ErrorKind::NotFound => StorageError::NotFound {
            entity: "project root",
            id: root.display().to_string(),
        },
        _ => StorageError::io("resolve project root", source),
    })?;

    let metadata = fs::metadata(&canonical)
        .map_err(|source| StorageError::io("inspect project root", source))?;
    if !metadata.is_dir() {
        return Err(StorageError::InvalidPath {
            path: root.to_path_buf(),
            reason: "project root is not a directory",
        });
    }

    Ok(canonical)
}

/// Resolves a tracked file inside `canonical_root`, rejecting symlinks.
///
/// Every component is inspected without following links. A symlinked ancestor
/// directory inside the project would otherwise let an operation snapshot (and
/// later restore) content from outside the project. The canonical location is
/// checked once more so that a component swapped between the walk and the read
/// cannot escape either.
fn resolve_tracked_file(
    canonical_root: &Path,
    relative: &Path,
    display_path: &Path,
) -> StorageResult<PathBuf> {
    let mut current = canonical_root.to_path_buf();
    let components: Vec<&OsStr> = relative.iter().collect();
    let component_count = components.len();

    for (index, component) in components.into_iter().enumerate() {
        current.push(component);
        let is_last = index + 1 == component_count;

        let metadata = fs::symlink_metadata(&current).map_err(|source| match source.kind() {
            io::ErrorKind::NotFound => StorageError::NotFound {
                entity: "file",
                id: display_path.display().to_string(),
            },
            _ => StorageError::io("inspect path before snapshot", source),
        })?;

        if metadata.file_type().is_symlink() {
            return Err(StorageError::Unsupported {
                message: format!("symlinks cannot be snapshotted: {}", display_path.display()),
            });
        }

        if is_last {
            if !metadata.is_file() {
                return Err(StorageError::Unsupported {
                    message: format!(
                        "only regular files can be snapshotted: {}",
                        display_path.display()
                    ),
                });
            }
        } else if !metadata.is_dir() {
            return Err(StorageError::Unsupported {
                message: format!(
                    "path component is not a directory: {}",
                    display_path.display()
                ),
            });
        }
    }

    let canonical_file = fs::canonicalize(&current)
        .map_err(|source| StorageError::io("resolve file for snapshot", source))?;
    if !canonical_file.starts_with(canonical_root) {
        return Err(StorageError::InvalidPath {
            path: display_path.to_path_buf(),
            reason: "resolved file escapes the project root",
        });
    }

    Ok(canonical_file)
}

/// Best-effort directory fsync so that a completed rename survives a crash.
fn sync_directory(path: &Path) {
    #[cfg(unix)]
    if let Ok(directory) = File::open(path) {
        let _ = directory.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Removes the temporary file unless the write was published successfully.
struct TempFileGuard<'a> {
    path: &'a Path,
    persisted: bool,
}

impl<'a> TempFileGuard<'a> {
    fn new(path: &'a Path) -> Self {
        Self {
            path,
            persisted: false,
        }
    }

    fn persist(&mut self) {
        self.persisted = true;
    }
}

impl Drop for TempFileGuard<'_> {
    fn drop(&mut self) {
        if !self.persisted {
            let _ = fs::remove_file(self.path);
        }
    }
}

/// Snapshot store that keeps blob metadata in the SQLite database.
///
/// The filesystem remains the source of truth for content; the `snapshots`
/// table records which hashes this installation has seen, which makes garbage
/// collection and integrity audits possible in later phases.
pub struct SqliteSnapshotStore {
    database: Database,
    blobs: FileSnapshotStore,
}

impl SqliteSnapshotStore {
    /// Combines a database handle with a blob store.
    pub fn new(database: Database, blobs: FileSnapshotStore) -> Self {
        Self { database, blobs }
    }

    /// Returns the recorded metadata for a hash.
    pub fn metadata(&self, hash: &ContentHash) -> StorageResult<Option<SnapshotMetadata>> {
        self.database.with_connection(|connection| {
            let row = connection
                .query_row(
                    "SELECT hash, size, created_at FROM snapshots WHERE hash = ?1",
                    [hash.as_str()],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                        ))
                    },
                )
                .optional()?;

            let Some((stored_hash, size, created_at)) = row else {
                return Ok(None);
            };

            let stored_hash =
                ContentHash::parse(&stored_hash).map_err(|error| StorageError::Corrupted {
                    message: format!("stored snapshot hash is invalid: {error}"),
                })?;
            let size = u64::try_from(size).map_err(|_| StorageError::Corrupted {
                message: format!("stored snapshot size is negative: {size}"),
            })?;
            let created_at =
                Timestamp::from_millis(created_at).map_err(|error| StorageError::Corrupted {
                    message: format!("stored snapshot created_at is invalid: {error}"),
                })?;

            Ok(Some(SnapshotMetadata::new(stored_hash, size, created_at)))
        })
    }

    /// Reads a stored blob through the underlying file store.
    ///
    /// See [`FileSnapshotStore::read_bytes_limited`] for the size contract.
    pub fn read_bytes_limited(
        &self,
        hash: &ContentHash,
        max_bytes: usize,
    ) -> StorageResult<Option<Vec<u8>>> {
        self.blobs.read_bytes_limited(hash, max_bytes)
    }

    /// Number of distinct snapshots recorded in the database.
    pub fn snapshot_count(&self) -> StorageResult<u64> {
        self.database.with_connection(|connection| {
            let count: i64 =
                connection.query_row("SELECT COUNT(*) FROM snapshots", [], |row| row.get(0))?;
            u64::try_from(count).map_err(|_| StorageError::Corrupted {
                message: format!("stored snapshot count is negative: {count}"),
            })
        })
    }

    fn record(&self, snapshot: &StoredSnapshot) -> StorageResult<()> {
        let size = i64::try_from(snapshot.size).map_err(|_| StorageError::Unsupported {
            message: format!("snapshot is too large to index: {} bytes", snapshot.size),
        })?;

        self.database.with_connection(|connection| {
            connection.execute(
                "INSERT INTO snapshots (hash, size, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (hash) DO NOTHING",
                params![snapshot.hash.as_str(), size, Timestamp::now().as_millis()],
            )?;
            Ok(())
        })
    }
}

impl SnapshotStore for SqliteSnapshotStore {
    fn store_bytes(&self, content: &[u8]) -> CoreResult<StoredSnapshot> {
        let snapshot = self.blobs.store_bytes(content)?;
        self.record(&snapshot)?;
        Ok(snapshot)
    }

    fn store_file(&self, root: &Path, path: &Path) -> CoreResult<StoredSnapshot> {
        let snapshot = self.blobs.store_file(root, path)?;
        self.record(&snapshot)?;
        Ok(snapshot)
    }

    fn contains(&self, hash: &ContentHash) -> CoreResult<bool> {
        self.blobs.contains(hash)
    }

    fn read(&self, hash: &ContentHash) -> CoreResult<Vec<u8>> {
        self.blobs.read(hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob_store() -> (tempfile::TempDir, FileSnapshotStore) {
        let temp = tempfile::tempdir().expect("temp dir");
        let store = FileSnapshotStore::open(temp.path().join("snapshots")).expect("opens store");
        (temp, store)
    }

    fn stored_files(store: &FileSnapshotStore) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for shard in fs::read_dir(store.blobs_dir()).expect("read blobs dir") {
            let shard = shard.expect("shard entry").path();
            if shard.is_dir() {
                for blob in fs::read_dir(&shard).expect("read shard") {
                    files.push(blob.expect("blob entry").path());
                }
            }
        }
        files
    }

    #[test]
    fn storing_same_bytes_twice_deduplicates() {
        let (_temp, store) = blob_store();

        let first = store.store_bytes(b"hello world").expect("stores");
        let second = store.store_bytes(b"hello world").expect("stores again");

        assert_eq!(first.hash, second.hash);
        assert!(!first.existed);
        assert!(second.existed);
        assert_eq!(first.size, 11);
        assert_eq!(stored_files(&store).len(), 1);
        assert_eq!(store.read(&first.hash).expect("reads"), b"hello world");
    }

    #[test]
    fn write_leaves_no_temporary_files_behind() {
        let (_temp, store) = blob_store();
        store.store_bytes(b"payload").expect("stores");

        for file in stored_files(&store) {
            let name = file.file_name().unwrap().to_string_lossy();
            assert!(!name.starts_with(".tmp-"), "leftover temp file {name}");
        }
    }

    #[test]
    fn read_reports_missing_snapshots() {
        let (_temp, store) = blob_store();
        let hash = ContentHash::from_bytes(b"never stored");
        let error = store.read(&hash).expect_err("missing snapshot");
        assert!(error.is_not_found());
    }

    #[test]
    fn read_verifies_content_integrity() {
        let (_temp, store) = blob_store();
        let stored = store.store_bytes(b"original").expect("stores");

        let blob = stored_files(&store).pop().expect("blob exists");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&blob, fs::Permissions::from_mode(0o644)).expect("writable");
        }
        fs::write(&blob, b"tampered").expect("tamper");

        let error = store.read(&stored.hash).expect_err("hash mismatch");
        assert!(error.to_string().contains("does not match"));
    }

    #[test]
    fn store_file_round_trips_content() {
        let (temp, store) = blob_store();
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("project root");
        fs::write(root.join("file.txt"), b"file content").expect("write file");

        let stored = store
            .store_file(&root, Path::new("file.txt"))
            .expect("stores file");
        assert_eq!(stored.hash, ContentHash::from_bytes(b"file content"));
        assert_eq!(store.read(&stored.hash).expect("reads"), b"file content");
    }

    #[test]
    fn store_file_rejects_symlinks_and_directories() {
        let (temp, store) = blob_store();
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("project root");
        fs::write(root.join("target.txt"), b"target").expect("write target");

        #[cfg(unix)]
        {
            let link = root.join("link.txt");
            std::os::unix::fs::symlink(root.join("target.txt"), &link).expect("create symlink");
            let error = store
                .store_file(&root, Path::new("link.txt"))
                .expect_err("symlink rejected");
            assert!(error.to_string().contains("symlinks"));
        }

        let error = store
            .store_file(&root, Path::new("."))
            .expect_err("directory path rejected");
        assert!(matches!(error, CoreError::InvalidInput { .. }));

        let error = store
            .store_file(&root, Path::new("missing/nested.txt"))
            .expect_err("missing nested file rejected");
        assert!(error.is_not_found());
    }

    #[cfg(unix)]
    #[test]
    fn store_file_rejects_symlinked_ancestor_directories() {
        let (temp, store) = blob_store();
        let root = temp.path().join("project");
        let outside = temp.path().join("outside");
        fs::create_dir(&root).expect("project root");
        fs::create_dir(root.join("real")).expect("real dir");
        fs::create_dir(&outside).expect("outside dir");
        fs::write(root.join("real/file.txt"), b"inside").expect("write inside");
        fs::write(outside.join("secret.txt"), b"secret").expect("write secret");

        // A link pointing outside the project could leak unrelated content.
        std::os::unix::fs::symlink(&outside, root.join("escape")).expect("outside symlink");
        let error = store
            .store_file(&root, Path::new("escape/secret.txt"))
            .expect_err("escaping symlink rejected");
        assert!(error.to_string().contains("symlinks"));

        // A link pointing inside the project is still rejected: restore must not
        // depend on link resolution at all.
        std::os::unix::fs::symlink(root.join("real"), root.join("alias")).expect("inside symlink");
        let error = store
            .store_file(&root, Path::new("alias/file.txt"))
            .expect_err("inside symlink rejected");
        assert!(error.to_string().contains("symlinks"));
    }

    #[test]
    fn store_file_rejects_paths_escaping_the_project_root() {
        let (temp, store) = blob_store();
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("project root");
        fs::write(temp.path().join("secret.txt"), b"secret").expect("write secret");

        let error = store
            .store_file(&root, Path::new("../secret.txt"))
            .expect_err("parent traversal rejected");
        assert!(matches!(error, CoreError::InvalidInput { .. }));

        let error = store
            .store_file(&root, temp.path().join("secret.txt").as_path())
            .expect_err("absolute path rejected");
        assert!(matches!(error, CoreError::InvalidInput { .. }));
    }

    #[test]
    fn store_file_reports_missing_files() {
        let (temp, store) = blob_store();
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("project root");

        let error = store
            .store_file(&root, Path::new("missing.txt"))
            .expect_err("missing file");
        assert!(error.is_not_found());

        let error = store
            .store_file(&temp.path().join("absent-root"), Path::new("file.txt"))
            .expect_err("missing project root");
        assert!(error.is_not_found());
    }

    #[cfg(unix)]
    #[test]
    fn read_rejects_a_symlinked_shard_directory() {
        let (temp, store) = blob_store();
        let stored = store.store_bytes(b"tamper target").expect("stores");
        let shard = temp
            .path()
            .join("snapshots")
            .join(&stored.hash.as_str()[..2]);
        let moved = temp.path().join("moved-shard");
        fs::rename(&shard, &moved).expect("move shard");

        // Replace the shard with a link that still resolves to real content.
        std::os::unix::fs::symlink(&moved, &shard).expect("symlink shard");

        let error = store
            .read(&stored.hash)
            .expect_err("symlinked shard rejected");
        assert!(error.to_string().contains("symlink"));
    }

    #[cfg(unix)]
    #[test]
    fn shard_directories_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let (_temp, store) = blob_store();
        store.store_bytes(b"private").expect("stores");

        let mode = fs::metadata(store.blobs_dir())
            .expect("blobs metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);

        let shard = stored_files(&store)
            .pop()
            .expect("blob")
            .parent()
            .unwrap()
            .to_path_buf();
        let mode = fs::metadata(shard)
            .expect("shard metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    /// Unix-only: the read-only bits it asserts do not exist on Windows.
    #[cfg(unix)]
    #[test]
    fn blobs_are_read_only_on_unix() {
        let (_temp, store) = blob_store();
        store.store_bytes(b"immutable").expect("stores");

        use std::os::unix::fs::PermissionsExt;
        let blob = stored_files(&store).pop().expect("blob");
        let mode = fs::metadata(blob).expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o444);
    }

    #[test]
    fn open_rejects_relative_and_symlinked_directories() {
        assert!(FileSnapshotStore::open("relative/snapshots").is_err());

        #[cfg(unix)]
        {
            let temp = tempfile::tempdir().expect("temp dir");
            let target = temp.path().join("target");
            fs::create_dir(&target).expect("target dir");
            let link = temp.path().join("link");
            std::os::unix::fs::symlink(&target, &link).expect("symlink");
            assert!(FileSnapshotStore::open(link).is_err());
        }
    }

    #[test]
    fn sqlite_store_records_metadata_once_per_hash() {
        let (temp, blobs) = blob_store();
        let database = Database::open_in_memory().expect("database");
        let store = SqliteSnapshotStore::new(database, blobs);

        let first = store.store_bytes(b"shared").expect("stores");
        let second = store.store_bytes(b"shared").expect("deduplicates");
        assert!(!first.existed);
        assert!(second.existed);

        assert_eq!(store.snapshot_count().expect("count"), 1);
        let metadata = store
            .metadata(&first.hash)
            .expect("metadata query")
            .expect("metadata present");
        assert_eq!(metadata.hash, first.hash);
        assert_eq!(metadata.size, 6);

        assert!(store
            .metadata(&ContentHash::from_bytes(b"absent"))
            .expect("metadata query")
            .is_none());

        let file = temp.path().join("indexed.txt");
        fs::write(&file, b"indexed").expect("write");
        assert_eq!(
            store
                .store_file(temp.path(), Path::new("indexed.txt"))
                .expect("stores file")
                .size,
            7
        );
        assert_eq!(store.snapshot_count().expect("count"), 2);
    }
}
