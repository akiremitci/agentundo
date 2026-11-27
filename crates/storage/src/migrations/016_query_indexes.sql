-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 016_query_indexes.sql
-- Author: Ahmet Kiremitci
-- Description: Indexes for the hot read paths found by the P3-16 benchmarks

-- This migration is additive only: it creates indexes and rewrites no row.
--
-- SQLite does not index a foreign key automatically. `file_changes.change_set_id`
-- is the join key of every activity row and of every hierarchy level, so without
-- this index each read of a project builds a transient index over the whole
-- table. The measured effect at 100k change sets / 300k file changes is recorded
-- in docs/p3-16-performance-report.md.
CREATE INDEX IF NOT EXISTS file_changes_change_set_id_idx
    ON file_changes (change_set_id);

-- The activity history sorts by time inside one project and the hierarchy
-- orders the tool level by the newest change. A composite index lets both walk
-- the project's change sets in order instead of sorting them.
CREATE INDEX IF NOT EXISTS change_sets_project_created_idx
    ON change_sets (project_id, created_at DESC, id DESC);
