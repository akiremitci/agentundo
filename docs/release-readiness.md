<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: release-readiness.md
  Author: Ahmet Kiremitci
  Description: Release readiness decision after P3-16 real-world validation
-->

# Release readiness (after P3-16)

Evaluated on `main` at `1a761af` plus the P3-16 follow-up changes, macOS ARM64
only.

## Decision

**CONDITIONALLY READY.**

The product is safe to demonstrate and to use on macOS ARM64 for its core
promise: record what an agent changed, show it, and undo it with a proven,
fail-closed restore. It is **not** ready for a public release, because the
conditions below are not met: there is no independent audit, Windows and Linux
have never been run, and the packaged review → preview → apply → undo cycle is
not proven in a window.

It is not **NOT READY** because no Critical or High defect is open. No path was
found that loses data, writes outside a project, misattributes silently and
irreversibly, crashes, or applies an unsafe change. The defects found in this
phase were all fixed and pinned: a silent improvement-proposal rejection, a
permanent attribution failure for transcripts whose first record has no working
directory, a consumed still-running tool call, a single-layout OpenCode reader,
a string-compared Codex working directory, a skipped short Codex run, an
unparsed exec-bridge patch, lost agent attribution on a later poll, an adapter
cursor saved before its events were accepted, and a polling thread killed by a
dropped clone.

## Evidence that supports the decision

| Area | Evidence |
| --- | --- |
| Byte-exact recovery | Real macOS filesystem, real CLI: **34 + 9 scenarios, 0 failures**, including per-agent, per-session, per-operation and multi-select undo/redo, undo→redo, new changes between them, overlapping hunks, a file changed after the preview, a `kill -9` mid-undo and a full disk. |
| Fail-closed conflicts | Real CLI: a conflicting undo applied nothing, kept the current bytes, skipped the file with a reason and journaled the skip. |
| Filesystem safety | Five real-fs tests: vanished target, read-only directory, hard link, swapped project root, symlink swapped in before apply. |
| Real AI provider | Real local Ollama: 2 validated findings and 1 applicable proposal. |
| Real multi-tool chain | One project edited in turn by OpenCode (`build`, deepseek-v4.1-flash), Codex (`codex`, gpt-6-luna) and OpenCode again (`build`, glm-5.3): three operations, three execution segments, three chained change sets on one file, reconstructed from the database and shown in the packaged tree. |
| Real tool data | OpenCode, Codex and Claude Code read read-only, with a real session from each understood and eight real defects found and fixed. |
| Migration safety | A populated v15 database upgrades to v16 and then v17 with identical row counts, preserved legacy attribution and a correct facts backfill. |
| Packaged app | Ten sections, theme switch, real project registration (verified in SQLite), a live multi-tool tree, real activity rows, hide-to-tray and restore. |
| Stability | 30-minute soak: 0.0% CPU, no descriptor or thread growth. RSS read 134.6 MB idle and 225 → 243 MB in a later session that ran three real agents; the difference between the two builds is unexplained but neither sample grew monotonically, and the single 707 MB sample was never reproduced. |
| Large-history performance | The tracking tree at 1M change sets: **288 ms** for the tool level, 314 ms for agents, 372 ms for models, 79 ms for segments and 50 ms for a leaf page, all from a covering index walk (`P316-2` closed). |
| Build health | **741** Rust tests, 289 UI tests, clean fmt and clippy, clean `tsc`, working release bundle. |

## Conditions that block a public release

1. **No independent audit (`P316-1`).** Every phase from P3-8 onwards is
   self-reviewed only. A read-only reviewer must pass this range before a
   release. This is a process gate, not a code defect.
2. **No Windows or Linux runtime (`P316-4`).** The recovery engine has a
   dedicated Windows implementation and a Unix implementation, and neither has
   been executed on its target. Tray, autostart and safe exit are compile-only
   there (`P39-1`, `WIN-2`). A compile pass is not runtime evidence.
3. **The packaged review and improvement flow is not proven end to end
   (`P316-5`).** Review, improvement, apply, undo and redo are proven through the
   engine and the real provider, and the screens render, but the in-window
   preview-confirm-apply click-through was not completed in this phase: once the
   local Ollama provider was registered and the service started, the machine's
   screen locked (`CGSSessionScreenIsLocked = 1`) and no click or screenshot was
   possible.

## Non-blocking, recorded gaps

- `P316-3`: cursor-based paging would fix the linear deep-page (306 ms) and
  file-path filter (410 ms) cost at 1M rows, and a prefix-capable search would fix
  the 1.08 s tree search.
- `P316-9`: the 017 read model grows the database by 28 % at 1M change sets
  (167 MB). Deliberate, measured, and bought a 7–18× faster tree.
- `P316-6`: the language switch, full-screen and reduced-motion were not
  exercised in the packaged window.
- `P316-10`: `tauri build` cannot run on this machine because the Homebrew
  `node@22` it shells out to is broken (`libsimdjson.36.dylib` missing, version 38
  installed). The bundle is assembled from
  `cargo build --release -p agentundo-app --features custom-protocol`, which
  embeds the UI correctly; without that feature the window opens empty. A clean
  machine or a working Node install must be used before release.
- `P316-11` (measurement gap, not a leak): the packaged app used ~225 MB RSS idle
  and ~243 MB after three real agent runs, against 134.6 MB in the earlier soak.
  The difference between the two builds is unexplained; no sample grew
  monotonically and the single 707 MB sample was not reproduced.
- `P316-7`: the tray menu items cannot be reached through the macOS
  accessibility tree, so they cannot be automated on this OS.
- `P314-5` / `P315-6`: no cost estimate is shown because no reliable price source
  is integrated. Deliberate.
- `P314-6`: the secret detector is best effort and the UI says so.
- `P315-5`: new files, deletions and renames are not offered by the apply path.
- `P310-3`: the migration 007 duplicate-history fallback is unit-only.
- All remaining UI and minor items in `docs/technical-debt.md` (126 open rows
  before this phase) keep their status; this phase did not close them.

## What would move this to READY

1. An independent read-only reviewer pass over P3-8 through P3-16 (`P316-1`).
2. A real Windows run of the recovery apply, undo, redo and crash recovery, and a
   real Linux run of the same (`P316-4`, `WIN-2`).
3. A packaged in-window review → preview → apply → undo cycle with recorded
   evidence (`P316-5`).
4. macOS code signing and notarization verification.
