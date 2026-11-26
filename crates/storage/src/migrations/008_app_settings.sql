-- Copyright (c) 2026 Ahmet Kiremitci.
-- Licensed under the Apache License, Version 2.0.
--
-- File: 008_app_settings.sql
-- Author: Ahmet Kiremitci
-- Description: Durable key/value settings owned by the desktop shell

-- The desktop shell keeps a small, bounded set of preferences that must survive
-- a restart and must be readable while no window is open (monitor pause state,
-- the experimental file watcher switch and the auto-start preference). They are
-- stored in SQLite rather than in the webview's localStorage so that the Rust
-- side can read and write them with the window closed.
CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY NOT NULL,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
