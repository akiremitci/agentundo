-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 005_standards_profiles.sql
-- Author: Ahmet Kiremitci
-- Description: Standards profiles and rules tables

-- Profiles table: stores built-in and custom profiles
CREATE TABLE IF NOT EXISTS standards_profiles (
    id           TEXT    NOT NULL PRIMARY KEY,
    name         TEXT    NOT NULL,
    description  TEXT    NOT NULL,
    version      INTEGER NOT NULL,
    base_profile TEXT    REFERENCES standards_profiles(id) ON DELETE SET NULL,
    is_builtin   INTEGER NOT NULL DEFAULT 0 CHECK (is_builtin IN (0, 1)),
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
) STRICT;

-- Rules table: stores rules belonging to profiles
CREATE TABLE IF NOT EXISTS standards_rules (
    id            TEXT    NOT NULL PRIMARY KEY,
    profile_id    TEXT    NOT NULL REFERENCES standards_profiles(id) ON DELETE CASCADE,
    severity      TEXT    NOT NULL CHECK (severity IN ('error', 'warning')),
    enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    title         TEXT    NOT NULL,
    description   TEXT    NOT NULL,
    category      TEXT    NOT NULL,
    params        TEXT    NOT NULL DEFAULT 'null',
    rule_order    INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Project-profile assignments table
CREATE TABLE IF NOT EXISTS project_profiles (
    project_id   INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    profile_id   TEXT    NOT NULL REFERENCES standards_profiles(id) ON DELETE CASCADE,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (project_id)
) STRICT;

-- Index for efficient profile rule queries
CREATE INDEX IF NOT EXISTS idx_standards_rules_profile
    ON standards_rules(profile_id);

-- Idempotent seed of built-in profiles
-- AgentUndo Default profile
INSERT OR IGNORE INTO standards_profiles (id, name, description, version, base_profile, is_builtin, created_at, updated_at)
VALUES (
    'agentundo-default',
    'AgentUndo Default',
    'Default standards profile shipped with AgentUndo. Checks file headers, LICENSE, and README.',
    1,
    NULL,
    1,
    strftime('%s', 'now') * 1000,
    strftime('%s', 'now') * 1000
);

-- Neutral profile (no checks)
INSERT OR IGNORE INTO standards_profiles (id, name, description, version, base_profile, is_builtin, created_at, updated_at)
VALUES (
    'neutral',
    'Neutral (no checks)',
    'No standards checks. Use for projects that do not follow AgentUndo conventions.',
    1,
    NULL,
    1,
    strftime('%s', 'now') * 1000,
    strftime('%s', 'now') * 1000
);

-- Rules for agentundo-default profile
INSERT OR IGNORE INTO standards_rules (id, profile_id, severity, enabled, title, description, category, params, rule_order)
VALUES
    ('AU-HDR-001', 'agentundo-default', 'error', 1,
     'Missing source header',
     'Every supported source or documentation file starts with the standards header block: Copyright, license notice, File, Author and Description.',
     'file-header', 'null', 1),
    ('AU-HDR-002', 'agentundo-default', 'warning', 1,
     'Header names another file',
     'The File field of the header block must name the file that carries it.',
     'file-header', 'null', 2),
    ('AU-REPO-001', 'agentundo-default', 'error', 1,
     'Missing LICENSE',
     'The project root contains a LICENSE file.',
     'repository', 'null', 3),
    ('AU-REPO-002', 'agentundo-default', 'warning', 1,
     'Missing README',
     'The project root contains a README.md.',
     'repository', 'null', 4);
