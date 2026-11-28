<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: roadmap.md
  Author: Ahmet Kiremitci
  Description: Agreed remaining development order for AgentUndo
-->

# AgentUndo Roadmap

## Purpose

This file records the agreed remaining development order. Phases are completed in
the listed order, and each phase closes only after its tests pass, a read-only
review has run, and the work has been merged to `main`. Completed work is recorded
in [CHANGELOG.md](../CHANGELOG.md); deferred debt lives in
[technical-debt.md](technical-debt.md). This document therefore carries only what
is still ahead, plus a short summary of what is already closed.

## Completed

- **Phase 1 — Foundation.** Workspace, core contracts, SQLite storage foundation,
  the CLI skeleton, the Tauri 2 shell, and the frontend skeleton.
- **Phase 2 — Recovery and storage hardening.** Snapshots, plan/apply with a
  fingerprint guard, dry run and anchored filesystem operations; closed for
  macOS and Linux. Windows remains compile-verified and runtime-unverified
  (`WIN-2` in `docs/technical-debt.md`).
- **Phase 3 — Screens P3-1..P3-5.** Projects, Activity History, Dashboard,
  Recovery UX, and Settings.
- **P3-6 — Standards compliance.** Deterministic offline scan over project files
  plus the Standards Compliance screen.
- **P3-7A/B/C — AI provider infrastructure.** Provider core, local Ollama,
  consent, quota and keychain.
- **P3-7E — Standards profiles.** Profile registry, SQLite persistence, IPC CRUD
  and per-project assignment.
- **Release infrastructure and build repair.** Tauri hooks, application
  identifier, icons, CI, and the changelog/README baseline.
- **P3-8 — Agent/model/task tracking and scoped undo/redo.** Provider, model,
  parent session and task reference recorded per operation and session, with
  statistics per agent, model, provider and task; session tree and task undo/redo
  scopes alongside the existing agent, session, file, operation and change-set
  scopes; one change set per operation enforced by the schema, with a
  data-preserving fallback for databases that already carry duplicates.
- **P3-9 — Background monitoring, system tray and file watcher.** The window
  only hides when closed; the process keeps running in the macOS menu bar and
  the Windows/Linux system tray. Pause and resume of monitoring, an opt-in
  experimental file watcher whose change sets carry no guessed agent, auto-start
  at login managed from Settings with the operating system as the source of
  truth, a single instance guard, and a safe exit that stops the watcher and
  lets in-flight recovery work finish.
- **P3-10 — Universal integration architecture.** Tool keys, verified capability
  claims, the neutral adapter event model, agent/router/provider/model identity,
  attribution confidence, scoped sessions and execution segments, deduplication,
  migration 009, and one shared ingest path used by the built-in watcher today
  and by every future adapter. Design:
  [integration-architecture.md](integration-architecture.md). No concrete AI
  tool adapter exists yet; those are P3-11.
- **P3-16 — Multi-tool real-world E2E and security validation.** The recovery
  engine, the AI paths and the packaged app were exercised against the real
  macOS filesystem, a real local Ollama service and the real on-disk data of
  OpenCode, Codex and Claude Code. Two real defects were found and fixed (a
  silently rejected improvement proposal and a permanently unattributed Claude
  Code transcript), the activity history gained the indexes it was missing, and
  the release decision is **conditionally ready**. Evidence:
  [p3-16-validation.md](p3-16-validation.md),
  [p3-16-security-report.md](p3-16-security-report.md),
  [p3-16-performance-report.md](p3-16-performance-report.md),
  [release-readiness.md](release-readiness.md).

See [CHANGELOG.md](../CHANGELOG.md) for the detail of each item.

## In progress

Nothing is in progress. The next phase starts from the first remaining item.

## Remaining (user-approved order)

1. **P3-11 — Multi-tool adapters and dynamic agent/model tracking (implemented).** Separate
   integration work for OpenCode, Claude Code, Google Antigravity, OpenAI Codex
   and Cursor. Each adapter may be enabled and disabled independently, and its
   supported capabilities, mechanisms and limits must be documented from
   verified evidence.
2. **P3-12 — Hierarchical tracking and selective undo/redo (implemented).** Tree views and
   undo/redo at every level: project, tool, instance, agent, parent agent,
   router, provider, model, execution segment, session, task, operation, change
   set, file and safely separable selections. Multi-branch selection and conflict
   preview are part of this phase. Implemented scopes, lazy hierarchy, line
   statistics, hunk level merging and partial operation persistence are
   documented in `docs/recovery-hierarchy.md`; the 21 mandatory scenarios are
   mapped to tests in `docs/p3-12-coverage.md`. Independent review (P312-1) and a
   live packaged-window click-through (P312-4) remain open.
