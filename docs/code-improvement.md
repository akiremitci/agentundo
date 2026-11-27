<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: code-improvement.md
  Author: Ahmet Kiremitci
  Description: Code Improvement architecture, proposal contract and safety boundaries
-->

# Code Improvement

Code Improvement turns an already recorded change plus, optionally, recorded AI
Review findings into concrete, reviewed proposals. A proposal is **not** a
change: it becomes a file change only after the user previews the exact target
content and applies it explicitly.

The feature never runs a model answer, never executes a shell command, never
installs a dependency, never writes a migration and never commits.

## Two modes

| Mode | Input | Notes |
| --- | --- | --- |
| Review finding improvement | one or more stored findings | findings of another project are refused |
| Direct code improvement | scope + categories (+ instruction) | no finding reference is accepted |

The mode and the selected findings are validated in the backend, not only in the
screen.

## Scope

The improvement resolver reuses the AI Review scope resolver, so the same
vocabulary applies: project, tool, tool instance, agent, agent subtree, provider,
router, model, execution segment, session, session tree, task, operation, change
set, file and selected hunks. Overlapping scopes are merged by change set and
path, so a file is never sent twice. Every change set is checked against the
requested project, and the number of files is capped.

Files are read from the project root through the same anchored path check used
for recovery: absolute paths, `..`, symlinks and files that resolve outside the
project are refused. Binary, empty and over-limit files are reported as omitted
context instead of being sent.

## Data flow

```
improvement_preview (no provider call)
  resolve_scope ──► selected change sets and hunk filters
  read_project_file ──► exact current bytes + base hash
  build_improvement_file ──► bounded text input with attribution and findings
  plan_batches ──► token-bounded batches + omitted context
        │
        ▼
improvement_start (after preview confirmation)
  fixed system message + untrusted file/findings blocks
  secret redaction of file content and findings
        │
        ▼
provider adapter ──► JSON proposals ──► strict parser
        │
        ▼
improvement_proposals (SQLite, migration 015)
        │
        ▼
improvement_apply_preview ──► exact target bytes, hashes and diffs
        │
        ▼
recovery engine ──► compare-and-swap, journal, rollback, safety snapshot
        │
        ▼
recorded change set attributed to AgentUndo (tool `agentundo`, source
`code_improvement`)
```

## Proposal contract

Every stored proposal carries: proposal id, owning session, related finding ids,
category, title, explanation, expected improvement, risk level, file path, base
content hash, proposed content hash, unified-style diff, exact hunks, validation
status and validation error, producing model and creation time. The user decision
is a separate append-only status lifecycle (`open` → `accepted` / `rejected`).

A model answer is parsed as JSON and never executed. The parser rejects:

- a path that was not sent in that batch;
- a fabricated or mismatched base hash;
- a malformed answer or an unknown category;
- a hunk whose removed lines and context do not occur exactly once in the base
  content, that overlaps another hunk, or that cannot be applied.

Secrets recognised in the answer are redacted before storage.

## Two lifecycles

Generation and application are deliberately separate:

- generation creates a session, sends batches async, stores proposals, and ends
  in `completed`, `partial`, `failed`, `cancelled` or (after restart)
  `interrupted`;
- application creates an `applying` row, writes through the recovery engine, and
  ends as `applied`, `conflict`, `rolled_back`, `failed` or `interrupted`.

An unapplied proposal is never counted as a source change. A stale proposal is
refused at apply time: the base hash must still match the file on disk, and the
apply selection is bound to a fingerprint of the exact target hashes previewed.

## Safety boundaries

- No file write without an explicit `confirm` on a previously previewed
  selection.
- Apply is refused when the file, the selection or the fingerprint changed after
  the preview.
- New files, deletions and renames are not offered by this feature; a proposal
  can only replace exact existing text.
- Shell, package, dependency, migration, git and external configuration actions
  are not performed and are not reported as done.
- A model response cannot widen the file scope, change the categories or bypass
  the confirmation rules.
- API keys stay in the OS keychain. No key is stored in SQLite.

## Live monitoring events

The backend emits `improvement.generation_started`,
`improvement.proposal_generated`, `improvement.generation_completed`,
`improvement.generation_cancelled`, `improvement.generation_failed`,
`improvement.proposal_approved`, `improvement.proposal_rejected`,
`improvement.applied`, `improvement.conflict`, `improvement.undone` and
`improvement.redone`. A proposal event describes a suggestion; only `applied`
describes a file change, and it names the recorded change set.

## History and navigation

Sessions, proposals, decisions, applications, applied files and finding links are
stored in additive tables (migration 015); existing rows are never rewritten.
The screen can be opened from AI Review (with the finding preselected), from
Recovery, Activity, Live Monitoring and Standards Compliance with an appropriate
project scope. Navigation only prefills a request; it never starts a generation
or an apply.

## Known limitations

- Real provider evidence is still open (`P314-2`): all P3-15 tests use mock or
  local fixture adapters.
- Secret detection is best effort (`P314-6`); redaction is not a guarantee.
- No reliable price source exists, so `estimated_cost` is stored as `null`
  (`P314-5`).
- The independent read-only reviewer gate remains open (`P315-1`).
- Existing P3-8…P3-14 open items are not closed by this phase.
