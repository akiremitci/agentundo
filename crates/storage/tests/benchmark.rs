// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: benchmark.rs
// Author: Ahmet Kiremitci
// Description: Large-data benchmarks for startup, activity, hierarchy and search

//! Measured performance on large synthetic histories.
//!
//! The data is inserted with plain SQL inside one transaction so the benchmark
//! measures the read paths, not the ingest path. That is deliberate: the ingest
//! path has its own tests, and this file exists to answer "how does the UI query
//! behave with 10k/100k/1M change sets".
//!
//! ```text
//! AGENTUNDO_BENCH_CHANGE_SETS=10000,100000 \
//!   cargo test -p agentundo-storage --test benchmark -- --ignored --nocapture --test-threads=1
//! ```

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use agentundo_core::activity::ActivityQuery;
use agentundo_core::{ProjectId, ProjectRepository};
use agentundo_storage::hierarchy::{HierarchyFilter, HierarchyLevel, HierarchyParent};
use agentundo_storage::{DataPaths, Storage};

/// Files recorded per change set.
const FILES_PER_CHANGE_SET: usize = 3;

fn scales() -> Vec<usize> {
    std::env::var("AGENTUNDO_BENCH_CHANGE_SETS")
        .ok()
        .map(|value| {
            value
                .split(',')
                .filter_map(|entry| entry.trim().parse::<usize>().ok())
                .collect()
        })
        .unwrap_or_else(|| vec![10_000])
}

fn insert_history(storage: &Storage, project: i64, change_sets: usize) {
    let database = storage.database();
    database
        .with_connection(|connection| {
            connection.execute_batch("PRAGMA synchronous = OFF; PRAGMA journal_mode = MEMORY;")?;
            let transaction = connection.unchecked_transaction()?;
            let now = 1_700_000_000_000_i64;
            let sessions = (change_sets / 100).max(1);
            for index in 0..sessions {
                transaction.execute(
                    "INSERT INTO sessions (id, project_id, started_at, agent_name) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![
                        index as i64 + 1,
                        project,
                        now + index as i64 * 60_000,
                        format!("agent-{}", index % 6),
                    ],
                )?;
            }
            transaction.execute(
                "INSERT INTO snapshots (hash, size, created_at) VALUES ('h', 1, ?1)",
                rusqlite::params![now],
            )?;
            let session_count = sessions as i64;
            for index in 0..change_sets {
                let id = index as i64 + 1;
                let session = (index as i64 % session_count) + 1;
                // Attribution columns are populated so the model/provider
                // filters below select real rows instead of matching nothing.
                transaction.execute(
                    "INSERT INTO operations (id, session_id, kind, created_at, model, provider, router)
                     VALUES (?1, ?2, 'agent', ?3, ?4, ?5, ?6)",
                    rusqlite::params![
                        id,
                        session,
                        now + id * 1_000,
                        format!("model-{}", index % 8),
                        format!("provider-{}", index % 4),
                        format!("router-{}", index % 3),
                    ],
                )?;
                transaction.execute(
                    "INSERT INTO change_sets (id, project_id, session_id, operation_id, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![id, project, session, id, now + id * 1_000],
                )?;
                for file in 0..FILES_PER_CHANGE_SET {
                    let path = format!("src/module{}/file{}.rs", index % 500, file);
                    transaction.execute(
                        "INSERT INTO file_changes (change_set_id, path, change_kind, before_hash, after_hash, before_size, after_size)
                         VALUES (?1, ?2, 'modified', 'h', 'h', 10, 12)",
                        rusqlite::params![id, path],
                    )?;
                }
            }
            transaction.commit()?;
            Ok(())
        })
        .expect("insert history");
}

fn timed<T>(label: &str, mut run: impl FnMut() -> T) -> T {
    // A single sample on a busy machine is not evidence. Every read path is
    // measured five times after one warm-up and the median is reported, so a
    // scheduler hiccup cannot be mistaken for a regression.
    let _ = run();
    let mut samples: Vec<Duration> = Vec::with_capacity(5);
    let mut value = None;
    for _ in 0..5 {
        let start = Instant::now();
        let produced = run();
        samples.push(start.elapsed());
        value = Some(produced);
    }
    samples.sort();
    println!(
        "BENCH {label}: median={:.2} ms min={:.2} ms max={:.2} ms",
        samples[2].as_secs_f64() * 1_000.0,
        samples[0].as_secs_f64() * 1_000.0,
        samples[4].as_secs_f64() * 1_000.0,
    );
    value.expect("at least one sample")
}

fn report(label: &str, elapsed: Duration) {
    println!("BENCH {label}: {:.2} ms", elapsed.as_secs_f64() * 1_000.0);
}

