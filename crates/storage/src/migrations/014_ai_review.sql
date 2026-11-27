-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 014_ai_review.sql
-- Author: Ahmet Kiremitci
-- Description: AI provider configuration, review runs, findings and their audit trail

-- Provider configuration contains no secret. An API key is written to the
-- operating system keychain and referenced only by the provider row's id.
CREATE TABLE ai_providers (
    id            INTEGER PRIMARY KEY,
    kind          TEXT    NOT NULL,
    label         TEXT    NOT NULL,
    base_url      TEXT    NOT NULL,
    default_model TEXT,
    enabled       INTEGER NOT NULL DEFAULT 1,
    is_local      INTEGER NOT NULL DEFAULT 0,
    requires_key  INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    UNIQUE (kind, base_url)
) STRICT;

-- Models a provider is known to offer. `verified_free` is a user supplied
-- claim; the review screen asks for an explicit confirmation before a model
-- that is not verified free is used.
CREATE TABLE ai_provider_models (
    provider_id   INTEGER NOT NULL REFERENCES ai_providers (id) ON DELETE CASCADE,
    model         TEXT    NOT NULL,
    verified_free INTEGER NOT NULL DEFAULT 0,
    context_window INTEGER,
    PRIMARY KEY (provider_id, model)
) STRICT;

-- One review run. The scope and categories are stored as JSON so a future
-- scope kind does not need a schema change. A run is immutable once finished:
-- only `status`, timing, usage and error are written after creation, and a new
-- model means a new row.
CREATE TABLE ai_reviews (
    id               INTEGER PRIMARY KEY,
    project_id       INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    scope_json       TEXT    NOT NULL,
    categories_json  TEXT    NOT NULL,
    profile_id       TEXT,
    provider_id      INTEGER REFERENCES ai_providers (id) ON DELETE SET NULL,
    provider_label   TEXT    NOT NULL,
    model            TEXT    NOT NULL,
    requested_model  TEXT,
    actual_model     TEXT,
    status           TEXT    NOT NULL,
    started_at       INTEGER NOT NULL,
    ended_at         INTEGER,
    tokens_input     INTEGER NOT NULL DEFAULT 0,
    tokens_output    INTEGER NOT NULL DEFAULT 0,
    estimated_cost   REAL,
    error            TEXT,
    fingerprint      TEXT    NOT NULL,
    partial          INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX ai_reviews_project_idx ON ai_reviews (project_id, started_at DESC);

-- Exact change sets and file snapshots a review covered. The snapshot hashes
-- make stale detection possible without re-reading the working tree.
CREATE TABLE ai_review_files (
    review_id     INTEGER NOT NULL REFERENCES ai_reviews (id) ON DELETE CASCADE,
    change_set_id INTEGER NOT NULL,
    path          TEXT    NOT NULL,
    before_hash   TEXT,
    after_hash    TEXT,
    PRIMARY KEY (review_id, change_set_id, path)
) STRICT;

-- One finding. `reference_status` records whether the model's file path and
-- line range were verified against the reviewed diff; a finding is never
-- presented as a confirmed defect.
CREATE TABLE ai_review_findings (
    id               INTEGER PRIMARY KEY,
    review_id        INTEGER NOT NULL REFERENCES ai_reviews (id) ON DELETE CASCADE,
    finding_key      TEXT    NOT NULL,
    severity         TEXT    NOT NULL,
    category         TEXT    NOT NULL,
    title            TEXT    NOT NULL,
    description      TEXT    NOT NULL,
    path             TEXT,
    line_start       INTEGER,
    line_end         INTEGER,
    change_set_id    INTEGER,
    hunk_index       INTEGER,
    evidence         TEXT,
    explanation      TEXT,
    suggested_fix    TEXT,
    confidence       REAL,
    reference_status TEXT    NOT NULL,
    status           TEXT    NOT NULL DEFAULT 'open',
    review_model     TEXT    NOT NULL,
    created_at       INTEGER NOT NULL,
    UNIQUE (review_id, finding_key)
) STRICT;

CREATE INDEX ai_review_findings_review_idx ON ai_review_findings (review_id, severity);

-- Append-only audit trail of user driven finding status changes.
CREATE TABLE ai_finding_status_events (
    id         INTEGER PRIMARY KEY,
    finding_id INTEGER NOT NULL REFERENCES ai_review_findings (id) ON DELETE CASCADE,
    from_status TEXT   NOT NULL,
    to_status  TEXT    NOT NULL,
    note       TEXT,
    at         INTEGER NOT NULL
) STRICT;
