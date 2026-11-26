-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 011_adapter_cursors.sql
-- Author: Ahmet Kiremitci
-- Description: Durable per-project adapter read cursors

-- Each adapter keeps an incremental read position. Persisting it means a
-- restart resumes where it stopped instead of replaying logs: file offsets stay
-- valid, a session is not announced twice, and cumulative token totals are not
-- counted twice. The value is adapter-owned JSON; the storage layer never
-- interprets it.
CREATE TABLE adapter_cursors (
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    tool_id    INTEGER NOT NULL REFERENCES tools (id) ON DELETE CASCADE,
    cursor     TEXT    NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (project_id, tool_id)
) STRICT;
