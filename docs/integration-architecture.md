# Universal Integration Architecture

## Status

P3-10 defines the tool-agnostic integration layer. It adds the core contracts,
the shared event and attribution model, migration 009, the identity and ingest
repository, and moves the built-in filesystem watcher onto that shared path.

**No concrete AI development tool adapter exists yet.** P3-11 adds the adapters
for OpenCode, Claude Code, Google Antigravity, OpenAI Codex and Cursor. Until an
adapter is implemented and its supported mechanisms are verified, AgentUndo must
not claim that it tracks that tool automatically.

The core does not depend on OpenCode or on any other tool. AgentUndo works with
no development tool installed: the manual/CLI path, the built-in watcher and the
recovery engine remain independent.

## Principles

1. **Every tool has equal status.** A tool is identified by a stable `ToolKey`
   slug. The core never branches on a product name, and no tool is a required
   dependency.
2. **Capabilities are claimed, not implied.** An adapter states exactly which
   facts it can report and which supported mechanism provides each one. A
   missing capability is unsupported; there is no “best effort” capability.
3. **Unknown is a value.** An absent fact stays `NULL` / `None` and is shown as
   unknown. An agent is never inferred from a model, a model from an agent, or
   either from timing or a process list.
4. **Router, provider and model are separate fields.** An API router (for
   example a local gateway) is never stored as a provider or as a model.
5. **Adapters report paths, not bytes.** The ingest layer records only changes
   observed by a safety-checked reader. An adapter cannot inject file content
   that bypasses the symbolic-link rule or the size limit.
6. **One write path.** The watcher and every future adapter use the same ingest
   repository. Nothing writes sessions, operations or change sets around it.

## Layers

```
adapter (concrete tool)  ──translates hooks/events/logs──▶  AdapterEvent
                                                               │
core::integration        contracts: tool, identity, event, EventSink
                                                               │
storage::integrations    identity resolution, segments, dedup, ingest
                                                               │
change repository        sessions, operations, change sets, file changes
```

- `crates/core/src/integration/tool.rs` — tool keys, capability sets,
  descriptors and mechanisms.
- `crates/core/src/integration/identity.rs` — agent identity, model context,
  attribution confidence.
- `crates/core/src/integration/event.rs` — the neutral event model.
- `crates/core/src/integration/mod.rs` — `EventSink`, `IntegrationAdapter`,
  `AdapterProbe` and ingest outcomes.
- `crates/storage/src/integration_repository.rs` — scoped identity resolution,
  session mapping, execution segments, deduplication and the shared ingest call.
- `src-tauri/src/monitor.rs` — the built-in watcher, now submitting an
  `IngestRequest` instead of writing sessions and operations itself.

## Capability model

`AdapterCapability` is the complete vocabulary:

| Capability | Meaning |
| --- | --- |
| `ToolDetection` | The tool/workspace is present. |
| `AgentDetection` | The acting agent's name and role. |
| `SubagentDetection` | Sub-agents and their parent relationship. |
| `ModelDetection` | The model used for the work. |
| `ProviderDetection` | The real provider behind that model. |
| `RouterDetection` | The API router the request passed through, when any. |
| `SessionDetection` | Session and run boundaries. |
| `TaskDetection` | The task or ticket a session works on. |
| `FileChanges` | Which files an operation changed. |
| `ModelChanges` | Model changes inside a session. |
| `AgentChanges` | Agent handovers inside a session. |
| `RunState` | Working, waiting, testing, reviewing, completed or error. |
| `TokenUsage` | Token accounting reported by the tool. |
| `RealtimeEvents` | Events pushed while the work happens. |

`IntegrationMechanism` records how the fact is learned: `native-hook`,
`plugin`, `event-stream`, `local-api`, `log-file`, `state-file`, `file-watch`
or `declared-by-user`. A capability may be claimed once; claiming it twice is an
adapter bug and is rejected.

> A tool that does not expose token usage does not claim `TokenUsage`. Its
> statistics stay empty rather than being estimated.

## Identity model

| Entity | Scope | Notes |
| --- | --- | --- |
| Project | root path | One canonical directory is one project. |
| Tool | global slug | `opencode`, `claude-code`, `antigravity`, `codex`, `cursor`, `watcher`, `manual`, … |
| Tool instance | project + tool + adapter key | Two IDE windows on one project are two instances. |
| Agent | project + tool + instance scope + name | Same name in two tools is two identities. |
| Parent agent | same scope as the child | The parent must already be registered. |
| Router | operation | Never promoted to provider or model. |
| Provider | operation | Real provider behind the model. |
| Model | operation | Model in use at the moment of the operation. |
| Session | project + tool + instance scope + adapter reference | A tool's `"1"` is not globally unique. |
| Parent session | same scope | Recorded only when the adapter states it. |
| Task | session | Free-form reference, recorded verbatim. |
| Execution segment | session + agent + model context | One uninterrupted run. |
| Operation | session | Carries the full attribution of that moment. |
| Change set | project + session + operation | One operation has at most one change set. |
| File change | change set + path | Before/after snapshot references. |

