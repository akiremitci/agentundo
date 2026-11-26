# Hierarchical Tracking and Selective Recovery

This document describes the P3-12 hierarchy and the safety rules a selective
undo or redo follows. It records facts produced by the existing recording paths;
it never invents attribution.

## Data source

The hierarchy is a read-only projection of the recorded tables:

- `change_sets`, `operations`, `sessions` and `file_changes` hold the record.
- `tools`, `tool_instances`, `agents` and `execution_segments` hold identities.
- `change_set_annotations` links a revision that the built-in watcher recorded
  first to the tool run that an adapter later proved.

`change_set_id` is unique in `change_set_annotations`, so an annotated revision
is counted once. The annotation never creates a second change set and never
overwrites an operation column; each effective field is `COALESCE(annotation,
operation)`. This is what keeps a watcher revision from being applied twice.

## Tree levels

`tool -> agent -> provider/model/router -> execution segment -> change set`.

Each level is loaded only when it is expanded (`SqliteHierarchyRepository`),
and change set leaves are paginated. Aggregates are computed in SQL: sessions,
segments, operations, change sets, files, insertions and deletions, first and
last activity. Insertions and deletions are computed from the exact recorded
bytes when the change is observed. A legacy or binary record has no counts; the
node reports `lineStatsComplete = false` instead of estimating from file size.

An identity the tool never reported is grouped under a stable `unknown` key
with an explicit label. It is never merged into a real tool, agent or model.

## Selection scopes

The recovery engine resolves a `Selection` to change set ids inside one
project. New scopes are identity based:

`Tool`, `ToolInstance`, `AgentId`, `AgentSubtree`, `Provider`, `Router`,
`Model` (optionally narrowed to one agent or tool), `ExecutionSegment`,
`FileChange` and `Multiple`.

`Multiple` resolves every entry with the same project boundary, merges the
results and deduplicates by change set id, so a revision reached through several
selections is applied once.

## Safety

Planning is unchanged in principle: for every target file the engine compares
the current content hash with the recorded hash of that side of the change. A
mismatch is a conflict. A conflicted file is kept, and an explicit
"restore anyway" stores a safety snapshot first. A conflicted delete is never
carried out.

The plan carries a fingerprint (`scope + actions + direction`). Apply refuses a
fingerprint mismatch before taking the lock or writing anything, which rejects a
preview that went stale while it was shown.

Other agents' files and manual edits are preserved by construction: they are
not part of the resolved change sets, or they turn the target file into a
conflict that is not overwritten.

## Hunk level merge

When the current content no longer matches the recorded start state, the plan
offers a per-hunk view instead of immediately blocking the file. The merge is
conservative:

- A hunk is `Safe` only when its anchor is a unique exact match under a tiered
  search (before + expected + after, then before + expected, expected + after,
  expected). A repeated anchor is `Ambiguous`; a missing one is `Missing`.
- Selected hunk ranges must not overlap, and two insertions may not target the
  same line; such a selection is `Overlapping`.
- Binary content (any NUL byte) is never merged.
- A missing recorded snapshot disables merging.

Only safe hunks are selectable. Unsafe hunks stay visible with their reason, and
a file whose hunks are all unsafe keeps the established file level conflict, so
the conflict options (`keep_current`, `restore_anyway`, `abort`) still work.

The merged content produces the plan's `target_hash`, so the plan fingerprint
covers the hunk selection. Apply recomputes the merge and refuses the plan when
the result no longer matches that hash, which keeps the reviewed preview and the
applied bytes identical.

A line based merge proves that untouched regions are preserved byte for byte,
but it does not guarantee general textual merge semantics; the recovery screen
states this beside the hunk selection.

### Partial operations

A plan that applies only some hunks of a change set is journaled with
`partial = 1` and its exact `(path, hunk index)` rows in
`recovery_hunk_selections`. The hierarchy then keeps the leaf undoable and marks
it `partiallyUndone`; it is never presented as fully undone. A later redo of the
same scope loads those rows and replays exactly that selection. Guessing the
selection from the current content would either widen the redo or silently skip
a hunk, so the journal is the only source.

The measurement of the 21 mandatory scenarios is in
[P3-12 Scenario Coverage](p3-12-coverage.md).

## Tree filters

Filtering an identity uses the explicit `unknown` sentinel, and the backend
translates it to `IS NULL` for tool, agent, provider, model and router. An
unreported identity is a real group and never means "any": omitting the filter
would widen a recovery scope to sibling groups of another identity. A model
scope carries the same rule through `routerUnset`, which is mutually exclusive
with a router name.
