<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: CHANGELOG.md
  Author: Ahmet Kiremitci
  Description: Changelog following Keep a Changelog format
-->

# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

#### Foundation

- Project-scoped OpenCode agent infrastructure and development standards.
- Repository foundation: license, README, contributing and security policies.
- Cargo workspace with core domain contracts, SQLite storage foundation
  (migrations, project registration, content-addressed snapshot store), and
  the clap-based CLI skeleton.
- Tauri 2 desktop shell with IPC commands and a React + TypeScript frontend
  skeleton (design tokens, light/dark themes, en/tr i18n, ten-section
  navigation).
- Soft project removal that preserves history and allows a safe re-add.

#### Recovery and storage hardening

- Anchored filesystem operations for the recovery module: path resolution is
  anchored so a swapped parent directory cannot redirect a write.
- Windows temporary-file creation through handle-relative `NtCreateFile`, and
  correct classification of the post-delete re-check (`ERROR_DELETE_PENDING`).
- Bounded snapshot inspection reads, plus end-to-end CLI and IPC recovery
  regression suites covering plan fingerprint tampering.

#### Desktop application screens

- Projects screen with registry-only removal and a recovery readiness panel.
- Activity History screen with filters, detail view, pagination and a hand-off
  into the Recovery screen.
- Dashboard overview composed from read-only IPC (projects, activity, recovery).
- Recovery screen hardening: stale-response guards, crash recovery, plan
  preview with dry run, fingerprint-bound apply, and explicit confirmation.
- Settings screen with theme, language, application information, data
  directory preview and the safety policy, backed by a read-only
  `storage_info` IPC command.

#### Standards compliance

- Deterministic, offline standards scan over project files with bounded limits
  (file count, per-file size, finding count, depth) and no model or network
  use.
- Standards profile domain: profile registry, built-in default profile, custom
  profiles, and rules with stable identifiers, severities, categories and
  parameters.
- SQLite persistence for standards profiles, including a composite rule key
  that keeps built-in profiles duplicable.
- IPC commands for profile CRUD, duplication and per-project assignment.
- Standards Compliance screen with a profile selector, a profile manager
  (create, edit, duplicate, delete), and an explicit "checks not configured"
  notice instead of a misleading empty scan result.
- Neutral fallback: a project without an assigned profile resolves to the
  `neutral` profile, so unassigned projects report no findings and are
  distinguishable from an explicitly assigned default profile.

#### AI provider infrastructure

- Provider core: `AiProvider` trait, provider registry, chat/completion
  contracts, token usage accounting and capability descriptors.
- Ollama provider for local, free models, including streaming responses.
- Consent manager with purposes, data scopes, expiry and revocation.
- Quota manager and system keychain integration for stored credentials.
- Execution service that ties provider calls to consent, quota and cancellation.

#### Agent, model and task tracking

- Provider, model, parent session and task reference are recorded with each
  operation and session, so a model switch is captured at the moment it happens
  instead of being guessed from the agent name later.
- Activity statistics grouped independently by agent, provider, model and task,
  with unrecorded values reported as unknown rather than merged into a label.
- Recovery scopes for a task reference and for a session tree, which covers an
  orchestrator session together with every sub-agent session below it.
- At most one change set per operation, enforced by the schema; a database that
  already carries duplicates keeps its rows and falls back to a plain index
  instead of losing history.

#### Background monitoring and system tray

- Closing the window hides it instead of exiting. The process keeps running in
  the macOS menu bar and the Windows/Linux system tray, where the monitoring
  state, pause, resume, Settings and Quit are one click away.
- Global pause and resume of monitoring. Pausing never touches recorded history
  and never interrupts a recording that is already running; after resuming, the
  next comparison still captures the real difference since the last recorded
  revision.
- Optional, default-off file watcher. When enabled, observed changes are stored
  as change sets whose agent is deliberately unknown, because a filesystem event
  carries no agent identity. Symbolic links are never followed, and build output
  and internal state directories are ignored.
- Auto-start at login, managed from Settings, with the operating system as the
  source of truth; a login start stays in the tray and opens no window.
- Single-instance guard: a second launch focuses the running window instead of
  starting a second watcher and writer against the same database.
- Safe exit: the watcher thread is stopped and joined before the process ends,
  and the recovery engine's own writes are excluded from the watcher so an
  undo/redo is never recorded as an external change.
