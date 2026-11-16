-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 004_project_removal.sql
-- Author: Ahmet Kiremitci
-- Description: Migration 004 — soft project removal marker

-- Removing a project from the registry must never delete the user's folder,
-- their source files or their history. `sessions`, `change_sets` and
-- `recovery_operations` all reference `projects (id) ON DELETE CASCADE`, and
-- `projects.root_path` is UNIQUE, so a hard delete would silently destroy every
-- historical record and re-adding the same folder would create a second project
-- identity with no link to the first one.
--
-- Removal is therefore a soft delete: `removed_at` records when the user
-- unregistered a project. NULL means the project is active; a non-NULL value
-- (milliseconds since the Unix epoch, like every other timestamp) means it is
-- hidden from the registry listing and from root-path lookups while its rows
-- and all child records stay exactly where they are. Registering the same root
-- again clears this column, which reactivates the original row with its
-- original id and history.
ALTER TABLE projects ADD COLUMN removed_at INTEGER;

-- Migration note:
-- - This migration is additive only (one ALTER TABLE ADD COLUMN statement)
-- - Existing rows keep removed_at = NULL, so every project stays active
-- - No filesystem operation is implied or performed by this migration
