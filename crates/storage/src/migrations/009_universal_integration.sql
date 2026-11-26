-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 009_universal_integration.sql
-- Author: Ahmet Kiremitci
-- Description: Tool, instance, agent, execution segment and event identity tables

-- Every integration registers the tool it speaks for. The key is a stable slug
-- and is the only value the core matches on; the display name is presentation
-- and may change without breaking history.
CREATE TABLE tools (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    key          TEXT    NOT NULL UNIQUE,
    display_name TEXT    NOT NULL,
    created_at   INTEGER NOT NULL
) STRICT;

-- A tool can watch the same project from several processes or workspaces. The
-- instance row keeps those identities apart; it is scoped to a project because
-- the same IDE window opened on two projects is two instances.
CREATE TABLE tool_instances (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id   INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    tool_id      INTEGER NOT NULL REFERENCES tools (id) ON DELETE CASCADE,
    instance_key TEXT    NOT NULL,
    created_at   INTEGER NOT NULL,
    UNIQUE (project_id, tool_id, instance_key)
) STRICT;

CREATE INDEX tool_instances_project_id_idx ON tool_instances (project_id);
CREATE INDEX tool_instances_tool_id_idx ON tool_instances (tool_id);

-- The exact facts a tool adapter claims it can report and the mechanism behind
-- each one. The table is rewritten whenever the adapter registers its
-- descriptor, so a capability that is no longer supported disappears instead of
-- staying advertised. A missing row is "unsupported", never "unknown".
CREATE TABLE tool_capabilities (
    tool_id    INTEGER NOT NULL REFERENCES tools (id) ON DELETE CASCADE,
    capability TEXT    NOT NULL,
    mechanism  TEXT    NOT NULL,
    PRIMARY KEY (tool_id, capability)
) STRICT;

-- An agent belongs to one tool instance inside one project. `instance_key` is
-- the scope spelling used for uniqueness: it is the instance key when the
-- adapter reports one and an empty string when it does not, because SQLite
-- treats NULL values as distinct in a UNIQUE constraint.
--
-- `parent_agent_id` is a plain reference instead of a cascading foreign key so a
-- parent and its children can be cleaned up in any order. The repository checks
-- that both ends share the same project, tool and instance.
CREATE TABLE agents (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id       INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    tool_id          INTEGER NOT NULL REFERENCES tools (id) ON DELETE CASCADE,
    tool_instance_id INTEGER          REFERENCES tool_instances (id) ON DELETE CASCADE,
    instance_key     TEXT    NOT NULL DEFAULT '',
    name             TEXT    NOT NULL,
    kind             TEXT    NOT NULL
                     CHECK (kind IN ('orchestrator', 'main', 'subagent', 'unknown')),
    parent_agent_id  INTEGER          REFERENCES agents (id) ON DELETE SET NULL,
    created_at       INTEGER NOT NULL,
    UNIQUE (project_id, tool_id, instance_key, name)
) STRICT;

CREATE INDEX agents_tool_instance_id_idx ON agents (tool_instance_id);
CREATE INDEX agents_parent_agent_id_idx ON agents (parent_agent_id);

-- An execution segment is one uninterrupted run of one agent with one router,
-- provider and model. A model switch, a provider switch or an agent handover
-- closes the current segment and opens the next one, so earlier operations keep
-- describing the context that was actually in use when they were recorded.
CREATE TABLE execution_segments (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    agent_id   INTEGER NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    ordinal    INTEGER NOT NULL CHECK (ordinal >= 1),
    router     TEXT,
    provider   TEXT,
    model      TEXT,
    run_state  TEXT
               CHECK (run_state IS NULL OR run_state IN
                      ('working', 'waiting', 'testing', 'reviewing', 'completed', 'error')),
    started_at INTEGER NOT NULL,
    ended_at   INTEGER,
    UNIQUE (session_id, ordinal)
) STRICT;

CREATE INDEX execution_segments_session_id_idx ON execution_segments (session_id);
CREATE INDEX execution_segments_agent_id_idx ON execution_segments (agent_id);

-- Adapter session references are opaque to AgentUndo. A tool's `"1"` is only
-- unique together with the tool and its instance, so the local session is
-- resolved through this scoped mapping instead of being guessed from the number.
CREATE TABLE adapter_sessions (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id     INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    tool_id        INTEGER NOT NULL REFERENCES tools (id) ON DELETE CASCADE,
    instance_scope TEXT    NOT NULL DEFAULT '',
    session_ref    TEXT    NOT NULL,
    session_id     INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    created_at     INTEGER NOT NULL,
    UNIQUE (project_id, tool_id, instance_scope, session_ref)
) STRICT;

CREATE INDEX adapter_sessions_session_id_idx ON adapter_sessions (session_id);

-- Provider, model, agent and tool were recorded per operation before this
-- migration; the remaining attribution fields follow the same rule. Every column
-- is nullable and has no default: an absent value means "not reported" and is
-- shown as unknown, never derived from timing or from a process list.
ALTER TABLE operations ADD COLUMN tool_id INTEGER REFERENCES tools (id);
ALTER TABLE operations ADD COLUMN tool_instance_id INTEGER REFERENCES tool_instances (id);
ALTER TABLE operations ADD COLUMN agent_id INTEGER REFERENCES agents (id);
ALTER TABLE operations ADD COLUMN execution_segment_id INTEGER REFERENCES execution_segments (id);
ALTER TABLE operations ADD COLUMN router TEXT;
ALTER TABLE operations ADD COLUMN external_ref TEXT;
ALTER TABLE operations ADD COLUMN attribution_source TEXT;
ALTER TABLE operations ADD COLUMN attribution_confidence TEXT
    CHECK (attribution_confidence IS NULL OR attribution_confidence IN
           ('reported', 'declared', 'observed', 'unknown'));

CREATE INDEX operations_tool_id_idx ON operations (tool_id);
CREATE INDEX operations_agent_id_idx ON operations (agent_id);
CREATE INDEX operations_execution_segment_id_idx ON operations (execution_segment_id);

-- One row per delivered integration event that carried a deduplication key. The
-- unique index is the record of "this delivery was already handled": a retry
-- finds the row and returns the recorded change set instead of writing a second
-- one. `change_set_id` stays NULL only while the first delivery is still being
-- recorded, so a crash there is visible instead of silently duplicating.
CREATE TABLE integration_events (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id     INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    tool_id        INTEGER NOT NULL REFERENCES tools (id) ON DELETE CASCADE,
    instance_scope TEXT    NOT NULL DEFAULT '',
    dedup_key      TEXT    NOT NULL,
    change_set_id  INTEGER          REFERENCES change_sets (id) ON DELETE CASCADE,
    created_at     INTEGER NOT NULL,
    UNIQUE (project_id, tool_id, instance_scope, dedup_key)
) STRICT;

CREATE INDEX integration_events_change_set_id_idx ON integration_events (change_set_id);
