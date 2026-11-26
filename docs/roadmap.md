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
- **P3-9 — Background monitoring and system tray.** The window only hides when
  closed; the process keeps running in the macOS menu bar and the Windows/Linux
  system tray. Pause and resume of monitoring, an opt-in experimental file
  watcher whose change sets carry no guessed agent, auto-start at login managed
  from Settings with the operating system as the source of truth, a single
  instance guard, and a safe exit that stops the watcher and lets in-flight
  recovery work finish.

See [CHANGELOG.md](../CHANGELOG.md) for the detail of each item.

## In progress

Nothing is in progress. The next phase starts from the first remaining item.

## Remaining (user-approved order)

1. AI Review.
2. Code Improvement.
3. End-to-end tests against real OpenCode multi-agent scenarios. This includes a
   real OpenCode event integration: today tracking is recorded manually through
   `agentundo changes record`, and no automatic OpenCode event ingestion exists
   yet.
4. Platform packaging and release validation: Windows and Linux installer
   verification, plus code signing and notarization as a product decision.

## Notes

- AI provider usage stays optional. Free and local models are preferred, and a
  paid API requires explicit user approval before it is used.
- Windows items are not closed without real Windows runtime evidence (`WIN-2`);
  a compile or clippy pass for a Windows target is not runtime proof.