- A durable `app_settings` table (migration 008) for the pause state, the watcher
  switch, the auto-start preference and the tray locale.

#### Universal integration architecture

- Tool keys, capability sets and integration mechanisms. An adapter must claim
  only the facts it can report; an unsupported fact is absent instead of marked
  "best effort". The claims are stored with their mechanism and replaced when the
  adapter registers a new descriptor.
- A tool-neutral event model for sessions, operations, file changes, model
  changes, agent changes, run states and usage reports. Events carry paths and
  metadata, never file bytes.
- Agent, router, provider and model identity kept separate, with attribution
  source and confidence so a recorded fact can be traced to the mechanism that
  produced it.
- Migration 009: project-scoped tool instances, agents, execution segments,
  adapter session mappings, deduplication claims, and attribution columns on
  operations. The migration is additive and preserves existing history.
- Execution segments split on an agent change or a changed router, provider or
  model; returning to an earlier model opens a new segment, and old operations
  keep the model that was in use when they were recorded.
- One shared ingest path with scoped deduplication. A repeated delivery returns
  the original change set instead of recording the work twice.
- The built-in watcher now records through that path as tool `watcher`, with an
  observed attribution and no agent, so unknown identity stays unknown.
- Design and adapter contract:
  [docs/integration-architecture.md](docs/integration-architecture.md). Concrete
  tool adapters are P3-11 and do not exist yet.

#### AI Review

- A dedicated AI Review section that reviews the changes AgentUndo already
  recorded with a provider and model the user selects. Recovery keeps working
  without any model; AI usage stays optional and consent-gated.
- Scope selection across project, tool, tool instance, agent, agent subtree,
  provider, router, model, execution segment, session, session tree, task,
  operation, change set, file, selected hunks and multiple selections. Overlapping
  selections are merged so the same file is never reviewed twice.
- Thirteen review categories (general, security, bug detection, performance,
  architecture, code quality, maintainability, error handling, resource
  management, concurrency, database and transaction safety, standards compliance,
  test coverage) and an optional Standards profile.
- A preview that makes no API call: files, categories, profile, provider,
  model, estimated input tokens, a cost only when a price is known, detected
  secret kinds, omitted context and the exact data that would leave the machine.
- Start requires the preview confirmation; an external endpoint always requires
  an external-call confirmation, and a model not declared free additionally
  requires an explicit charge acceptance. The rule is enforced in the backend.
- A context builder that sends only the selected hunks with surrounding lines,
  path, language and source metadata, bounded by file/batch/token limits and
  reporting every omission instead of silently dropping it.
- Best-effort secret detection: values are redacted before the prompt and before
  storage and are never returned or logged; no completeness is claimed.
- A fixed system message with file content inside a stripped
  `<untrusted_diff>` block, so content cannot close the block or act as an
  instruction. Model answers are parsed as JSON and never executed.
- Structured findings with severity, category, path, line range, change set,
  hunk, evidence, explanation, suggested fix, confidence, review model and time.
  File and line references are validated and flagged as unverified when they do
  not match the sent selection; malformed answers become warnings.
- Async execution with progress events, cancellation, per-call timeout, bounded
  retry for transient errors, and no model fallback on an auth or availability
  error. A failed batch keeps earlier findings and marks the run partial.
- Additive migration 014 adds providers, declared models, reviews, reviewed
  files, findings and an append-only finding status audit. API keys live in the
  operating-system keychain, never in SQLite; deleting a provider keeps history
  readable.
- Finding statuses (open, acknowledged, resolved, dismissed, false positive) are
  the user's decision; `resolved` does not claim the code was fixed.
- Staleness is derived at read time, so a restart cannot leave it wrong, and an
  interrupted review is marked after a restart.
- Provider management screen with local Ollama, OpenAI-compatible and OpenRouter
  kinds, model list editing and refresh, keychain-backed key writing and a
  confirmation before deletion.
- Hand-over links from Activity History, Live Monitoring and Recovery into a
  pre-filled review scope, and from a finding into the Recovery preview of its
  change set. Nothing is applied automatically.
- Design and safety contract: [docs/ai-review.md](docs/ai-review.md). Provider
  and model capabilities: [docs/ai-provider-capabilities.md](docs/ai-provider-capabilities.md).
  Scenario coverage: [docs/p3-14-coverage.md](docs/p3-14-coverage.md).

