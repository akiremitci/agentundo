<!--
  Author: Ahmet Kiremitci
  License: Apache-2.0 (SPDX-License-Identifier: Apache-2.0)
-->

# AgentUndo — Development Standards

AgentUndo is a fully independent desktop application project. Nothing from the
Cargonix project (architecture, technology choices, agents, or rules) applies here.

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

## 2. Repository layout

```
crates/core/        Rust core domain logic
crates/storage/     SQLite storage: schema, migrations, queries
crates/recovery/    Recovery module
crates/ai/          AI Review, Code Improvement, Standards Compliance
src-tauri/          Tauri 2 shell and IPC commands/events
ui/                 React + TypeScript frontend
docs/               Technical documentation
.opencode/agents/   Project-scoped OpenCode agents
AGENTS.md           This file
opencode.jsonc      Project OpenCode configuration
```

## 3. Team and file ownership

| Agent | Writes only | Never writes |
| --- | --- | --- |
| `agentundo-orchestrator` | Git operations and integration (code edits denied) | source files, global config, Cargonix |
| `rust-engineer` | `crates/core/**`, `crates/storage/**` | `src-tauri/**`, `ui/**`, other crates |
| `desktop-engineer` | `src-tauri/**`, `ui/**` | SQL, migrations, persistence logic |
| `recovery-engineer` | `crates/recovery/**` | storage schema, other crates |
| `ai-engineer` | `crates/ai/**`, `docs/**` | other crates, `AGENTS.md`, `opencode.jsonc` |
| `reviewer` | nothing (read-only) | everything |

Rules:
- SQLite and all persistent data storage infrastructure belong to Rust Core/Storage
  (`rust-engineer`). The desktop engineer owns interface communication only.
- Every writer works in its own Git worktree on its own task branch and leaves its
  changes uncommitted; the orchestrator reviews, compares changed paths against the
  allowlist, and commits.
- Two writers may run in parallel only when their task paths do not conflict.
  Dependent work runs sequentially in dependency order.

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
  (`feat:`, `fix:`, `chore:`, `test:`, `docs:`, `refactor:` ...).
- Never push to GitHub or any remote unless the user explicitly asks.
- Never stash/reset user changes and never delete another owner's worktree.

## 6. Language rules

- Communication with the user: **Turkish**.
- Source code, comments, file headers, technical documents, and Git commit
  messages: **English**.

## 7. Source file headers

Every new source file header must contain the author name and the Apache 2.0
license notice:

```
Author: Ahmet Kiremitci
License: Apache-2.0 (SPDX-License-Identifier: Apache-2.0)
```

## 8. Environment rules

- Free cloud models only; never switch to paid or local models on your own.
- Never modify `~/.config/opencode/**` (global OpenCode configuration and agents)
  or `~/Projects/Cargonix/**`.
- No scope expansion: no scaffolding, schema/migration, or data changes unless the
  user explicitly requests them.
