-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 007_agent_model_tracking.sql
-- Author: Ahmet Kiremitci
-- Description: Agent, model and task tracking columns with their indexes

-- A sub-agent run is a session whose parent is the orchestrator or main session
-- that spawned it. The parent is recorded only when the caller states it: an
-- absent value stays NULL, it is never inferred. The column is a plain integer
-- rather than a foreign key because a self-referencing key would make deleting a
-- whole session tree depend on the deletion order, and the repository validates
-- the link on write instead.
ALTER TABLE sessions ADD COLUMN parent_session_id INTEGER;

-- Free-form task reference the session works on, for example a ticket key. It is
-- recorded verbatim and stays NULL when the caller does not supply one.
ALTER TABLE sessions ADD COLUMN task_ref TEXT;

CREATE INDEX sessions_parent_session_id_idx ON sessions (parent_session_id);

-- Provider and model are recorded per operation, not per session: an agent may
-- switch model mid-session, so the value must describe the moment the operation
-- was recorded. Both stay NULL when the caller does not state them; a NULL value
-- means "not recorded", never "unknown model guessed from the agent name".
ALTER TABLE operations ADD COLUMN provider TEXT;
ALTER TABLE operations ADD COLUMN model TEXT;

-- The "at most one change set per operation" rule lives in `migrations.rs`
-- instead of this file. A database that already carries duplicate change sets
-- cannot accept a unique index without losing rows, so the runner checks the
-- existing rows first and falls back to a plain index for such a database.
