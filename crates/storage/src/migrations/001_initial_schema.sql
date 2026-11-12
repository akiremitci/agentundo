-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 001_initial_schema.sql
-- Author: Ahmet Kiremitci
-- Description: Phase 1 initial schema for projects, snapshots and change tracking

-- Projects registered by the user. root_path is the canonical absolute path,
-- which makes one directory map to exactly one project.
CREATE TABLE projects (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT    NOT NULL,
    root_path  TEXT    NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE INDEX projects_name_idx ON projects (name);

-- Content-addressed snapshot metadata. The bytes themselves live in the blob
-- directory; this table records when a hash was first seen and how large it is.
CREATE TABLE snapshots (
    hash       TEXT    PRIMARY KEY,
    size       INTEGER NOT NULL CHECK (size >= 0),
    created_at INTEGER NOT NULL
) STRICT;

-- Sessions group everything an agent does during one run. Phase 2 populates
-- these tables from the recovery module; the schema is fixed here so that the
-- foreign keys in change tracking are in place from the first migration.
CREATE TABLE sessions (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    started_at INTEGER NOT NULL,
    ended_at   INTEGER
) STRICT;

CREATE INDEX sessions_project_id_idx ON sessions (project_id);

CREATE TABLE operations (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    kind       TEXT    NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX operations_session_id_idx ON operations (session_id);

-- Before/after change sets produced by the change tracker. Session and
-- operation are mandatory: a ChangeSet always belongs to exactly one tracked
-- operation.
CREATE TABLE change_sets (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id   INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    session_id   INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    operation_id INTEGER NOT NULL REFERENCES operations (id) ON DELETE CASCADE,
    created_at   INTEGER NOT NULL
) STRICT;

CREATE INDEX change_sets_project_id_idx ON change_sets (project_id);
CREATE INDEX change_sets_session_id_idx ON change_sets (session_id);

-- One row per file in a change set. before_hash/after_hash reference snapshot
-- content, so a change never depends on the file still existing on disk.
-- Sizes and executable bits are recorded per side because a file that was
-- absent has no state on that side.
CREATE TABLE file_changes (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    change_set_id     INTEGER NOT NULL REFERENCES change_sets (id) ON DELETE CASCADE,
    path              TEXT    NOT NULL,
    change_kind       TEXT    NOT NULL,
    before_hash       TEXT             REFERENCES snapshots (hash),
    after_hash        TEXT             REFERENCES snapshots (hash),
    before_size       INTEGER,
    after_size        INTEGER,
    before_executable INTEGER NOT NULL DEFAULT 0 CHECK (before_executable IN (0, 1)),
    after_executable  INTEGER NOT NULL DEFAULT 0 CHECK (after_executable IN (0, 1)),
    -- A change set describes one operation, so a path may appear only once.
    UNIQUE (change_set_id, path),
    CHECK (before_size >= 0 AND after_size >= 0)
) STRICT;
