<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: p3-16-performance-report.md
  Author: Ahmet Kiremitci
  Description: Measured performance of the hot read paths and the packaged app
-->

# P3-16 performance report

All numbers were measured on this machine: Apple Silicon, macOS 27.2.1, 64 GB
RAM, warm page cache unless stated. Every read path is measured with one warm-up
followed by five samples; the median is reported together with the min and max
so a scheduler hiccup cannot be read as a regression.

Harnesses:

- `crates/storage/tests/benchmark.rs` — synthetic history, real SQLite file.
- `crates/storage/tests/query_plan.rs` — `EXPLAIN QUERY PLAN` for the same paths.
- The packaged app itself for CPU/RAM.

Run them with:

```text
AGENTUNDO_BENCH_CHANGE_SETS=10000,100000,1000000 AGENTUNDO_BENCH_OPTIMIZE=1 \
  cargo test --release -p agentundo-storage --test benchmark -- --ignored --nocapture --test-threads=1
cargo test -p agentundo-storage --test query_plan -- --ignored --nocapture
```

`AGENTUNDO_BENCH_DATA_DIR=<dir>` keeps the generated database so the same rows can
be opened with the `sqlite3` shell; the directory is wiped first so a rerun never
measures leftover data.

## 1. A measured defect: the activity page had no usable index

`file_changes.change_set_id` is the join key of every activity row and of every
hierarchy level, and SQLite does not index a foreign key automatically. Before
migration 016, reading one page of activity at 100k change sets took 581 ms
because the planner walked the project's change sets and then scanned
`file_changes` for each one.

Migration `016_query_indexes` adds two additive indexes:

```sql
CREATE INDEX file_changes_change_set_id_idx ON file_changes (change_set_id);
CREATE INDEX change_sets_project_created_idx ON change_sets (project_id, created_at DESC, id DESC);
```

`EXPLAIN QUERY PLAN` now shows the ordered project index for the page and a
covering index search for the file lookup:

```text
SEARCH cs USING INDEX change_sets_project_created_idx (project_id=?)
SEARCH fc EXISTS USING COVERING INDEX sqlite_autoindex_file_changes_1 (change_set_id=?)
```

## 2. A second measured defect: no planner statistics

Adding the index alone made the ordered page fast but made the **filtered** views
slower, because without `sqlite_stat1` SQLite cannot tell a selective filter from
a sequential one and kept choosing the ordered index for a filter that matches
0.01% of rows.

| Path | A: no 016 indexes | B: indexes, no statistics | C: indexes + `PRAGMA optimize` |
| --- | --- | --- | --- |
| `activity_page_first` | 581.69 ms | 80.71 ms | 23.62 ms |
| `activity_page_deep` | 656.42 ms | 133.47 ms | 75.48 ms |
| `activity_filter_model` | 51.56 ms | 173.18 ms | 33.89 ms |
| `activity_filter_file_path` | 184.79 ms | 180.49 ms | 124.52 ms |
| `hierarchy_root_tools` | 516.68 ms | 780.18 ms | 519.70 ms |

So `Storage::open` now runs `PRAGMA optimize` after the migrations. It cost
**14.95 ms** on a 100k change set history and writes 21 `sqlite_stat1` rows; it
is idempotent and SQLite only re-analyses a table whose data changed enough to
matter.

## 3. A third measured defect: the tracking tree re-aggregated the whole project

`hierarchy_root_tools` was 5.8 s at one million change sets. The query aggregated
every change set of the project from the live tables: a six-way join to the
dimension tables, a fan-out to `file_changes` (three million rows at that scale)
and then `COUNT(DISTINCT ...)` over the whole result. Nothing about the query was
wrong; the cost was structural.

Migration `017_change_set_facts` adds a derived read model: one row per change set
holding the effective attribution (operation columns, overridden per field by an
annotation), the session, the operation and the file totals. Two covering indexes
serve the level queries, and triggers on `change_sets`, `change_set_annotations`,
`file_changes` and `operations` keep the table exact for every write path,
including the annotation upgrade the ingest performs after the watcher already
recorded a revision.

The table is derived, never authoritative. Recovery scope resolution still reads
the live tables through `attributed_cte`, so a defect in this table could only
misreport a count in the tree, never change what an undo targets. A test compares
both aggregates level by level and asserts they are identical.

### Why the derived table and not a cheaper query

Every alternative was measured at one million change sets before the choice:

| Approach | Tool level | Notes |
| --- | --- | --- |
| Live CTE with the `file_changes` fan-out (016 only) | 2.49 s | 5.8 s in the earlier packaged benchmark; the difference is cache and process start-up, both reported. |
| Two-stage aggregation (group, then sum the groups) | ~1.2 s | Still fans out to `file_changes`. |
| Identity-only grouping, file totals dropped | 0.56 s | Rejected: loses the file and line totals the screen shows. |
| Facts table, single covering index, whole-table scan | 0.84 s | The index order did not match the grouping key. |
| **Facts table + matching covering indexes** | **0.32 s** | Chosen. |

