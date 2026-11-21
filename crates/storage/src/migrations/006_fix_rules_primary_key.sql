-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 006_fix_rules_primary_key.sql
-- Author: Ahmet Kiremitci
-- Description: Fix standards_rules primary key to allow shared rule IDs across profiles

-- SQLite doesn't support ALTER TABLE to change primary key, so we need to recreate the table
-- First, create a new table with the correct schema
CREATE TABLE IF NOT EXISTS standards_rules_new (
    id            TEXT    NOT NULL,
    profile_id    TEXT    NOT NULL REFERENCES standards_profiles(id) ON DELETE CASCADE,
    severity      TEXT    NOT NULL CHECK (severity IN ('error', 'warning')),
    enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    title         TEXT    NOT NULL,
    description   TEXT    NOT NULL,
    category      TEXT    NOT NULL,
    params        TEXT    NOT NULL DEFAULT 'null',
    rule_order    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (profile_id, id)
) STRICT;

-- Copy data from old table to new table
INSERT INTO standards_rules_new (id, profile_id, severity, enabled, title, description, category, params, rule_order)
SELECT id, profile_id, severity, enabled, title, description, category, params, rule_order
FROM standards_rules;

-- Drop old table and rename new table
DROP TABLE standards_rules;
ALTER TABLE standards_rules_new RENAME TO standards_rules;

-- Recreate the index
CREATE INDEX IF NOT EXISTS idx_standards_rules_profile
    ON standards_rules(profile_id);

-- Re-seed built-in rules for agentundo-default (will be idempotent due to composite PK)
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