The adapter's session reference is opaque. `adapter_sessions` maps
`(project, tool, instance scope, session reference)` to the local session id, so
two tools that both use `"1"` never share a session.

## Event model

An `AdapterEvent` carries:

- the tool key, optional instance and attribution source/confidence,
- the project and the adapter's session reference,
- the time the tool observed the event,
- one of: session started/ended, an operation, observed file changes, a model
  change, an agent change, a run-state change or a usage report.

A change event lists project-relative paths (`ObservedFile`) and an
`OperationObservation`. It never carries file bytes. The adapter's reader is
responsible for reading the working tree under the same safety rules the
watcher and recovery engine use, storing snapshots, and building `FileChange`
values. `SqliteIntegrationRepository::ingest_change_set` then records the work.

Events carry the tool's observation time, not the delivery time, so a late
delivery cannot reorder the past.

## Ingest path

`IngestRequest` is the shared entry point. It is deliberately explicit about
what must already be known:

1. Register or refresh the tool (`ensure_tool`).
2. Resolve the tool instance, if one was reported (`ensure_instance`).
3. Resolve the agent and its parent inside the same scope (`ensure_agent`).
4. Resolve or create the local session (`ensure_session`).
5. Resolve or open the execution segment (`ensure_segment`).
6. Claim the deduplication key, if the event has one.
7. Record the operation with its full attribution.
8. Record the change set.
9. Attach the change set to the deduplication row.

If any step after the claim fails, the claim is released so a retry can record
the event. A claim that survived a crash is reported as “in progress” instead
of being silently duplicated; see P310-1 in `docs/technical-debt.md`.

### Deduplication

A `dedup_key` is scoped to `(project, tool, instance scope)`. A retry returns
`IngestOutcome::Duplicate` with the original change set and writes nothing. The
same key in another tool, another instance or another project is a different
delivery. Events without a key are recorded every time; the caller must use a
key whenever its source can redeliver.

## Execution segments

A segment is one uninterrupted run of one agent with one router, provider and
model.

- The open segment is reused when the agent is unchanged and every **reported**
  model field matches.
- A changed agent always opens a new segment.
- A changed router, provider or model opens a new segment.
- A field the event does not report (`None`) never forces a split.
- Returning to a model later opens a **new** segment; earlier segments keep the
  model that was in use at the time.
- A session ending closes its open segments and records the session end time.

This is what makes “undo everything Rust Engineer did while it used Gemini”
possible without touching the same agent's DeepSeek work.

## Attribution confidence

From strongest to weakest:

1. `reported` — an integration observed the work while it happened.
2. `declared` — the user or a command line stated the identity.
3. `observed` — a filesystem observation with no identity (the watcher).
4. `unknown` — no attribution at all.

A weaker attribution never overwrites a stronger one. The source identifier
(for example `opencode.plugin` or `watcher.observation`) is stored next to the
confidence so a surprising attribution can be traced to its mechanism.

## Data added by migration 009

- `tools` — stable key, display name.
- `tool_capabilities` — the facts the adapter currently claims and the
  mechanism behind each one; rewritten whenever the descriptor is registered.
- `tool_instances` — project-scoped instance key.
- `agents` — scoped name, kind, optional parent; unique per project, tool,
  instance scope and name.
- `execution_segments` — session, agent, ordinal, router/provider/model, run
  state, start and end.
- `adapter_sessions` — adapter reference to local session mapping.
- `integration_events` — deduplication claims and their change set.
- `operations` gains `tool_id`, `tool_instance_id`, `agent_id`,
  `execution_segment_id`, `router`, `external_ref`, `attribution_source` and
  `attribution_confidence`.

All new operation columns are nullable with no default. Migration 009 only adds
tables, columns and indexes; it never rewrites or deletes existing rows.

## The watcher as first consumer

The built-in watcher is the first real consumer of the shared path. It reports:

- tool `watcher`, instance `watcher` inside the project,
- attribution source `watcher.observation`, confidence `observed`,
- kind `watcher`,
- no agent, no model and no execution segment,
- file changes it read under the watcher's safety rules.

The agent deliberately stays `NULL`. “Unknown source” is an honest answer;
“agent” or “user” would be a false attribution and could scope an undo to the
wrong work.

## Implementing an adapter (P3-11 contract)

An adapter must:

1. Register one `ToolDescriptor` with only verified capabilities and supported
   mechanisms.
2. Implement `probe` without recording anything.
3. Implement `start` idempotently: starting twice for one project must not
   create a second listener.
4. Translate native events into `AdapterEvent` values and submit them through
   the `EventSink`, or read its log/state and build an `IngestRequest` through a
   safety-checked reader.
5. Implement `stop` so no event is submitted after it returns.
6. Use a stable `dedup_key` whenever the tool can redeliver an event.
7. Leave every fact it cannot observe absent. It must not infer an agent from a
   process list or a model from an agent name.