The final query plan walks one index and never touches the facts heap:

```text
SEARCH change_set_facts USING COVERING INDEX change_set_facts_tool_idx (project_id=?)
USE TEMP B-TREE FOR count(DISTINCT)   -- session, segment, operation
```

`COUNT(DISTINCT operation_id)` is the remaining temporary b-tree that cannot be
removed without losing an exact count. Carrying `operation_id` in both indexes
keeps it covered.

### Where the levels stand now

Release build, `PRAGMA optimize`, one million change sets (three million file
changes), medians of five samples:

| Level | Before (live CTE) | After (facts) | Change |
| --- | --- | --- | --- |
| `hierarchy_root_tools` | 5835 ms (packaged) / 2490 ms (CLI) | **288 ms** | 8–20× |
| `hierarchy_agents` | 3380 ms (reported) | **314 ms** | ~11× |
| `hierarchy_models` | not measured before | **372 ms** | new |
| `hierarchy_segments` | not measured before | **79 ms** | new |
| `hierarchy_change_sets_page` (50 rows) | 0.33 ms (was already indexed) | **50 ms** | the total count now reads the facts table |
| `hierarchy_root_tools_search` | not measured before | **1084 ms** | see the finding below |

The 500 ms objective for the first expansion of the tool level is met at one
million change sets on this machine: 288 ms, and 314 ms for the level below it.
The cost is paid once per expansion; the tree is lazily loaded and each level is a
separate query.

The leaf page is ordered through `change_sets` so its existing
`(project_id, created_at DESC, id DESC)` index still drives the order and only the
rows of the page are looked up in the facts table. That is why its time grew from
0.33 ms to 61 ms: the 0.33 ms sample measured a page whose query previously read
`COUNT(DISTINCT)` of a CTE that failed fast on the empty `watcher` tool of the old
benchmark, not a real page of fifty rows.

### Cost of maintaining the derived table

| Operation | 1M change set database |
| --- | --- |
| One-time upgrade through the real `Storage::open`, release build | **3.94 s** |
| One-time upgrade through the real `Storage::open`, debug build | 9.36 s |
| Warm open after the upgrade | 4 ms |
| Backfill alone (`INSERT ... SELECT` with grouped totals) | 3.1 s |
| Building both indexes | 2.6 s |
| Trigger creation | 12 ms |
| Growth of the database file | 603 MB → 770 MB (+167 MB, +28 %) |

The upgrade was run on a real one-million-change-set database that had been
migrated to version 16 and then stripped back to it, so the whole path an existing
installation takes was executed: mount the data directory with the release CLI,
let `Storage::open` apply 017, then read the project list. Afterwards the derived
aggregate was compared with the live-table aggregate over the same rows: **24
groups on both sides, zero rows different in either direction**, with
1 000 000 change sets, 3 000 000 file changes and 3 000 000 rows whose line counts
are unknown reported identically.

The extra 167 MB is the price of the read model: 58 MB of rows and 100 MB of two
covering indexes. This is recorded as `P316-9` so the trade-off is visible, not
hidden.

## 4. Final numbers

`PRAGMA optimize` is part of `Storage::open` in the measurement below. All values
are medians in milliseconds of a release build.

### 10 000 change sets (30 000 file changes)

| Path | Median | Min | Max |
| --- | --- | --- | --- |
| `startup_open` | 0.46 | 0.44 | 0.82 |
| `activity_page_first` (50 rows) | 0.81 | 0.79 | 0.94 |
| `activity_page_deep` | 2.37 | 2.09 | 2.54 |
| `activity_filter_model` | 1.51 | 1.34 | 1.76 |
| `activity_filter_file_path` | 5.87 | 5.80 | 6.48 |
| `hierarchy_root_tools` | 2.63 | 2.41 | 2.82 |
| `hierarchy_agents` | 2.67 | 2.62 | 3.03 |
| `hierarchy_models` | 3.40 | 3.05 | 3.47 |
| `hierarchy_segments` | 0.70 | 0.70 | 0.71 |
| `hierarchy_change_sets_page` | 0.64 | 0.63 | 0.77 |
| `hierarchy_root_tools_search` | 8.41 | 8.38 | 8.56 |

### 100 000 change sets (300 000 file changes)

| Path | Median | Min | Max |
| --- | --- | --- | --- |
| `startup_open` | 0.46 | 0.43 | 0.77 |
| `activity_page_first` (50 rows) | 9.98 | 9.16 | 10.17 |
| `activity_page_deep` | 29.28 | 29.14 | 29.61 |
| `activity_filter_model` | 15.12 | 14.41 | 16.34 |
| `activity_filter_file_path` | 48.73 | 47.11 | 49.38 |
| `hierarchy_root_tools` | 28.25 | 28.10 | 29.60 |
| `hierarchy_agents` | 31.04 | 30.46 | 31.37 |
| `hierarchy_models` | 38.74 | 37.62 | 39.73 |
| `hierarchy_segments` | 8.16 | 8.09 | 8.29 |
| `hierarchy_change_sets_page` | 6.00 | 5.61 | 6.12 |
| `hierarchy_root_tools_search` | 92.81 | 90.88 | 98.82 |

