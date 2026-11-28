-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 017_change_set_facts.sql
-- Author: Ahmet Kiremitci
-- Description: Per-change-set read model for the tracking tree

-- The tracking tree aggregated every level from the live tables, which meant
-- joining six dimension tables and `file_changes` for every change set of the
-- project on every expansion. At one million change sets the tool level took
-- 5.8 s and the agent level 3.4 s. This migration adds a derived read model:
-- one row per change set with the effective attribution and the file totals
-- already resolved, so a level is one covering index scan.
--
-- The table is derived, never authoritative. Recovery scope resolution keeps
-- reading the live tables through `attributed_cte`, so a defect in this table
-- can only misreport a count in the tree, never change what an undo targets.
--
-- Effective attribution is the operation columns, overridden per field by an
-- annotation row. The triggers below apply exactly that rule for every write
-- path, including the annotation upgrade the integration ingest performs after
-- the watcher already recorded the revision.
CREATE TABLE change_set_facts (
    change_set_id      INTEGER PRIMARY KEY
                       REFERENCES change_sets (id) ON DELETE CASCADE,
    project_id         INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    tool_id            INTEGER,
    tool_instance_id   INTEGER,
    agent_id           INTEGER,
    segment_id         INTEGER,
    provider           TEXT,
    model              TEXT,
    router             TEXT,
    session_id         INTEGER NOT NULL,
    operation_id       INTEGER NOT NULL,
    created_at         INTEGER NOT NULL,
    file_count         INTEGER NOT NULL DEFAULT 0,
    insertions         INTEGER NOT NULL DEFAULT 0,
    deletions          INTEGER NOT NULL DEFAULT 0,
    missing_line_stats INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Backfill for databases that already carry history. The grouped subquery keeps
-- the cost linear instead of running one correlated count per change set.
INSERT INTO change_set_facts (
    change_set_id, project_id, tool_id, tool_instance_id, agent_id, segment_id,
    provider, model, router, session_id, operation_id, created_at,
    file_count, insertions, deletions, missing_line_stats)
SELECT cs.id,
       cs.project_id,
       COALESCE(a.tool_id, o.tool_id),
       COALESCE(a.tool_instance_id, o.tool_instance_id),
       COALESCE(a.agent_id, o.agent_id),
       COALESCE(a.execution_segment_id, o.execution_segment_id),
       COALESCE(a.provider, o.provider),
       COALESCE(a.model, o.model),
       COALESCE(a.router, o.router),
       cs.session_id,
       cs.operation_id,
       cs.created_at,
       COALESCE(f.file_count, 0),
       COALESCE(f.insertions, 0),
       COALESCE(f.deletions, 0),
       COALESCE(f.missing_line_stats, 0)
FROM change_sets cs
JOIN operations o ON o.id = cs.operation_id
LEFT JOIN change_set_annotations a ON a.change_set_id = cs.id
LEFT JOIN (
    SELECT change_set_id,
           COUNT(*) AS file_count,
           SUM(COALESCE(insertions, 0)) AS insertions,
           SUM(COALESCE(deletions, 0)) AS deletions,
           SUM(CASE WHEN insertions IS NULL THEN 1 ELSE 0 END) AS missing_line_stats
    FROM file_changes
    GROUP BY change_set_id
) f ON f.change_set_id = cs.id;

-- Tool and agent levels group by a prefix of this key; both are served by one
-- covering index, so no heap lookup is needed for the aggregates. The trailing
-- `operation_id` keeps `COUNT(DISTINCT operation_id)` covered as well; without
-- it every row of the level would need a table lookup.
CREATE INDEX IF NOT EXISTS change_set_facts_tool_idx
    ON change_set_facts (project_id, tool_id, tool_instance_id, agent_id, created_at,
                         session_id, segment_id, file_count, insertions, deletions,
                         missing_line_stats, operation_id);

-- Model and segment levels need the reported provider, model and router in the
-- grouping key, so those columns live in this index instead. The tool instance
-- is carried after the key because the model level reports one instance per
-- group and must not read the table for it. `operation_id` follows the key so
-- the distinct-operation count inserts into its temporary b-tree in sorted
-- order; measured at one million change sets this is 0.40 s instead of 0.53 s.
CREATE INDEX IF NOT EXISTS change_set_facts_model_idx
    ON change_set_facts (project_id, tool_id, agent_id, provider, model, router,
                         tool_instance_id, operation_id, segment_id, session_id,
                         created_at, file_count, insertions, deletions,
                         missing_line_stats);

-- A change set insert creates its facts row from the operation it belongs to.
-- `change_sets.operation_id` is a foreign key, so the operation row always
-- exists and this trigger can never leave a change set without facts.
CREATE TRIGGER IF NOT EXISTS change_set_facts_after_change_set_insert
AFTER INSERT ON change_sets
BEGIN
    INSERT INTO change_set_facts (
        change_set_id, project_id, tool_id, tool_instance_id, agent_id, segment_id,
        provider, model, router, session_id, operation_id, created_at)
    SELECT NEW.id,
           NEW.project_id,
           o.tool_id,
           o.tool_instance_id,
           o.agent_id,
           o.execution_segment_id,
           o.provider,
           o.model,
           o.router,
           NEW.session_id,
           NEW.operation_id,
           NEW.created_at
    FROM operations o
    WHERE o.id = NEW.operation_id;
END;

-- The explicit delete keeps the table correct even when a caller removes a
-- change set with foreign keys disabled.
CREATE TRIGGER IF NOT EXISTS change_set_facts_after_change_set_delete
AFTER DELETE ON change_sets
BEGIN
    DELETE FROM change_set_facts WHERE change_set_id = OLD.id;
END;

-- An annotation upgrades the effective attribution per field. The annotation's
-- tool id is mandatory, every other field falls back to the operation.
CREATE TRIGGER IF NOT EXISTS change_set_facts_after_annotation_insert
AFTER INSERT ON change_set_annotations
BEGIN
    UPDATE change_set_facts
       SET tool_id = NEW.tool_id,
           tool_instance_id = COALESCE(NEW.tool_instance_id,
               (SELECT o.tool_instance_id FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           agent_id = COALESCE(NEW.agent_id,
               (SELECT o.agent_id FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           segment_id = COALESCE(NEW.execution_segment_id,
               (SELECT o.execution_segment_id FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           provider = COALESCE(NEW.provider,
               (SELECT o.provider FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           model = COALESCE(NEW.model,
               (SELECT o.model FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           router = COALESCE(NEW.router,
               (SELECT o.router FROM operations o
                 WHERE o.id = change_set_facts.operation_id))
     WHERE change_set_id = NEW.change_set_id;
END;

CREATE TRIGGER IF NOT EXISTS change_set_facts_after_annotation_update
AFTER UPDATE ON change_set_annotations
BEGIN
    UPDATE change_set_facts
       SET tool_id = NEW.tool_id,
           tool_instance_id = COALESCE(NEW.tool_instance_id,
               (SELECT o.tool_instance_id FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           agent_id = COALESCE(NEW.agent_id,
               (SELECT o.agent_id FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           segment_id = COALESCE(NEW.execution_segment_id,
               (SELECT o.execution_segment_id FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           provider = COALESCE(NEW.provider,
               (SELECT o.provider FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           model = COALESCE(NEW.model,
               (SELECT o.model FROM operations o
                 WHERE o.id = change_set_facts.operation_id)),
           router = COALESCE(NEW.router,
               (SELECT o.router FROM operations o
                 WHERE o.id = change_set_facts.operation_id))
     WHERE change_set_id = NEW.change_set_id;
END;

CREATE TRIGGER IF NOT EXISTS change_set_facts_after_annotation_delete
AFTER DELETE ON change_set_annotations
BEGIN
    UPDATE change_set_facts
       SET tool_id = (SELECT o.tool_id FROM operations o
                       WHERE o.id = change_set_facts.operation_id),
           tool_instance_id = (SELECT o.tool_instance_id FROM operations o
                                WHERE o.id = change_set_facts.operation_id),
           agent_id = (SELECT o.agent_id FROM operations o
                        WHERE o.id = change_set_facts.operation_id),
           segment_id = (SELECT o.execution_segment_id FROM operations o
                          WHERE o.id = change_set_facts.operation_id),
           provider = (SELECT o.provider FROM operations o
                        WHERE o.id = change_set_facts.operation_id),
           model = (SELECT o.model FROM operations o
                     WHERE o.id = change_set_facts.operation_id),
           router = (SELECT o.router FROM operations o
                      WHERE o.id = change_set_facts.operation_id)
     WHERE change_set_id = OLD.change_set_id;
END;

-- Operations are written once, but a maintenance update must not leave the read
-- model stale. An annotation still wins per field.
CREATE TRIGGER IF NOT EXISTS change_set_facts_after_operation_update
AFTER UPDATE OF tool_id, tool_instance_id, agent_id, execution_segment_id,
                provider, model, router ON operations
BEGIN
    UPDATE change_set_facts
       SET tool_id = COALESCE((SELECT a.tool_id FROM change_set_annotations a
                                WHERE a.change_set_id = change_set_facts.change_set_id),
                              NEW.tool_id),
           tool_instance_id = COALESCE((SELECT a.tool_instance_id FROM change_set_annotations a
                                         WHERE a.change_set_id = change_set_facts.change_set_id),
                                       NEW.tool_instance_id),
           agent_id = COALESCE((SELECT a.agent_id FROM change_set_annotations a
                                 WHERE a.change_set_id = change_set_facts.change_set_id),
                               NEW.agent_id),
           segment_id = COALESCE((SELECT a.execution_segment_id FROM change_set_annotations a
                                   WHERE a.change_set_id = change_set_facts.change_set_id),
                                 NEW.execution_segment_id),
           provider = COALESCE((SELECT a.provider FROM change_set_annotations a
                                 WHERE a.change_set_id = change_set_facts.change_set_id),
                               NEW.provider),
           model = COALESCE((SELECT a.model FROM change_set_annotations a
                              WHERE a.change_set_id = change_set_facts.change_set_id),
                            NEW.model),
           router = COALESCE((SELECT a.router FROM change_set_annotations a
                               WHERE a.change_set_id = change_set_facts.change_set_id),
                             NEW.router)
     WHERE operation_id = NEW.id;
END;

-- File totals are the only part of a change set that arrives after the change
-- set row, so the file-change triggers keep the four totals exact.
CREATE TRIGGER IF NOT EXISTS change_set_facts_after_file_change_insert
AFTER INSERT ON file_changes
BEGIN
    UPDATE change_set_facts
       SET file_count = file_count + 1,
           insertions = insertions + COALESCE(NEW.insertions, 0),
           deletions = deletions + COALESCE(NEW.deletions, 0),
           missing_line_stats = missing_line_stats
                                + CASE WHEN NEW.insertions IS NULL THEN 1 ELSE 0 END
     WHERE change_set_id = NEW.change_set_id;
END;

CREATE TRIGGER IF NOT EXISTS change_set_facts_after_file_change_delete
AFTER DELETE ON file_changes
BEGIN
    UPDATE change_set_facts
       SET file_count = file_count - 1,
           insertions = insertions - COALESCE(OLD.insertions, 0),
           deletions = deletions - COALESCE(OLD.deletions, 0),
           missing_line_stats = missing_line_stats
                                - CASE WHEN OLD.insertions IS NULL THEN 1 ELSE 0 END
     WHERE change_set_id = OLD.change_set_id;
END;

-- One update trigger covers both a stats correction and a move between change
-- sets: the old row is removed from its group and the new row is added to its
-- group, which is a net no-op when the identifier did not change.
CREATE TRIGGER IF NOT EXISTS change_set_facts_after_file_change_update
AFTER UPDATE ON file_changes
BEGIN
    UPDATE change_set_facts
       SET file_count = file_count - 1,
           insertions = insertions - COALESCE(OLD.insertions, 0),
           deletions = deletions - COALESCE(OLD.deletions, 0),
           missing_line_stats = missing_line_stats
                                - CASE WHEN OLD.insertions IS NULL THEN 1 ELSE 0 END
     WHERE change_set_id = OLD.change_set_id;
    UPDATE change_set_facts
       SET file_count = file_count + 1,
           insertions = insertions + COALESCE(NEW.insertions, 0),
           deletions = deletions + COALESCE(NEW.deletions, 0),
           missing_line_stats = missing_line_stats
                                + CASE WHEN NEW.insertions IS NULL THEN 1 ELSE 0 END
     WHERE change_set_id = NEW.change_set_id;
END;