#[test]
#[ignore = "large synthetic history; run explicitly"]
fn large_history_read_paths_stay_bounded() {
    for change_sets in scales() {
        // `AGENTUNDO_BENCH_DATA_DIR` keeps the synthetic database on disk so the
        // same rows can be inspected with the sqlite3 shell after the run. The
        // directory is wiped first, so a rerun never measures leftover data.
        let keep_dir = std::env::var("AGENTUNDO_BENCH_DATA_DIR").ok();
        let temp = match &keep_dir {
            Some(dir) => {
                let dir = PathBuf::from(dir);
                let _ = fs::remove_dir_all(&dir);
                fs::create_dir_all(&dir).expect("bench data dir");
                tempfile::TempDir::new_in(dir).expect("temp dir")
            }
            None => tempfile::tempdir().expect("temp dir"),
        };
        let root = temp.path().join("project");
        fs::create_dir_all(&root).expect("project root");
        let data = temp.path().join("data");
        let paths = DataPaths::from_root(&data).expect("data paths");
        let storage = Storage::open(paths.clone()).expect("storage");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("register project");
        let project_id = project.id;

        println!(
            "BENCH dataset change_sets={change_sets} files={}",
            change_sets * FILES_PER_CHANGE_SET
        );
        let insert_start = Instant::now();
        insert_history(&storage, project_id.get(), change_sets);
        report("insert", insert_start.elapsed());
        if std::env::var("AGENTUNDO_BENCH_OPTIMIZE").is_ok() {
            let optimize_start = Instant::now();
            let analyzed = storage
                .database()
                .with_connection(|connection| {
                    connection.execute_batch("PRAGMA optimize;")?;
                    // The rows `PRAGMA optimize` decided to analyse, measured
                    // so the startup cost of the call is known.
                    let mut statement = connection.prepare("SELECT COUNT(*) FROM sqlite_stat1")?;
                    let count: i64 = statement.query_row([], |row| row.get(0))?;
                    Ok(count)
                })
                .expect("optimize");
            report("pragma_optimize", optimize_start.elapsed());
            println!("BENCH pragma_optimize stat1_rows={analyzed}");
            println!("BENCH mode=pragma_optimize");
        }
        if std::env::var("AGENTUNDO_BENCH_ANALYZE").is_ok() {
            storage
                .database()
                .with_connection(|connection| {
                    connection.execute_batch("ANALYZE;")?;
                    Ok(())
                })
                .expect("analyze");
            println!("BENCH mode=analyze");
        }
        if std::env::var("AGENTUNDO_BENCH_DROP_016").is_ok() {
            // A/B control: remove the P3-16 indexes so the same binary can
            // measure the plan before and after them.
            storage
                .database()
                .with_connection(|connection| {
                    connection.execute_batch(
                        "DROP INDEX IF EXISTS file_changes_change_set_id_idx;
                         DROP INDEX IF EXISTS change_sets_project_created_idx;",
                    )?;
                    Ok(())
                })
                .expect("drop indexes");
            println!("BENCH mode=without_016_indexes");
        }
        drop(storage);

        let reopened = timed("startup_open", || {
            Storage::open(paths.clone()).expect("reopen")
        });
        // A second open measures a warm migration check.
        timed("startup_open_warm", || {
            Storage::open(paths.clone()).expect("reopen warm");
        });

        // A zero limit would measure an empty page; the screen always sends one.
        let query = ActivityQuery {
            project_id: Some(project_id),
            limit: 50,
            ..ActivityQuery::default()
        };
        let page = timed("activity_page_first", || {
            reopened.changes().list_activity(&query).expect("activity")
        });
        println!(
            "BENCH activity_page_first rows={} total={}",
            page.entries().len(),
            page.total()
        );
        timed("activity_page_deep", || {
            let mut deep = query.clone();
            deep.offset = change_sets.saturating_sub(50) as u64;
            reopened.changes().list_activity(&deep).expect("deep page")
        });
        timed("activity_filter_model", || {
            let mut filtered = query.clone();
            filtered.model = Some("model-3".to_string());
            reopened.changes().list_activity(&filtered).expect("filter")
        });
        timed("activity_filter_file_path", || {
            let mut filtered = query.clone();
            filtered.file_path = Some(PathBuf::from("src/module42/file0.rs"));
            reopened.changes().list_activity(&filtered).expect("filter")
        });

        let hierarchy = reopened.hierarchy();
        let tools = timed("hierarchy_root_tools", || {
            hierarchy
                .children(
                    project_id,
                    &HierarchyParent::default(),
                    &HierarchyFilter::default(),
                    0,
                    50,
                )
                .expect("tools")
        });
        println!("BENCH hierarchy_root_tools nodes={}", tools.nodes.len());

        // The dataset records no tool, so the unknown group is the only tool
        // node and every deeper level is scoped through it. That is the worst
        // case the UI can hit: one group holding the whole history.
        let tool_key = tools
            .nodes
            .first()
            .and_then(|node| node.tool.clone())
            .unwrap_or_else(|| "unknown".to_string());
        let agents = timed("hierarchy_agents", || {
            hierarchy
                .children(
                    project_id,
                    &HierarchyParent {
                        level: Some(HierarchyLevel::Tools),
                        tool: Some(tool_key.clone()),
                        ..HierarchyParent::default()
                    },
                    &HierarchyFilter::default(),
                    0,
                    50,
                )
                .expect("agents")
        });
        println!("BENCH hierarchy_agents nodes={}", agents.nodes.len());
        let agent = agents.nodes.first().cloned();
        let agent_id = agent.as_ref().and_then(|node| node.agent_id);

        let models = timed("hierarchy_models", || {
            hierarchy
                .children(
                    project_id,
                    &HierarchyParent {
                        level: Some(HierarchyLevel::Agents),
                        tool: Some(tool_key.clone()),
                        agent_id,
                        ..HierarchyParent::default()
                    },
                    &HierarchyFilter::default(),
                    0,
                    50,
                )
                .expect("models")
        });
        println!("BENCH hierarchy_models nodes={}", models.nodes.len());
        let model = models.nodes.first().cloned();

        timed("hierarchy_segments", || {
            hierarchy
                .children(
                    project_id,
                    &HierarchyParent {
                        level: Some(HierarchyLevel::Models),
                        tool: Some(tool_key.clone()),
                        agent_id,
                        provider: model.as_ref().and_then(|node| node.provider.clone()),
                        model: model.as_ref().and_then(|node| node.model.clone()),
                        router: model.as_ref().and_then(|node| node.router.clone()),
                        ..HierarchyParent::default()
                    },
                    &HierarchyFilter::default(),
                    0,
                    50,
                )
                .expect("segments")
        });

        let leaves = timed("hierarchy_change_sets_page", || {
            hierarchy
                .children(
                    project_id,
                    &HierarchyParent {
                        level: Some(HierarchyLevel::Segments),
                        tool: Some(tool_key.clone()),
                        agent_id,
                        provider: model.as_ref().and_then(|node| node.provider.clone()),
                        model: model.as_ref().and_then(|node| node.model.clone()),
                        router: model.as_ref().and_then(|node| node.router.clone()),
                        segment_id: None,
                        ..HierarchyParent::default()
                    },
                    &HierarchyFilter::default(),
                    0,
                    50,
                )
                .expect("leaves")
        });
        println!(
            "BENCH hierarchy_change_sets_page nodes={} total={}",
            leaves.nodes.len(),
            leaves.total
        );
        timed("hierarchy_root_tools_search", || {
            hierarchy
                .children(
                    project_id,
                    &HierarchyParent::default(),
                    &HierarchyFilter {
                        search: Some("file1.rs".to_string()),
                        ..HierarchyFilter::default()
                    },
                    0,
                    50,
                )
                .expect("searched tools")
        });

        let settings: Vec<(String, String)> = reopened
            .database()
            .with_connection(|connection| {
                let mut settings = Vec::new();
                for (name, sql) in [
                    ("cache_size", "PRAGMA cache_size"),
                    ("mmap_size", "PRAGMA mmap_size"),
                    ("page_size", "PRAGMA page_size"),
                    ("journal_mode", "PRAGMA journal_mode"),
                ] {
                    let value: String = connection.query_row(sql, [], |row| {
                        let stored: rusqlite::types::Value = row.get(0)?;
                        Ok(format!("{stored:?}"))
                    })?;
                    settings.push((name.to_string(), value));
                }
                Ok(settings)
            })
            .expect("settings");
        println!("BENCH pragmas {settings:?}");
        println!("BENCH database_path {}", data.display());
        let size = fs::metadata(data.join("agentundo.sqlite3"))
            .map(|meta| meta.len())
            .unwrap_or(0);
        println!(
            "BENCH database_bytes={size} per_change_set_bytes={}",
            size / (change_sets.max(1) as u64)
        );
        let _: ProjectId = project_id;
        drop(reopened);
        if keep_dir.is_some() {
            // The caller asked for the rows: keep the directory for inspection.
            let kept = temp.keep();
            println!("BENCH kept {}", kept.display());
        }
    }
}