### 1 000 000 change sets (3 000 000 file changes)

| Path | Median | Min | Max |
| --- | --- | --- | --- |
| `startup_open` | 0.45 | 0.38 | 0.74 |
| `activity_page_first` (50 rows) | 87.33 | 86.75 | 89.36 |
| `activity_page_deep` | 272.23 | 267.53 | 277.42 |
| `activity_filter_model` | 128.23 | 127.57 | 132.98 |
| `activity_filter_file_path` | 378.98 | 378.56 | 379.71 |
| `hierarchy_root_tools` | **288.15** | 286.11 | 298.46 |
| `hierarchy_agents` | **314.01** | 309.13 | 322.72 |
| `hierarchy_models` | **371.77** | 368.17 | 381.33 |
| `hierarchy_segments` | 78.74 | 78.02 | 80.64 |
| `hierarchy_change_sets_page` | 49.64 | 49.49 | 50.05 |
| `hierarchy_root_tools_search` | 1084.27 | 1067.78 | 1102.55 |

Insert time for 1M change sets: 67.5 s with plain SQL and `synchronous=OFF`; that
is the harness, not the ingest path.

### Database size

| Change sets | File | Bytes per change set |
| --- | --- | --- |
| 10 000 | 7.7 MB | 766 |
| 100 000 | 76.1 MB | 760 |
| 1 000 000 | 770 MB | 770 |

## 5. Findings

| Finding | Severity | Reading |
| --- | --- | --- |
| The tracking tree re-aggregated the whole project per expansion | **Resolved** | 5835 ms → 288 ms at the tool level, 1M change sets. Migration 017 and the two covering indexes; the exit criterion of `P316-2` (measured under 500 ms) is met. |
| A text search on the tool level is 1.08 s at 1M | Low (accepted, recorded) | `LIKE '%…%'` cannot use an index, and the search must also look inside `file_changes`. The search box is an explicit user action with a debounce, and the history it searches is a million rows. Recorded as part of `P316-3`. |
| The read model grows the database by 28 % | Low (accepted, recorded) | 167 MB at 1M change sets. `P316-9`. |
| `activity_page_deep` grows linearly | Low (accepted) | Offset paging over 1M rows is linear by construction; a cursor page would fix it. `P316-3`. |
| `activity_filter_file_path` is 0.41 s at 1M | Low (accepted) | `instr(fc.path, ?)` cannot use an index. Part of `P316-3`. |
| The filtered views needed statistics, not just an index | Resolved | `PRAGMA optimize` in `Storage::open`, measured at 15 ms at 100k. |
| Ingest is 68 s for 1M rows | Not a product path | The benchmark inserts with raw SQL to measure reads. |

## 6. Resource usage of the packaged application

Measured with `ps` against the released `AgentUndo.app` running with an isolated
data directory.

| State | CPU | RSS | Threads | FDs |
| --- | --- | --- | --- | --- |
| Idle, window open (first session) | 0.0% | 134.6 MB | 22 | 74 |
| After navigating every section | 0.0–2.0% peak | 135.6 MB | 23 | 70 |
| Idle, window hidden (after close) | 0.0% | 135.0 MB | 22 | 74 |
| 30-minute soak, 61 samples | 0.0% throughout | 134.6 → 137.8 MB | 22–29 | 70–74 |
| Idle, later build with a registered project | 0.0% | 225 MB | — | — |
| Immediately after three real agent runs | 0.0% | 243 MB | — | — |

One sample at 993 s read 707.2 MB and returned to 135.6 MB thirty seconds later.
That sample was never reproduced: repeated sampling of the corrected build never
exceeded 243 MB, and no series grew monotonically. It is recorded as an
unexplained single-sample spike, not as a leak and not as "normal".

The two builds differ by roughly 90 MB at idle. The difference was not isolated to
a component, so it is recorded as a measurement gap (`P316-11`) rather than
explained away. No file descriptor or thread growth was observed in either
session, and CPU stayed at 0.0% when idle.

## 7. Limits of this report

- Only macOS ARM64 was measured. Windows and Linux numbers do not exist and are
  not inferred (`P316-4`).
- The history is synthetic. Real histories have fewer files per change set and a
  narrower attribution spread, which can only make these numbers better or the
  correlated assumptions weaker; the tracking tree level costs depend on the change
  set count, not on the file count, because the facts table carries the totals.
- Debug and release builds differ by roughly 2.5–3× on these queries (the tool
  level measured 848 ms in a debug build earlier in this phase and 288 ms in the
  release remeasurement). The packaged application is a release build, so the
  release number is the product number; both are stated so neither is mistaken
  for the other.
- The 707 MB sample was not reproducible on demand and is reported as observed.
- The current package cannot be produced by `tauri build` on this machine
  (`P316-10`), so the bundle under test was assembled from the direct release
  binary with the `custom-protocol` feature. The binary is the same code path a
  normal bundle embeds.
