<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: live-monitoring.md
  Author: Ahmet Kiremitci
  Description: Live Monitoring / AI Command Center design and data contract
-->

# Live Monitoring / AI Command Center

The Live Monitoring screen shows the current state of the AI tools, agents and
models that work on the monitored projects. It is not a second activity
history: Activity History answers "what happened", Dashboard answers "where do I
stand", and Live Monitoring answers "what is happening right now".

## Data flow

```
adapter polling / watcher / recovery journal
            │
            ▼
   recorded SQLite facts
            │
            ├── SqliteLiveRepository::overview   (counters, cards, series, distributions)
            └── SqliteLiveRepository::recent_facts (event stream)
            │
            ▼
   src-tauri/src/live.rs
     live_snapshot  ──► LiveSnapshotDto
     live_events    ──► LiveEventsPageDto
     agentundo://live-event (adapter pushes)
            │
            ▼
   ui/src/pages/liveModel.ts   (pure filters, graph, dedup, buckets)
   ui/src/pages/LiveMonitoringPage.tsx
```

No new table or migration was needed. The screen reads `change_sets`,
`file_changes`, `operations`, `execution_segments`, `sessions`, `agents`,
`tools`, `tool_instances`, `adapter_status` and `recovery_operations` through
the same attribution CTE the recovery hierarchy uses.

## Honest counters

| Counter | Source | Rule |
| --- | --- | --- |
| Monitored projects | project registry | Counted, not guessed |
| Detected tools | adapter detection | Detection only, never promoted to connected |
| Connected tools | `adapter_status.connected` | Requires an adapter claim |
| Active tools / agents / subagents / models / sessions / tasks | latest execution segment per agent | Active only with a reported run state and activity inside the active window |
| Changed files / lines | recorded change sets | Missing line statistics counted separately, never filled with zero |
| Recorded operations | operations table | One row per recorded operation |
| Model switches | consecutive segments of the same session and agent | Derived from `LAG(model, provider)`; a return to an earlier model is a new switch |
| Recovery conflicts / applied | recovery journal | Read from the journal |
| Token usage | execution segments | `supported = false` when no segment reported usage |

An unreported run state is **not** working. The card shows the last observed
activity time or `unknown`. A reported state is active only while the segment is
open and the last activity falls inside the active window (15 minutes by
default). A completed segment is always completed.

## Agent cards and relationships

Cards are built from execution segments, not from a static registry:

- one card per agent (latest segment), so a model switch updates the card
  instead of creating a second one;
- parent links come from the recorded `parent_agent_id`; a parent that is not
  present in the same tool group becomes a root instead of a guessed relation;
- grouping is per tool, then per parent agent, then per sub-agent;
- a single-agent tool without a reported parent appears as one main group.

Each card carries tool, agent, parent agent, model, provider, router, requested
model (reported as unsupported when absent), project, session, task, segment,
runtime, last observed time, changed files, added/removed lines, tokens and
state. `requestedModel` is deliberately not filled with the recorded model:
no current adapter reports the two separately.

## Charts

The charts share the selected window and filters. Each chart names its metric:

- file change activity — changed files per bucket;
- added and removed lines — insertions per bucket, deletions as a second line;
- operation activity — recorded operations per bucket;
- token usage — reported tokens per bucket, shown only when at least one
  segment reported usage;
- tool / agent distribution — change sets;
- model distribution — tokens, stated in the title.

The series is zero-filled by storage and capped at 500 facts per query. The
window choices are 5 minutes, 15 minutes, 30 minutes, 1 hour, today and the
current session; the bucket size keeps a series near sixty points.

## Event stream

Facts are derived from recorded rows and merged with adapter pushes. Every event
has:

- `key` for deduplication (a repeated delivery never duplicates a row);
- `at` (occurrence) and `observedAt` (observation) as separate fields;
- `source` (`recorded` or `live`) and severity.

The in-memory buffer is bounded at 500 events on the backend and 300 rows in the
screen; older rows are dropped. Pausing the stream is a visual state only: the
backend keeps recording and the snapshot path stays subscribed.

## Filters

Project, tool, instance, agent, model, provider, router, session, task, window
and event type narrow the counters, charts, cards and stream together. The
literal `unknown` selects records with no reported identity and is never
treated as a wildcard. The filter is applied in one SQL narrowing for the
snapshot and the same predicate in the event layer.

## Health and limitations

The health panel reports watcher state, watched projects, adapter connectivity,
last successful event, polling interval, adapter errors and the capability
level of each adapter. Pending events and external tool CPU/RAM are reported as
not measurable instead of as zero; AgentUndo does not sample its own process in
this build either, so the resource panel states that no estimate is shown.

## Performance and window visibility

- Polling interval is 5 seconds, matching the adapter cadence.
- When the window is hidden the screen stops polling and animating; the backend
  watcher, adapter polling and recovery journal continue.
- Visibility is restored with one fresh snapshot, not a replay of the hidden
  interval.
- Reads are monotonic: a stale response never overwrites a newer window or
  filter.
- The event buffer is bounded and deduplicated; charts plot at most the
  bucketed series returned by storage.

## Recovery hand-over

A card or event links to `/recovery?project=…&scope=…&value=…`. The scope is the
most precise recorded identity (change set, execution segment, agent id,
session, tool). This is navigation only: Recovery still requires a fresh
preview, a fingerprint check and an explicit apply. Live Monitoring never
applies an undo or redo.