The integration must be independent: enabling or disabling one adapter never
affects another, and adding a new tool must not require a core code change.


## P3-11 adapters (implemented)

Five independent adapters live in `agentundo-integrations`. Each one reads only
its tool's documented local state, in read-only mode, and submits neutral
`AdapterEvent` values through the shared `StorageEventSink`. No adapter writes a
tool configuration, installs a plugin or sends file content.

| Tool | Source | Version seen | Notes |
| --- | --- | --- | --- |
| OpenCode | `~/.local/share/opencode/opencode.db` (`session_v2`, `session_message`, `session_part`) | 2.3.0 | SQLite opened with `SQLITE_OPEN_READ_ONLY`; WAL readers do not block the tool |
| OpenAI Codex | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` | codex-cli 0.155.1 | `session_meta`, `turn_context`, `task_started/complete`, `token_count`, `apply_patch` |
| Claude Code | `~/.claude/projects/<slug>/<session>.jsonl` | schema observed | No provider field; sample sessions contained `billing_error`, so claims are limited to what the file shape proves |
| Cursor | `~/.cursor/projects/<slug>/agent-transcripts/**/*.jsonl` and `~/.cursor/ai-tracking/ai-code-tracking.db` | Cursor 3.32.4 | Transcript has no timestamps or tokens; file modification time is used only as observation time |
| Google Antigravity | `~/Library/Application Support/Antigravity` | not verified | No documented machine-readable event source; only installation is detected |

### Verified capability matrix

`Supported` means the adapter reads the fact from its tool's own record.
`Partial` means the record covers only part of the fact and the limitation is
shown in the UI. An unsupported fact is absent from the descriptor; nothing is
inferred from a process name or timestamp proximity.

| Capability | OpenCode | Codex | Claude Code | Cursor | Antigravity |
| --- | --- | --- | --- | --- | --- |
| Tool detection | Supported | Supported | Supported | Supported | Supported |
| Agent detection | Supported | Supported | Supported | Partial | Unsupported |
| Subagent detection | Supported | Supported | Partial | Partial | Unsupported |
| Model detection | Supported | Supported | Supported | Partial | Unsupported |
| Provider detection | Supported | Supported | Unsupported | Unsupported | Unsupported |
| Router detection | Unsupported | Unsupported | Unsupported | Unsupported | Unsupported |
| Session detection | Supported | Supported | Supported | Supported | Unsupported |
| Task detection | Unsupported | Unsupported | Unsupported | Unsupported | Unsupported |
| File changes | Supported | Supported | Partial | Supported | Unsupported |
| Model changes | Supported | Supported | Supported | Unsupported | Unsupported |
| Agent changes | Supported | Unsupported | Supported | Unsupported | Unsupported |
| Run state | Unsupported | Supported | Unsupported | Unsupported | Unsupported |
| Token usage | Supported | Supported | Supported | Unsupported | Unsupported |
| Realtime events | Unsupported | Unsupported | Unsupported | Unsupported | Unsupported |

Every adapter polls; polling is not claimed as a realtime event stream.

### Restart, retry and duplicate safety

- `adapter_cursors` (migration 011) stores one JSON read position per project and
  adapter. A restart resumes file offsets, session state and cumulative token
  baselines instead of replaying history.
- Appended logs are read up to the last complete line; a half-written record is
  left for the next poll.
- Codex, Claude Code and Cursor deduplicate with stable record identifiers.
  OpenCode uses the session/message/part identity, and usage is reported as a
  delta against the persisted cumulative totals.
- The watcher and an adapter can observe the same revision. The second observer
  finds no tracked difference and records no second change set; trusted metadata
  that arrives late is written to `change_set_annotations`, never into the
  original change set.
- An adapter that cannot find its tool reports that error. It never stops another
  adapter, and each adapter can be disabled on its own.

### What the adapter cannot claim yet

- No tool exposes a router distinct from its provider/model chain, so router
  detection stays unsupported everywhere. Jackal is not treated as present.
- Antigravity has no verified machine-readable source. Simulating events for it
  would be dishonest, so the adapter is detection-only.
- Cursor's tracking database maps a file hash and conversation to a model, but
  agent transcripts carry no token or run-state fields.
- Claude Code's provider is not stored separately. The observed sessions on the
  development machine used `<synthetic>` models, billing-error records and no
  `tool_use` content, so file changes are reported as partial until a normal
  session proves the tool-use shape.

## Remaining work

- P3-11 follow-up: re-verify the matrix against real sessions for Claude Code
  and Cursor on a machine with active paid/free usage; current claims are limited
  to what the observed record shapes prove.
- P3-12: hierarchical tracking and selective undo/redo built from these
  identities and segments.
- P3-13: Live Monitoring consumes the same data; it must not invent counters.
- P3-16: real multi-tool, parallel-agent, model-switch and router scenarios.
