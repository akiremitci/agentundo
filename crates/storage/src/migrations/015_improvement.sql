-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 015_improvement.sql
-- Author: Ahmet Kiremitci
-- Description: Code improvement sessions, proposals, applications and their audit trail

-- One improvement generation run. The scope, categories and related findings
-- are stored as JSON so a new scope kind does not need a schema change. A run
-- is a record: only lifecycle columns change while it is in flight.
CREATE TABLE improvement_sessions (
    id                 INTEGER PRIMARY KEY,
    project_id         INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    mode               TEXT    NOT NULL,
    scope_json         TEXT    NOT NULL,
    categories_json    TEXT    NOT NULL,
    custom_instruction TEXT,
    profile_id         TEXT,
    provider_label     TEXT    NOT NULL,
    model              TEXT    NOT NULL,
    actual_model       TEXT,
    status             TEXT    NOT NULL,
    started_at         INTEGER NOT NULL,
    ended_at           INTEGER,
    tokens_input       INTEGER NOT NULL DEFAULT 0,
    tokens_output      INTEGER NOT NULL DEFAULT 0,
    estimated_cost     REAL,
    error              TEXT,
    fingerprint        TEXT    NOT NULL,
    partial            INTEGER NOT NULL DEFAULT 0
) STRICT;

-- One structured improvement proposal. A proposal is a suggestion, never an
-- applied change: `status` is the user's decision and `validation_status`
-- records whether the patch could be anchored to the base content. A proposal
-- without a unique anchor is stored as `unsupported` and can never be applied.
CREATE TABLE improvement_proposals (
    id                  INTEGER PRIMARY KEY,
    session_id          INTEGER NOT NULL REFERENCES improvement_sessions (id) ON DELETE CASCADE,
    category            TEXT    NOT NULL,
    title               TEXT    NOT NULL,
    explanation         TEXT    NOT NULL,
    expected_improvement TEXT,
    risk_level          TEXT    NOT NULL,
    path                TEXT    NOT NULL,
    base_hash           TEXT    NOT NULL,
    proposed_hash       TEXT    NOT NULL,
    diff_text           TEXT    NOT NULL,
    hunks_json          TEXT    NOT NULL,
    validation_status   TEXT    NOT NULL,
    validation_error    TEXT,
    review_model        TEXT    NOT NULL,
    created_at          INTEGER NOT NULL,
    status              TEXT    NOT NULL DEFAULT 'open',
    UNIQUE (session_id, path, base_hash, proposed_hash)
) STRICT;

-- Audit of every proposal status change. Append-only: a row is never updated
-- or removed, so the decision trail survives later edits.
CREATE TABLE improvement_proposal_status_events (
    id          INTEGER PRIMARY KEY,
    proposal_id INTEGER NOT NULL REFERENCES improvement_proposals (id) ON DELETE CASCADE,
    previous    TEXT    NOT NULL,
    status      TEXT    NOT NULL,
    note        TEXT,
    at          INTEGER NOT NULL
) STRICT;

-- One improvement application attempt. `applying` is written before any file
-- is touched; a restart reconciles it from the on-disk hashes and never
-- guesses. `change_set_id` is filled once the change is recorded in the normal
-- history, which is what makes improvement undo/redo work through recovery.
CREATE TABLE improvement_applications (
    id            INTEGER PRIMARY KEY,
    project_id    INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    session_id    INTEGER NOT NULL REFERENCES improvement_sessions (id) ON DELETE CASCADE,
    status        TEXT    NOT NULL,
    fingerprint   TEXT    NOT NULL,
    change_set_id INTEGER,
    operation_id  INTEGER,
    started_at    INTEGER NOT NULL,
    applied_at    INTEGER,
    error         TEXT
) STRICT;

-- The exact files of one application, with the base and target hashes the
-- apply verified. These rows are the only evidence a restart has.
CREATE TABLE improvement_application_files (
    application_id INTEGER NOT NULL REFERENCES improvement_applications (id) ON DELETE CASCADE,
    path           TEXT    NOT NULL,
    base_hash      TEXT    NOT NULL,
    target_hash    TEXT    NOT NULL,
    proposal_ids_json TEXT NOT NULL,
    PRIMARY KEY (application_id, path)
) STRICT;

-- Relation between a proposal and the review findings it addresses. A finding
-- is never resolved automatically by an application.
CREATE TABLE improvement_finding_links (
    proposal_id INTEGER NOT NULL REFERENCES improvement_proposals (id) ON DELETE CASCADE,
    finding_id  INTEGER NOT NULL REFERENCES ai_review_findings (id) ON DELETE CASCADE,
    PRIMARY KEY (proposal_id, finding_id)
) STRICT;

CREATE INDEX improvement_proposals_session ON improvement_proposals (session_id);
CREATE INDEX improvement_applications_project ON improvement_applications (project_id, started_at);
CREATE INDEX improvement_finding_links_finding ON improvement_finding_links (finding_id);