#### Code Improvement

- A dedicated Code Improvement section that turns recorded changes and, when
  selected, stored AI Review findings into reviewed proposals. A proposal is not
  a change: it is applied only after an exact diff preview and explicit
  confirmation.
- Two modes: review finding improvement (one or many findings of the same
  project) and direct code improvement without findings. The backend, not the
  screen, rejects a mode/finding mismatch and a cross-project finding.
- The same scope vocabulary as AI Review (project down to selected hunks,
  multiple selections included), deduplicated by change set and path, bounded by
  a file cap, with files read through the anchored project-boundary check.
- Fourteen improvement categories (bug fix, security, performance, refactoring,
  code quality, maintainability, architecture, error handling, resource
  management, concurrency, database safety, standards compliance, test
  improvement, custom instruction) and an optional custom instruction.
- A no-API-call preview naming the scope, files, findings, categories, profile,
  provider/model, estimated input tokens, a cost only when a price is known,
  secret warnings and omitted context. Start requires the preview fingerprint and
  a confirmation; an unverified model additionally requires charge acceptance.
- Async generation with progress events, cancellation, timeout, bounded retry on
  transient provider errors, provider error isolation and partial results. A
  restart marks in-flight sessions and applications as interrupted.
- A fixed system message with file content and findings inside stripped untrusted
  blocks, secret redaction of file content and findings before sending, and JSON
  answers that are parsed but never executed. Fabricated paths, stale base hashes
  and non-anchorable hunks are rejected.
- Structured proposals with related findings, category, title, explanation,
  expected improvement, risk, path, base and proposed hashes, diff, exact hunks,
  validation status, provider/model and timestamps. Accepting or rejecting is an
  append-only decision and never edits a file; a finding is never marked resolved.
- Safe application through the existing recovery engine: compare-and-swap,
  journal, rollback and safety snapshot, watcher suppression, and a newly
  recorded change set attributed to tool `AgentUndo` with operation source
  `code_improvement`. Stale or conflicting selections write nothing.
- Improvement undo and redo through the same recovery selection and fingerprint
  rules as any other change set, including per-file conflicts.
- Persistent history in additive migration 015 (sessions, proposals, decision
  events, applications, applied files and finding links); existing rows are
  never rewritten.
- Live Monitoring events for generation start/completion/cancellation/failure,
  proposal generation/approval/rejection, application, conflict, undo and redo.
  A proposal event is not presented as a file change.
- Navigation into Code Improvement from AI Review (with the finding
  preselected), Recovery, Activity History, Live Monitoring and Standards
  Compliance. Navigation only prefills a request; it never starts work.
- Architecture in [docs/code-improvement.md](docs/code-improvement.md), the
  apply/Recovery relationship in
  [docs/improvement-apply-recovery.md](docs/improvement-apply-recovery.md), and
  the 35 required scenarios in
  [docs/p3-15-coverage.md](docs/p3-15-coverage.md).

#### Live Monitoring / AI Command Center

- A dedicated Live Monitoring section (EN "Live Monitoring", TR "Canlı İzleme",
  screen title "AI Command Center") between Dashboard and Projects. Dashboard
  stays the overview and Activity History stays the record; the new screen shows
  current state only.
- One bounded snapshot command and one event command. Counters, agent cards,
  series, distributions, model switches and health share the same project and
  identity narrowing, so a filter cannot change what one panel measures
  compared with another.
- Honest counters: a detected tool is not a connected tool, a historical agent
  is not active, an unreported run state stays `unknown`, missing line
  statistics and token usage are reported as missing instead of zero.
- Agent cards grouped per tool and nested only through recorded parent links;
  each card carries tool, agent, parent, model, provider, router, requested
  model (unsupported), project, session, task, segment, runtime, last observed
  time, changed files, lines and tokens.
- Model switches derived from consecutive segments of the same session and
  agent, including a return to an earlier model, with the previous segment and
  its statistics preserved.
- Zero-filled activity series for 5m/15m/30m/1h/today/session windows, plus
  tool, agent and model distributions with the measured metric named.
- Bounded, deduplicated live event stream with separate occurrence and
  observation times, severity, and a visual pause that never stops recording.
