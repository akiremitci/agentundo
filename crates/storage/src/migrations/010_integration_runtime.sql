-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 010_integration_runtime.sql
-- Author: Ahmet Kiremitci
-- Description: Token usage, adapter status and explicit attribution annotations

-- Token usage reported by an integration for one execution segment. The values
-- are accumulated only from reports the tool actually made; a tool that cannot
-- report usage keeps zero and does not claim the capability.
ALTER TABLE execution_segments ADD COLUMN tokens_input INTEGER NOT NULL DEFAULT 0;
ALTER TABLE execution_segments ADD COLUMN tokens_output INTEGER NOT NULL DEFAULT 0;

-- Last known runtime state of one adapter inside one project. The row never
-- substitutes for a capability: it only records what the adapter reported, so a
-- stale or failed adapter is visible instead of looking connected forever.
CREATE TABLE adapter_status (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id     INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    tool_id        INTEGER NOT NULL REFERENCES tools (id) ON DELETE CASCADE,
    instance_scope TEXT    NOT NULL DEFAULT '',
    connected      INTEGER NOT NULL DEFAULT 0 CHECK (connected IN (0, 1)),
    last_event_at  INTEGER,
    last_error     TEXT,
    updated_at     INTEGER NOT NULL,
    UNIQUE (project_id, tool_id, instance_scope)
) STRICT;

CREATE INDEX adapter_status_project_id_idx ON adapter_status (project_id);

-- Adapters report paths, and the watcher may have recorded the same working
-- tree revision first. An annotation attaches trusted adapter metadata to that
-- already recorded change set without rewriting it: the original operation keeps
-- its attribution, and readers can show the additional, explicit link.
CREATE TABLE change_set_annotations (
    id                     INTEGER PRIMARY KEY AUTOINCREMENT,
    change_set_id          INTEGER NOT NULL UNIQUE
                           REFERENCES change_sets (id) ON DELETE CASCADE,
    tool_id                INTEGER NOT NULL REFERENCES tools (id) ON DELETE CASCADE,
    tool_instance_id       INTEGER          REFERENCES tool_instances (id) ON DELETE SET NULL,
    agent_id               INTEGER          REFERENCES agents (id) ON DELETE SET NULL,
    execution_segment_id   INTEGER          REFERENCES execution_segments (id)
                           ON DELETE SET NULL,
    router                 TEXT,
    provider               TEXT,
    model                  TEXT,
    external_ref           TEXT,
    attribution_source     TEXT,
    attribution_confidence TEXT
                           CHECK (attribution_confidence IS NULL OR attribution_confidence IN
                                  ('reported', 'declared', 'observed', 'unknown')),
    created_at             INTEGER NOT NULL
) STRICT;

CREATE INDEX change_set_annotations_agent_id_idx ON change_set_annotations (agent_id);
