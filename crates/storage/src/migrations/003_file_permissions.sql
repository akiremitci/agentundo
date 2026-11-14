-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 003_file_permissions.sql
-- Author: Ahmet Kiremitci
-- Description: Migration 003 — recorded Unix permission bits per file-change side

-- A file state used to carry only an executable flag, so a restore had to guess
-- the permission bits (0o755 for executables, 0o644 otherwise) and a recorded
-- 0o600 secret became world-readable. Both columns record the real bits now.
--
-- The columns are nullable on purpose: NULL means "permission bits were never
-- recorded (legacy data)". Rows written before this migration keep printing an
-- absent mode and must stay readable, so no NOT NULL and no CHECK constraint is
-- added here. Writers store the permission bits already masked to 0..=0o7777;
-- an out-of-range value is rejected by the repository on read, not by SQLite.
ALTER TABLE file_changes ADD COLUMN before_mode INTEGER;
ALTER TABLE file_changes ADD COLUMN after_mode INTEGER;

-- Migration note:
-- - This migration is additive only (two ALTER TABLE ADD COLUMN statements)
-- - Existing rows keep NULL modes and remain readable through the repository
-- - File type bits and platform-specific st_mode flags are never stored