- Watcher and adapter health, capability levels, last successful event, polling
  interval and an explicit limitations list; pending events and external tool
  CPU/RAM are reported as not measurable.
- Recovery hand-over links that preselect a change set, execution segment, agent,
  session or tool scope without applying anything.
- Polling stops while the window is hidden and resumes with one fresh snapshot;
  the backend watcher and adapters keep running.

#### Hierarchical tracking and hunk level recovery

- Lazy tracking tree over tool, agent, provider/model/router, execution segment
  and change set, with line statistics, explicit `unknown` groups and paginated
  change set leaves.
- Identity based recovery scopes for the whole hierarchy plus `Multiple`, which
  deduplicates a change set reached through several selections.
- Hunk level merge for a drifted file: only hunks with a unique exact anchor and
  non-overlapping ranges are applied, every untouched byte is preserved, and
  binary or missing-snapshot files fall back to the existing file conflict.
- Hunk selection in the recovery plan and screen, with unsafe hunks disabled and
  their reason shown. Apply rebuilds the same selection, so the fingerprint
  still binds the written bytes to the reviewed preview.
- Partial operations are journaled with their exact hunk selection (migration
  013). A change set stays undoable after a partial undo and is reported as
  partially undone; a redo replays exactly the recorded hunks.
- Explicit `router IS NULL` narrowing for the unknown router, both in the
  recovery scope and the tree filter, and a stable "no execution segment" group
  for records without a segment.

#### Real-world validation and hardening

- Migration 016 adds the query indexes the activity history and the tracking tree
  join on, and `Storage::open` runs `PRAGMA optimize` so the planner has
  statistics. The first activity page at 100k change sets went from 581 ms to
  25 ms.
- Real filesystem safety suite for recovery: vanished target, read-only
  directory, hard link, swapped project root and a file replaced by a symlink
  before apply, each proving a fail-closed outcome.
- Read-only real-environment suite for the tool adapters: installation detection,
  an OpenCode session, a Codex rollout and a Claude Code transcript read from the
  live data of the tools.
- Storage benchmark and query-plan harnesses with median-of-five timing at 10k,
  100k and 1M change sets, now covering all five tracking tree levels and the
  tree search, with an optional `AGENTUNDO_BENCH_DATA_DIR` to keep the generated
  database for inspection.
- Migration 017 adds `change_set_facts`, a derived per-change-set read model with
  the effective attribution and file totals, maintained by triggers on
  `change_sets`, `change_set_annotations`, `file_changes` and `operations` and
  backfilled for existing history. Every tracking tree level reads it through two
  covering indexes: the tool level at one million change sets went from 5.8 s to
  288 ms and the agent level from 3.4 s to 314 ms. Recovery scope resolution is
  unchanged and still reads the live tables, and a test asserts both aggregates
  are identical.
- Multi-tool tracking was proven end to end on a real project: OpenCode
  (`build`, deepseek-v4.1-flash), Codex (`codex`, gpt-6-luna) and OpenCode again
  (`build`, glm-5.3) produced three operations, three execution segments and
  three chained change sets on one file, all reconstructed from the database and
  shown in the packaged tree.

### Changed

- Standards scanning evaluates only the rules the assigned profile declares and
  enables, instead of always running the full default rule set.
- `list_profiles` reports the raw project assignment, so an unassigned project
  is distinguishable from an explicit profile selection.
- The standards scan client documentation now describes assignment-based
  profile resolution.

### Fixed

- A real OpenCode agent run recorded no changes: a tool call read while still
  running was consumed and the watermark advanced past the finished call, and
  only one of the two stores OpenCode writes a call into was read. Running calls
  are now deferred to a later poll, both stores are merged by tool-call identity,
  and each call takes the model of the message that ran it.
- A real Codex run was invisible: the working directory was compared as a string
  (so `/tmp/x` and `/private/tmp/x` differed), an unknown rollout file was read
  from its end (so a short run that ended between polls was skipped), and a patch
  sent inside the `exec` bridge had escaped newlines (so no path was found). The
  directory is canonicalised, a file written within fifteen minutes is read from
  its start, and the bridge patch is normalised before scanning; nothing is
  executed.
- A change reported in a later poll lost its agent, execution segment and tree
  identity: every poll builds a new sink, so the agent cache was empty and the
  fallback segment did not exist yet. The agent name the adapter reported is now
  stored on the session row and read first.
