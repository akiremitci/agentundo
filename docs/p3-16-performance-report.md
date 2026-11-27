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
AGENTUNDO_BENCH_CHANGE_SETS=10000,100000,1000000 \
  cargo test -p agentundo-storage --test benchmark -- --ignored --nocapture --test-threads=1
cargo test -p agentundo-storage --test query_plan -- --ignored --nocapture
```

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

## 3. Final numbers

`PRAGMA optimize` is part of `Storage::open` in the measurement below. All values
are medians in milliseconds.

### 10 000 change sets (30 000 file changes)

| Path | Median | Min | Max |
| --- | --- | --- | --- |
| `startup_open` | 0.64 | 0.63 | 0.87 |
| `startup_open_warm` | 0.64 | 0.64 | 0.64 |
| `activity_page_first` (50 rows) | 2.44 | 2.34 | 2.54 |
| `activity_page_deep` | 5.92 | 5.67 | 6.57 |
| `activity_filter_model` | 3.88 | 3.81 | 3.96 |
| `activity_filter_file_path` | 18.82 | 18.59 | 18.87 |
| `hierarchy_root_tools` | 45.38 | 44.49 | 45.94 |
| `hierarchy_change_sets_page` | 0.32 | 0.32 | 0.33 |

### 100 000 change sets (300 000 file changes)

| Path | Median | Min | Max |
| --- | --- | --- | --- |
| `startup_open` | 0.61 | 0.57 | 1.27 |
| `startup_open_warm` | 0.64 | 0.60 | 0.64 |
| `activity_page_first` (50 rows) | 25.61 | 24.75 | 26.35 |
| `activity_page_deep` | 78.89 | 78.62 | 79.56 |
| `activity_filter_model` | 35.74 | 35.66 | 36.44 |
| `activity_filter_file_path` | 130.47 | 126.95 | 133.05 |
| `hierarchy_root_tools` | 515.37 | 511.50 | 523.89 |
| `hierarchy_change_sets_page` | 0.33 | 0.33 | 0.35 |

### 1 000 000 change sets (3 000 000 file changes)

| Path | Median | Min | Max |
| --- | --- | --- | --- |
| `startup_open` | 0.64 | 0.60 | 0.99 |
| `startup_open_warm` | 0.81 | 0.64 | 1.59 |
| `activity_page_first` (50 rows) | 234.22 | 231.87 | 240.83 |
| `activity_page_deep` | 799.10 | 794.94 | 801.66 |
| `activity_filter_model` | 337.51 | 331.92 | 347.20 |
| `activity_filter_file_path` | 1111.83 | 1105.42 | 1139.98 |
| `hierarchy_root_tools` | 5835.25 | 5804.77 | 5935.88 |
| `hierarchy_change_sets_page` | 0.33 | 0.32 | 0.34 |

Insert time for 1M change sets: 68.1 s with plain SQL and `synchronous=OFF`;
that is the harness, not the ingest path.

### Database size

| Change sets | File | Bytes per change set |
| --- | --- | --- |
| 10 000 | 6.0 MB | 601 |
| 100 000 | 59.6 MB | 596 |
| 1 000 000 | 603 MB | 603 |

## 4. Findings

| Finding | Severity | Reading |
| --- | --- | --- |
| `hierarchy_root_tools` is 5.8 s at 1M change sets | **Medium (real defect)** | The tool level aggregates every change set of the project into one grouped page (`COUNT(DISTINCT ...)` over the whole project, then `GROUP BY` through a temp B-tree). At 100k it is 0.5 s, which is already at the edge of acceptable for a click. Recorded as `P316-2` with the concrete direction: pre-aggregate the level or bound it by a time window before rendering. |
| `activity_page_deep` grows linearly | Low (accepted) | Offset paging over 1M rows is linear by construction. A cursor-based page would fix it; recorded as `P316-3`. |
| `activity_filter_file_path` is 1.1 s at 1M | Low (accepted) | `instr(fc.path, ?)` cannot use an index. Recorded as part of `P316-3`. |
| The filtered views needed statistics, not just an index | Resolved | `PRAGMA optimize` in `Storage::open`. Measured at 15 ms. |
| Ingest is 68 s for 1M rows | Not a product path | The benchmark inserts with raw SQL to measure reads. |

## 5. Resource usage of the packaged application

Measured with `ps` against the released `AgentUndo.app` running with an isolated
data directory.

| State | CPU | RSS | Threads | FDs |
| --- | --- | --- | --- | --- |
| Idle, window open (before navigation) | 0.0% | 134.6 MB | 22 | 74 |
| After navigating every section | 0.0–2.0% peak | 135.6 MB | 23 | 70 |
| Idle, window hidden (after close) | 0.0% | 135.0 MB | 22 | 74 |
| 30-minute soak, 61 samples | 0.0% throughout | 134.6 → 137.8 MB | 22–29 | 70–74 |

One sample at 993 s read 707.2 MB and returned to 135.6 MB thirty seconds later.
That is a transient allocation during a navigation render, not a leak: the trend
line is flat and the final value is 3.2 MB above the start after thirty minutes.
It is recorded as unexplained rather than written off.

No file descriptor or thread growth was observed.

## 6. Limits of this report

- Only macOS ARM64 was measured. Windows and Linux numbers do not exist and are
  not inferred (`P316-4`).
- The history is synthetic. Real histories have fewer files per change set and a
  narrower attribution spread, which can only make these numbers better or the
  correlated assumptions weaker; the `hierarchy_root_tools` result does not
  depend on the file count, only on the change set count.
- The 707 MB sample was not reproducible on demand and is reported as observed.