3. **P3-13 — Live Monitoring / AI Command Center (implemented).** Real-time
   counters, active agent cards, activity graphs, tool/agent/model distribution,
   live event stream, full-screen mode and theme support. The screen animates
   only while visible; backend monitoring continues when the window is hidden.
   The data contract, honest capability rules and recovery hand-over are
   documented in `docs/live-monitoring.md`; the 22 scenarios are mapped to tests
   in `docs/p3-13-coverage.md`. The packaged click-through and the independent
   review remain open.
4. **P3-14 — AI Review (implemented).** Reviews of recorded agent changes with a
   user-chosen provider and model: resolved scopes down to selected hunks,
   thirteen review categories, a no-API-call preview, a bounded context builder,
   best-effort secret redaction, validated structured findings, persistent
   history, finding statuses with an append-only audit, and hand-over to and
   from Recovery and Live Monitoring. Nothing is fixed or applied automatically.
   The architecture and safety contract are in `docs/ai-review.md`, provider and
   model capabilities in `docs/ai-provider-capabilities.md`, and the 28 required
   scenarios are mapped to tests in `docs/p3-14-coverage.md`. Real provider runs
   (P314-2), the packaged click-through (P314-3) and the independent review
   (P314-1) remain open.
5. **P3-15 — Code Improvement (implemented).** Turns recorded changes and
   optional AI Review findings into reviewed proposals: two modes, fourteen
   categories, the full scope vocabulary, a no-API-call preview with consent,
   async generation, strict proposal validation, safe application through the
   recovery engine, a separately recorded AgentUndo change set, improvement
   undo/redo, persistent history (migration 015), and Live Monitoring events.
   Architecture is in `docs/code-improvement.md`, the apply/Recovery contract in
   `docs/improvement-apply-recovery.md`, and the 35 scenarios in
   `docs/p3-15-coverage.md`. Real provider runs (P314-2), packaged click-through
   (P315-3) and independent review (P315-1) remain open.
6. **P3-16 — Multi-tool real-world E2E and security validation (closed).** The
   recovery engine, the AI paths and the packaged app were exercised against the
   real filesystem, a real local model and real tool data. Evidence and the
   conditional release decision are in `docs/p3-16-validation.md`,
   `docs/p3-16-security-report.md`, `docs/p3-16-performance-report.md` and
   `docs/release-readiness.md`. New items are recorded as `P316-1` through
   `P316-8` in [technical-debt.md](technical-debt.md).
7. **P3-17 — Cross-platform packaging and first stable release.** macOS, Windows
   and Linux packages for ARM64 and x64, with GitHub Actions allowed. Runtime
   verification and build verification are reported separately.

## Open verification items before the first stable release

These items stay open until they are closed with evidence or explicitly accepted
as documented limitations by the user.

- Independent reviewer audits of P3-8 through P3-16. Structured self-reviews
  are not a substitute and must not be reported as independent review (`P310-2`,
  `P311-1`, `P312-1`, `P313-1`, `P314-1`, `P315-1`, `P316-1`).
- macOS auto-start enable/disable runtime test (`P39-2`).
- Windows and Linux system tray, window lifecycle and safe-exit runtime tests
  (`P39-1`).
- Windows and Linux installer verification (`WIN-2`).
- macOS code signing and notarization status.
- Automated tray and window event-loop tests (`P39-3`).
- Pause/resume behaviour across a real hidden-window session (`P39-4` is the
  accepted product decision; the runtime check is still open).
- Safety of the migration 007 duplicate-history fallback path on a database that
  already carries duplicate change sets for one operation.
- Synthetic ingest failure after a deduplication claim (`P310-1`).
- Real AI Review and Code Improvement runs against a free hosted provider
  (`P314-2` local half closed by P3-16 with a real Ollama run; the hosted half is
  still open). Mocked adapter tests are not real-provider evidence.
- Independent reviewer pass over P3-14 (`P314-1`) and a packaged-window
  click-through of the review and provider screens (`P314-3`, `P316-5`).
- Independent reviewer pass over P3-15 (`P315-1`) and a packaged-window
  click-through of the improvement screen (`P315-3`, `P316-5`).
- The hierarchy tool level is 5.8 s at one million change sets (`P316-2`); it
  must be bounded or pre-aggregated before a release claims large histories.
- A packaged-window run of the language switch, full-screen mode and
  reduced-motion (`P316-6`).
- Cursor-based paging and an indexed path search for the deep activity page and
  the file-path filter (`P316-3`).

## Notes

- AI provider usage stays optional. Free and local models are preferred, and a
  paid API requires explicit user approval before it is used.
- Windows items are not closed without real Windows runtime evidence (`WIN-2`);
  a compile or clippy pass for a Windows target is not runtime proof.
- A tool adapter is not “supported” until its documented mechanisms have been
  verified in that phase; the presence of an interface is not evidence.
