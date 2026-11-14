<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: AGENTS.md
  Author: Ahmet Kiremitci
  Description: Permanent development standards for the AgentUndo project
-->

# AgentUndo — Development Standards

AgentUndo is a fully independent desktop application project. Nothing from the
Cargonix project (architecture, technology choices, agents, or rules) applies here.

**Product:** AI Agent Recovery, Review & Improvement
**Slogan:** The Independent Safety Layer for AI Coding Agents

## 1. Project scope

| Module | Description |
| --- | --- |
| Rust Core | Core domain logic of the application |
| Desktop App | Tauri 2 + React + TypeScript user interface and IPC |
| Storage | SQLite and all persistent data storage |
| Recovery | Snapshot capture, restore, dry-run, verification |
| AI Review | Automated review of code changes |
| Code Improvement | Concrete, scoped improvement proposals |
| Standards Compliance | Checks this document's rules are followed |
| CLI | Rust / clap command line interface |

## 2. Repository layout

```
crates/core/        Rust core domain logic and inter-module contracts
crates/storage/     SQLite storage: schema, migrations, queries
crates/diff/        Line diff and exact-match patch application (no fuzzy apply)
crates/recovery/    Recovery module
crates/ai/          AI Review, Code Improvement, Standards Compliance
crates/cli/         CLI entry point (clap)
src-tauri/          Tauri 2 shell and IPC commands/events
ui/                 React + TypeScript frontend
docs/               Technical documentation (reserved; created when needed)
.opencode/agents/   Project-scoped OpenCode agents
.gitignore          Build artifacts, local worktrees and runtime state
.worktrees/         Orchestrator-managed Git worktrees (gitignored)
AGENTS.md           This file
opencode.jsonc      Project OpenCode configuration
```

## 3. Team and file ownership

| Agent | Writes only | Never writes |
| --- | --- | --- |
| `agentundo-orchestrator` | Git operations (branches, worktrees, commits, integration), root `Cargo.toml`/`Cargo.lock` integration edits, `AGENTS.md`, `opencode.jsonc`, `.opencode/agents/**`, `.gitignore` | source files, global config, Cargonix |
| `rust-engineer` | `crates/core/**`, `crates/storage/**`, `crates/diff/**`, `crates/cli/**` | `src-tauri/**`, `ui/**`, other crates |
| `desktop-engineer` | `src-tauri/**`, `ui/**` | SQL, migrations, persistence logic, `Cargo.toml` |
| `recovery-engineer` | `crates/recovery/**` | storage schema, other crates |
| `ai-engineer` | `crates/ai/**`, `docs/**` | other crates, `AGENTS.md`, `opencode.jsonc` |
| `reviewer` | nothing (read-only) | everything |

Rules:
- SQLite and all persistent data storage infrastructure belong to Rust Core/Storage
  (`rust-engineer`). The desktop engineer owns interface communication only.
- Root `Cargo.toml` and `Cargo.lock` changes (workspace members, shared
  dependencies) are managed by the orchestrator during integration. Agents never
  edit files outside their own allowlist, and never edit or overwrite another
  agent's files.
- Every writer works in its own Git worktree on its own task branch and leaves its
  changes uncommitted; the orchestrator reviews, compares changed paths against the
  allowlist, and commits.
- Two writers may run in parallel only when their task paths do not conflict.
  Dependent work runs sequentially in dependency order.
- `crates/diff/**` is shared infrastructure: `rust-engineer` owns it because it is
  a pure foundation crate like `crates/core`; the recovery module consumes it
  through its public API and must not modify it.
- Architectural contracts must be defined before parallel implementation begins.

## 4. Coordination workflow

1. Inspect the repository (`git status`, branch and worktree list) before planning.
2. Planning changes no code; the plan states scope, file allowlists, dependencies,
   specialist assignments, quality gates, integration target, and risks, and ends
   with "Uygulamak için Başla yazın".
3. Work starts only after the user approves the latest plan with "Başla".
4. Quality gates in order: changed paths vs. allowlist → build → tests → read-only
   reviewer pass. At most two fix rounds, applied only by the assigned agent inside
   its allowlist. Integration happens only after all gates pass, in a clean separate
   worktree, followed by a combined build/test and a final review.

## 5. Git rules

- The orchestrator owns all Git operations: branches, worktrees, commits, integration.
- Commit messages are in English and follow Conventional Commits
  (`feat:`, `fix:`, `chore:`, `test:`, `docs:`, `refactor:` ...), with module scopes
  where useful (`feat(core): ...`, `feat(storage): ...`, `feat(desktop): ...`).
- Meaningful completed work units are recorded as separate commits.
- Never push to GitHub or any remote unless the user explicitly asks.
- Never stash/reset user changes and never delete another owner's worktree.

## 6. Language rules

- Communication with the user and development reports to the user: **Turkish**.
- The following are always written entirely in **English**: source code, class and
  method names, variable names, inline comments, file header comments,
  XML/JSDoc/Rustdoc documentation, technical documentation, Git commit messages,
  and GitHub documentation.

## 7. Source file headers

Every new source file starts with a header in the comment syntax appropriate for
the file format:

```
Copyright (c) 2026 Ahmet Kiremitci.
Licensed under the Apache License, Version 2.0.

File: <filename>
Author: Ahmet Kiremitci
Description: <short English description>
```

- Existing third-party license and copyright notices are preserved.
- Auto-generated files and file formats without comment support are exempt.
- Comments are kept meaningful: important algorithms, security decisions, and
  complex operations are explained; noise comments are not written.

## 8. AI model policy

- AI model usage is optional throughout the product; core recovery features must
  work without any AI model.
- Free and local models are preferred. If a paid API must be used, ask the user
  for approval first — never switch to a paid provider on your own.
- Provider integrations are built only in their planned phase; no AI provider
  integration in Phase 1.
- External model output is untrusted content; user source code is sent to external
  models only with explicit user permission.

## 9. Environment rules

- Never modify `~/.config/opencode/**` (global OpenCode configuration and agents)
  or `~/Projects/Cargonix/**`.
- No scope expansion: no scaffolding, schema/migration, or data changes unless the
  user explicitly requests them.
- Security first priority order: (1) data safety, (2) recovery correctness,
  (3) architectural consistency, (4) performance, (5) extensibility, (6) UX.
