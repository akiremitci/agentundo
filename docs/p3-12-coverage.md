<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: p3-12-coverage.md
  Author: Ahmet Kiremitci
  Description: Coverage matrix for the P3-12 mandatory scenarios
-->

# P3-12 Scenario Coverage

This matrix maps the 21 mandatory P3-12 scenarios to the automated test that
proves them. Every test below exists in the repository and is run by
`cargo test --workspace` or `npm test`. No scenario is covered twice, so a
failure points at exactly one behaviour.

| # | Scenario | Test |
| --- | --- | --- |
| 1 | Two agents changed disjoint regions of one file; one agent's hunks are undone while the other agent's lines stay byte for byte | `agentundo-diff` unit test `tests::selected_hunks_revert_one_agent_without_touching_another` (`crates/diff/src/lib.rs`) |
| 2 | A manual edit made after both agents survives a hunk level undo and redo | `agentundo-recovery` integration test `one_agents_hunk_is_undone_while_another_agents_and_a_manual_edit_stay` (`crates/recovery/tests/hunk_merge.rs`) |
| 3 | The user selects one hunk of a multi-hunk change set; only that hunk is applied | `selecting_one_hunk_of_a_change_set_applies_only_that_hunk` (`crates/recovery/tests/hunk_merge.rs`) |
| 4 | A repeated anchor makes a hunk ambiguous; it is reported, never guessed | `tests::ambiguous_hunks_are_reported_not_guessed` (`crates/diff/src/lib.rs`) |
| 5 | Recorded lines are missing from the file; the hunk is refused instead of forced | `tests::missing_recorded_lines_are_not_forced` (`crates/diff/src/lib.rs`) |
| 6 | Two selected hunks cover the same line; they are not offered together | `tests::overlapping_hunks_are_not_offered_together` (`crates/diff/src/lib.rs`) |
| 7 | Two agents changed the same lines; the file stays untouched and the conflict is reported | `overlapping_agent_changes_keep_the_file_and_report_a_conflict` (`crates/recovery/tests/hunk_merge.rs`) |
| 8 | A redo after the user rewrote the same lines is refused and the user content stays | `redo_after_a_new_manual_edit_of_the_same_lines_is_refused` (`crates/recovery/tests/hunk_merge.rs`) |
| 9 | Binary content is never line-merged | `binary_files_are_never_line_merged` (`crates/recovery/tests/hunk_merge.rs`) |
| 10 | A missing recorded snapshot falls back to a file level conflict | `a_missing_recorded_snapshot_falls_back_to_a_conflict` (`crates/recovery/tests/hunk_merge.rs`) |
| 11 | Two models of the same agent in one file are merged independently | `two_models_of_the_same_agent_are_merged_independently` (`crates/recovery/tests/hunk_merge.rs`) |
| 12 | A partial undo is persisted as partial and a redo replays exactly its hunks | `a_partial_undo_is_persisted_and_a_redo_replays_only_its_hunks` (`crates/recovery/tests/hunk_merge.rs`) |
| 13 | A reported router scope selects only that router | `a_router_scope_selects_only_that_router` (`crates/recovery/tests/hierarchical.rs`) |
| 14 | An unknown router scope filters with `router IS NULL`, never widening | `an_unknown_router_scope_filters_with_is_null_instead_of_widening` (`crates/recovery/tests/hierarchical.rs`) |
| 15 | An unfiltered project scope still selects every router | `an_unfiltered_project_scope_still_selects_every_router` (`crates/recovery/tests/hierarchical.rs`) |
| 16 | A model scope is narrowed by agent and router, including the unset sentinel | `a_model_scope_can_be_narrowed_to_a_router` (`crates/recovery/tests/hierarchical.rs`) |
| 17 | A router reported by an annotation is its own scope | `a_router_reported_by_an_annotation_is_its_own_scope` (`crates/recovery/tests/hierarchical.rs`) |
| 18 | A tool scope covers every agent once and `Multiple` dedupes change sets | `a_tool_scope_covers_every_agent_once_and_multiple_dedupes` (`crates/recovery/tests/hierarchical.rs`) |
| 19 | An agent undo preserves another agent's files | `an_agent_undo_preserves_another_agents_files` (`crates/recovery/tests/hierarchical.rs`) |
| 20 | Another agent's later edit blocks the undo instead of being overwritten | `another_agents_later_edit_blocks_the_undo_instead_of_overwriting_it` (`crates/recovery/tests/hierarchical.rs`) |
| 21 | Tree identity, router and date filters narrow the result; branch selection, partial selection and side-by-side request sentinels are mapped | `tree_filters_narrow_by_identity_router_and_date` (`crates/recovery/tests/hierarchical.rs`), supported by `treeSelectionState`/`descendantKeys` and `treeChildRequest` tests in `ui/src/pages/recoveryTreeModel.test.ts` |

## Not covered by automated tests

These items are not false-positives of the matrix; they are explicit limits.

- **Live Tauri click-through (P312-4):** expand, search and multi-select in a
  packaged window are not automated. The UI helpers are covered, and the macOS
  runtime check exercises plan and apply through the engine.
- **Large-data performance:** the tree is paginated and lazily loaded, but no
  benchmark asserts a latency budget.
- **Independent review (P312-1):** no independent read-only reviewer is
  available in this environment, so this close-out is not reported as
  independently reviewed.

## Hunk support matrix

| Situation | Behaviour |
| --- | --- |
| Current content equals the recorded start state | Ordinary file restore; the per-hunk view reproduces the target byte for byte |
| Current content drifted, every selected hunk has a unique exact anchor and the ranges do not overlap | Only the selected hunks are applied; every other byte is preserved |
| A hunk anchor repeats or is missing | Hunk is `Missing`/`Ambiguous`; it cannot be selected and the file level conflict is kept |
| Selected hunk ranges overlap, or two insertions target the same line | `Overlapping`; the hunks are not offered together |
| Recorded snapshot is unavailable | No merge; file level conflict |
| Content contains a NUL byte on either side | No merge; file level conflict |
| User selects no hunk | The file is kept unchanged and the plan reports it |
| Only some hunks of a change set are applied | The operation is journaled as partial with its exact hunk selection; the change set stays undoable and is not shown as fully undone |
| Redo of a partial undo | Replays exactly the recorded hunk selection; a full replay is never guessed from the current content |
| Plan reviewed, then file changes before apply | The merge is recomputed, its hash must equal the planned `target_hash`, otherwise the whole plan is refused as stale |

A hunk level merge is a line based merge. It proves that untouched regions are
preserved byte for byte, but it does not claim general textual merge semantics;
the UI states this beside the hunk selection.
