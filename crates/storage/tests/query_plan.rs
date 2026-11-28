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

/// Prints the chosen plan and returns every detail line, so a test can assert on
/// the access path instead of trusting a printed log.
fn explain(
    storage: &Storage,
    label: &str,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Vec<String> {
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
            let mut details = Vec::new();
            for row in rows {
                let (id, parent, detail) = row?;
                println!("  [{id}/{parent}] {detail}");
                details.push(detail);
            }
            Ok(details)
        })
        .expect("explain")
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

    // Every tracking tree level reads the derived facts table. A plan that
    // falls back to a table scan of `change_set_facts` would silently return to
    // the pre-P3-16 cost at one million change sets, so the access path is
    // asserted, not just printed.
    let tool_plan = explain(
        &storage,
        "hierarchy_tool_level",
        "SELECT tool_id, COUNT(DISTINCT session_id), COUNT(DISTINCT segment_id),
                COUNT(DISTINCT operation_id), COUNT(*), SUM(file_count),
                SUM(insertions), SUM(deletions), SUM(missing_line_stats),
                MIN(created_at), MAX(created_at)
         FROM change_set_facts WHERE project_id = ? GROUP BY tool_id",
        &[&project.id.get()],
    );
    assert!(
        tool_plan
            .iter()
            .any(|detail| detail.contains("change_set_facts_tool_idx")),
        "the tool level must read the covering index: {tool_plan:?}"
    );
    assert!(
        !tool_plan
            .iter()
            .any(|detail| detail.starts_with("SCAN change_set_facts")),
        "the tool level must not scan the facts table: {tool_plan:?}"
    );

    let model_plan = explain(
        &storage,
        "hierarchy_model_level",
        "SELECT tool_id, agent_id, provider, model, router, MIN(tool_instance_id),
                COUNT(DISTINCT session_id), COUNT(DISTINCT segment_id),
                COUNT(DISTINCT operation_id), COUNT(*), SUM(file_count),
                SUM(insertions), SUM(deletions), SUM(missing_line_stats),
                MIN(created_at), MAX(created_at)
         FROM change_set_facts WHERE project_id = ?
         GROUP BY tool_id, agent_id, provider, model, router",
        &[&project.id.get()],
    );
    assert!(
        model_plan
            .iter()
            .any(|detail| detail.contains("change_set_facts_model_idx")),
        "the model level must read the covering index: {model_plan:?}"
    );

    let leaf_plan = explain(
        &storage,
        "hierarchy_change_set_leaves",
        "SELECT cs.id FROM change_sets cs
         JOIN change_set_facts f ON f.change_set_id = cs.id
         WHERE cs.project_id = ?
         ORDER BY cs.created_at DESC, cs.id DESC
         LIMIT 50 OFFSET 0",
        &[&project.id.get()],
    );
    assert!(
        leaf_plan
            .iter()
            .any(|detail| detail.contains("change_sets_project_created_idx")),
        "the leaf page must walk the ordered index: {leaf_plan:?}"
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
