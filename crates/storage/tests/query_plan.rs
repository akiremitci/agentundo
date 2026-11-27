// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: query_plan.rs
// Author: Ahmet Kiremitci
// Description: EXPLAIN QUERY PLAN evidence for the hot read paths

//! Prints the query plan SQLite actually chooses.
//!
//! A latency number alone cannot tell a missing index from a bad plan. This
//! harness inserts a small but representative history and prints every plan, so
//! a "no such column" style guess is never used.
//!
//! ```text
//! cargo test -p agentundo-storage --test query_plan -- --ignored --nocapture
//! ```

use std::fs;

use agentundo_core::{ProjectRepository, Timestamp};
use agentundo_storage::{DataPaths, Storage};

fn insert(storage: &Storage, project: i64) {
    storage
        .database()
        .with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let now = Timestamp::now().as_millis();
            transaction.execute(
                "INSERT INTO sessions (id, project_id, started_at) VALUES (1, ?1, ?2)",
                rusqlite::params![project, now],
            )?;
            transaction.execute(
                "INSERT INTO snapshots (hash, size, created_at) VALUES ('h', 1, ?1)",
                rusqlite::params![now],
            )?;
            for id in 1..=20i64 {
                transaction.execute(
                    "INSERT INTO operations (id, session_id, kind, created_at) VALUES (?1, 1, 'agent', ?2)",
                    rusqlite::params![id, now + id],
                )?;
                transaction.execute(
                    "INSERT INTO change_sets (id, project_id, session_id, operation_id, created_at)
                     VALUES (?1, ?2, 1, ?1, ?3)",
                    rusqlite::params![id, project, now + id],
                )?;
                transaction.execute(
                    "INSERT INTO file_changes (change_set_id, path, change_kind, before_hash, after_hash, before_size, after_size)
                     VALUES (?1, ?2, 'modified', 'h', 'h', 1, 1)",
                    rusqlite::params![id, format!("src/f{id}.rs")],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
        .expect("insert");
}

fn explain(storage: &Storage, label: &str, sql: &str, params: &[&dyn rusqlite::ToSql]) {
    println!("PLAN {label}:");
    storage
        .database()
        .with_connection(|connection| {
            let mut statement = connection.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
            let rows = statement.query_map(params, |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (id, parent, detail) = row?;
                println!("  [{id}/{parent}] {detail}");
            }
            Ok(())
        })
        .expect("explain");
}

#[test]
#[ignore = "diagnostic harness; run explicitly"]
fn hot_read_paths_use_indexes_not_full_scans() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().join("project");
    fs::create_dir_all(&root).expect("root");
    let paths = DataPaths::from_root(temp.path().join("data")).expect("paths");
    let storage = Storage::open(paths).expect("storage");
    let project = storage.projects().register(&root, None).expect("register");
    insert(&storage, project.id.get());

    explain(
        &storage,
        "activity_page",
        "SELECT cs.id FROM change_sets cs
         JOIN sessions s ON s.id = cs.session_id
         JOIN operations o ON o.id = cs.operation_id
         WHERE cs.project_id = ?
         ORDER BY cs.created_at DESC, cs.id DESC
         LIMIT 50 OFFSET 0",
        &[&project.id.get()],
    );

    explain(
        &storage,
        "activity_file_filter",
        "SELECT cs.id FROM change_sets cs
         JOIN sessions s ON s.id = cs.session_id
         JOIN operations o ON o.id = cs.operation_id
         WHERE cs.project_id = ?
           AND EXISTS (SELECT 1 FROM file_changes fc WHERE fc.change_set_id = cs.id AND instr(fc.path, ?) > 0)
         ORDER BY cs.created_at DESC, cs.id DESC
         LIMIT 50",
        &[&project.id.get(), &"src/f"],
    );

    explain(
        &storage,
        "hierarchy_tool_level",
        "WITH attributed AS (
            SELECT cs.id AS change_set_id, cs.project_id, cs.session_id, cs.operation_id,
                   cs.created_at, COALESCE(a.tool_id, o.tool_id) AS tool_id
            FROM change_sets cs
            JOIN operations o ON o.id = cs.operation_id
            LEFT JOIN change_set_annotations a ON a.change_set_id = cs.id
            WHERE cs.project_id = ?
         )
         SELECT tool_id, COUNT(DISTINCT attributed.change_set_id), COUNT(fc.id)
         FROM attributed
         LEFT JOIN file_changes fc ON fc.change_set_id = attributed.change_set_id
         GROUP BY tool_id",
        &[&project.id.get()],
    );

    explain(
        &storage,
        "file_changes_by_change_set",
        "SELECT id FROM file_changes WHERE change_set_id = ?",
        &[&1i64],
    );

    // Index inventory after migration 016.
    storage
        .database()
        .with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT name, tbl_name FROM sqlite_master WHERE type='index' ORDER BY tbl_name, name",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (name, table) = row?;
                println!("INDEX {table}.{name}");
            }
            Ok(())
        })
        .expect("index inventory");
}