- An adapter cursor was saved before its events were submitted, so a rejected
  submission advanced the watermark and lost the change. The cursor is now kept
  unless every event was accepted.
- Background tracking went silent shortly after startup: every runtime handle
  shares one inner state and the polling thread held a clone of its own, so
  dropping any temporary clone stopped the shared thread. The `Drop` impl is
  removed; stopping belongs to the explicit shutdown paths.
- `changes undo` and `changes redo` now journal every file of a plan, including a
  file that was skipped as a conflict, so a partial undo is never reported as
  complete and the skipped file keeps its bytes with a recorded reason.
- Code Improvement no longer silently drops a valid proposal when a model puts
  several source lines into one removed/added array element joined by a newline;
  the lines are split and the anchor stays exact, so a mismatching split still
  fails closed.
- A Claude Code transcript whose first record carries no working directory (a
  real transcript often starts with bookkeeping records) is now attributed: the
  first-sight scan reads a bounded number of leading records and takes the first
  working directory instead of only the first line.
- Unassigned projects fall back to the `neutral` profile rather than the
  AgentUndo default, so an unconfigured project no longer produces findings it
  never opted into.
- `duplicate_profile` honours an optional copy name, validating it before any
  write and falling back to the source name when absent.
- The unknown router no longer widens a model or tree scope to every router of
  the model; it is filtered as its own group.
- The tracking tree no longer fails at the segment level for change sets
  recorded without an execution segment; they share an explicit "no segment"
  group instead of a NULL group key.
- The desktop build and dev hooks no longer fail with a missing
  `ui/ui/package.json`; the Tauri hooks run with the UI directory as their
  working directory.

### Notes

- Windows support is **compile-verified, runtime-unverified**. See
  [docs/technical-debt.md](docs/technical-debt.md) (`WIN-2`) before relying on
  a Windows build.
- AI provider usage is optional; the recovery and standards features work
  without any AI model or provider configured.

## [0.1.0-alpha.1] - 2026-12-13

First patch pre-release: the Windows recovery surface now runs green on real
Windows x64 and ARM64 runners, so Windows packages are published.

### Fixed

- Windows publishes now go through the native rename (`NtSetInformationFile`).
  The Win32 `SetFileInformationByHandle(FileRenameInfo)` wrapper rejects a
  non-NULL `RootDirectory` with `ERROR_INVALID_PARAMETER`, so every anchored
  publish of an undo, redo or improvement failed with os error 87 while the
  rename stayed pinned to a verified parent handle.
- Handle-relative opens on Windows ask for `SYNCHRONIZE` (required by
  `FILE_SYNCHRONOUS_IO_NONALERT`) and `FILE_READ_ATTRIBUTES` (required by
  `GetFileInformationByHandle`). Without them every create, read and delete
  failed with `ERROR_INVALID_PARAMETER` or `ERROR_ACCESS_DENIED`.
- `STATUS_DELETE_PENDING` is no longer folded into `ERROR_ACCESS_DENIED`, so a
  name that is unlinked but still held open is a completed delete rather than an
  unverifiable failure.
- Windows can prove that a project lock is held by the running process; a
  foreign pid stays unknown and the age fallback decides, as documented.
- Test fixtures no longer hard-code POSIX paths or embed raw Windows paths in
  JSON lines, and host-specific expectations (stale-lock wording, directory
  retarget preconditions) are stated per platform instead of assumed.

### Changed

- CI permanently runs the Rust and UI suites on `windows-latest` (x64) and
  `windows-11-arm` in addition to macOS and Linux.
- The release workflow uploads all six platform packages (including the macOS
  Apple Silicon DMG) and attaches them to the release only when every build and
  test job passed. Windows and Linux packages get a best-effort install/launch
  smoke test on the runner.

## [0.1.0-alpha] - 2026-12-12

Initial alpha milestone.

[Unreleased]: https://github.com/akiremitci/agentundo/compare/v0.1.0-alpha.1...HEAD
[0.1.0-alpha.1]: https://github.com/akiremitci/agentundo/releases/tag/v0.1.0-alpha.1
[0.1.0-alpha]: https://github.com/akiremitci/agentundo/releases/tag/v0.1.0-alpha
