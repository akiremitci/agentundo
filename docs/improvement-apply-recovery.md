<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: improvement-apply-recovery.md
  Author: Ahmet Kiremitci
  Description: Safe improvement application and its relationship to Recovery
-->

# Improvement application and Recovery

Code Improvement does not have its own file writer. An applied improvement is a
normal recovery write, and the result is recorded as a normal change set. That is
what makes improvement undo and redo use the same checks as any other restore.

## Apply path

`improvement_apply_preview` computes, for every selected proposal:

1. the exact current bytes and hash of the file;
2. the exact target bytes produced by `apply_text_hunks` from the selected hunks;
3. the target hash and a unified-style diff.

The preview returns a fingerprint over `path:baseHash:targetHash` of every file.
Nothing is written by the preview.

`improvement_apply` repeats the same computation and refuses to continue when:

- the selection fingerprint differs from the previewed one;
- a proposal belongs to another session, was rejected, or is not validated;
- the base hash of a proposal differs from the file on disk;
- two proposals of one file were anchored to different base versions;
- a hunk no longer anchors exactly;
- the selected hunks would not change the file.

When these checks pass, the target content is stored as a snapshot, the current
content is stored as the expected snapshot, and a normal `UndoPlan` is built with
`FileActionType::Restore` per file. The plan runs through
`RecoveryEngine::apply_undo`, so it gets the same compare-and-swap, journal
entries, rollback and safety snapshot as the Recovery screen.

The watcher is suppressed for the duration of the write, so the improvement is
not also recorded as an unknown-agent watcher change.

## Recorded change set

After the engine reports `Applied`, the applied files are recorded as one change
set:

- tool: `agentundo` (display name `AgentUndo`);
- operation source: `code_improvement`;
- provider label and the model actually reported by the provider (or the
  requested model when the provider did not report one);
- session external reference: `code-improvement:<applicationId>`;
- attribution source `code-improvement`, confidence `reported`.

The first author of the original change is never attributed to the improvement.
If the change set cannot be recorded, the outcome is reported as `failed`; the
files are not claimed as a recorded improvement. The change set is one operation,
so recovery sees exactly one unit.

## Undo and redo

`improvement_change_plan` loads the applied change set and builds a normal undo
or redo plan through the recovery engine. `improvement_change_apply` requires the
exact plan fingerprint and an explicit confirmation, then calls
`apply_undo`/`apply_redo` with the same options the Recovery screen uses
(`allow_restore_anyway: false`, no overrides, expected fingerprint).

Consequences:

- the P3-12 conflict, per-file resolution, journal and rollback rules apply
  unchanged;
- a modified file produces a conflict instead of an overwrite;
- undo/redo never edits a proposal; it only restores recorded snapshots;
- a second change after the improvement is handled as drift, exactly like any
  other recovery selection.

## Restart safety

At startup `improvement::initialise` marks sessions that were still running as
`interrupted` and finishes applications that were still `applying`. An
application whose files were written but whose change set was not recorded is
reported as interrupted/failed instead of appearing as a successful improvement.
