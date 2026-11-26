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
