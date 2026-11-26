-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 013_partial_recovery.sql
-- Author: Ahmet Kiremitci
-- Description: Persist hunk level selections of a partial undo or redo

-- A partial operation reverts or re-applies only some hunks of a change set.
-- The flag keeps the change set from being presented as fully undone, and the
-- second table records exactly which hunks were applied so a later redo can
-- target the same selection instead of guessing from the current content.
ALTER TABLE recovery_operations ADD COLUMN partial INTEGER NOT NULL DEFAULT 0;

CREATE TABLE recovery_hunk_selections (
    recovery_operation_id INTEGER NOT NULL
                      REFERENCES recovery_operations (id) ON DELETE CASCADE,
    path                TEXT    NOT NULL,
    hunk_index          INTEGER NOT NULL,
    PRIMARY KEY (recovery_operation_id, path, hunk_index)
) STRICT;
