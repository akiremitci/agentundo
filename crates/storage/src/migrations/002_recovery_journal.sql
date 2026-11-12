-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 002_recovery_journal.sql
-- Author: Ahmet Kiremitci
-- Description: Migration 002 — recovery journal and session/operation metadata extensions
--            for Phase 2 (selective undo/redo, conflict detection, crash recovery)

-- Extend sessions table with agent name and external reference (for agent-level undo)
ALTER TABLE sessions ADD COLUMN agent_name TEXT;
ALTER TABLE sessions ADD COLUMN external_ref TEXT;

-- Extend operations table with source (agent|user|cli) and instruction (user command)
ALTER TABLE operations ADD COLUMN source TEXT NOT NULL DEFAULT 'cli';
ALTER TABLE operations ADD COLUMN instruction TEXT;

-- recovery_operations journal table: tracks each undo/redo operation
-- for crash recovery, idempotency, and conflict detection
CREATE TABLE recovery_operations (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id          INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    kind                TEXT    NOT NULL CHECK (kind IN ('undo', 'redo')),
    scope_json          TEXT    NOT NULL,           -- JSON: { "agent": "...", "session": "...", "file": "..." }
    status              TEXT    NOT NULL DEFAULT 'planned'
                      CHECK (status IN ('planned', 'applying', 'applied', 'failed', 'rolled_back')),
    fingerprint         TEXT    NOT NULL,           -- SHA-256 of plan summary for change detection
    target_change_set_id INTEGER            REFERENCES change_sets (id) ON DELETE SET NULL,
    redo_of             INTEGER            REFERENCES recovery_operations (id) ON DELETE SET NULL,
    created_at          INTEGER NOT NULL,
    started_at          INTEGER,
    finished_at         INTEGER,
    error_message       TEXT
) STRICT;

-- recovery_file_actions journal table: tracks per-file actions within a recovery operation
-- for atomicity, conflict detection, and rollback
CREATE TABLE recovery_file_actions (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    recovery_operation_id INTEGER NOT NULL
                      REFERENCES recovery_operations (id) ON DELETE CASCADE,
    path                TEXT    NOT NULL,           -- project-relative path
    action              TEXT    NOT NULL CHECK (action IN ('restore', 'delete', 'rename')),
    expected_current_hash TEXT             REFERENCES snapshots (hash), -- hash expected before apply (nullable = absent)
    target_hash         TEXT             REFERENCES snapshots (hash), -- hash to restore to (nullable = delete)
    status              TEXT    NOT NULL DEFAULT 'pending'
                      CHECK (status IN ('pending', 'applied', 'skipped', 'conflict', 'failed')),
    conflict_reason     TEXT,                      -- description if status = 'conflict'
    applied_at          INTEGER,                   -- timestamp when action was applied
    UNIQUE (recovery_operation_id, path)
) STRICT;

-- Migration note:
-- - This migration is additive only (ALTER TABLE + CREATE TABLE)
-- - Existing data in projects/snapshots/change_sets/file_changes is preserved
-- - Sessions and operations get new columns with safe defaults
-- - Journal tables start empty; the recovery module populates them
-- - The STRICT keyword enforces row-level integrity (SQLite 3.38.0+)
