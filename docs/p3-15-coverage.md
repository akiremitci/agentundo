<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: p3-15-coverage.md
  Author: Ahmet Kiremitci
  Description: Required P3-15 scenarios mapped to automated tests
-->

# P3-15 coverage matrix

This matrix maps the 35 required Code Improvement scenarios to automated tests.
"Fixture" means a mock provider or a temporary project directory; it is not
real-provider evidence. Real-provider work stays open as `P314-2`, and the
independent reviewer gate as `P315-1`.

## Rust: improvement generation

| # | Scenario | Test |
| --- | --- | --- |
| 1 | A valid answer becomes one anchored proposal | `improvement::engine::tests::a_valid_answer_becomes_one_proposal` |
| 2 | A transient provider failure is retried with the same model | `improvement::engine::tests::a_transient_failure_is_retried_with_the_same_model` |
| 3 | An auth failure is fatal and not retried | `improvement::engine::tests::an_auth_failure_is_fatal_and_not_retried` |
| 4 | Cancellation before the first call makes no request | `improvement::engine::tests::cancellation_before_the_first_call_makes_no_request` |
| 5 | A failed batch keeps earlier proposals (partial result) | `improvement::engine::tests::a_failed_batch_keeps_the_earlier_proposals` |
| 6 | A fabricated path is rejected | `improvement::response::tests::a_fabricated_path_is_rejected` |
| 7 | A hunk that does not anchor is rejected | `improvement::response::tests::a_hunk_that_does_not_anchor_is_rejected` |
| 8 | Secrets in a proposal are redacted before storage | `improvement::response::tests::secrets_in_a_proposal_are_redacted` |
| 9 | File secrets are redacted before the prompt is built | `improvement::prompt::tests::file_secrets_are_redacted_before_the_prompt_is_built` |
| 10 | A file cannot close an untrusted block | `improvement::prompt::tests::a_file_cannot_close_the_untrusted_block` |
| 11 | A custom instruction cannot close its block | `improvement::prompt::tests::an_instruction_cannot_close_its_block` |
| 12 | The prompt carries the fixed schema and the file | `improvement::prompt::tests::prompt_contains_the_schema_and_the_file` |

## Rust: storage lifecycle

| # | Scenario | Test |
| --- | --- | --- |
| 13 | Sessions and proposals survive reopening; duplicate anchored proposals collapse | `improvement::tests::a_session_and_its_proposals_survive_reopening_the_schema` |
| 14 | Proposal status changes are appended, never rewritten | `improvement::tests::proposal_status_changes_are_appended_and_never_rewritten` |
| 15 | An application is `applying` until it finishes | `improvement::tests::an_application_is_recorded_as_applying_until_it_finishes` |
| 16 | Sessions left running become `interrupted` | `improvement::tests::sessions_left_running_become_interrupted` |
| 17 | Unknown categories and statuses are refused | `improvement::tests::invalid_category_and_status_are_refused` |
| 18 | Migration 015 is additive and registered | `migrations::tests::migrations_are_contiguous_starting_at_one` and `migrations::tests::applying_migrations_records_the_latest_version` |

## Rust: desktop apply and recovery

| # | Scenario | Test |
| --- | --- | --- |
| 19 | Apply records a change set that undoes and redoes | `improvement::tests::an_applied_improvement_is_a_change_set_that_undoes_and_redoes` |
| 20 | A stale proposal is refused before any write | `improvement::tests::a_stale_proposal_is_refused_before_anything_is_written` |
| 21 | A tampered hunk does not apply | `improvement::tests::a_tampered_hunk_does_not_apply` |
| 22 | Path traversal and symlinks are refused | `improvement::tests::path_traversal_and_symlinks_are_refused` |
| 23 | A preview lists files without any API call | `improvement::tests::a_preview_lists_files_without_any_api_call` |
| 24 | Finding mode requires findings; direct mode rejects them | `improvement::tests::a_finding_mode_requires_findings_and_a_direct_mode_rejects_them` |
| 25 | An apply selection is bound to the previewed fingerprint | `improvement::tests::a_start_requires_the_exact_previewed_fingerprint` |
| 26 | The apply path writes through the recovery engine, not directly | `an_applied_improvement_is_a_change_set_that_undoes_and_redoes` (asserts journal/apply result and change set attribution) |
| 26a | A conflict after the preview writes nothing; both files stay byte for byte | `improvement::tests::a_conflict_after_the_preview_writes_nothing_and_keeps_every_byte` |
| 26b | An apply touches only the selected file; an unrelated file stays byte for byte | `improvement::tests::an_apply_touches_only_the_selected_file_byte_for_byte` |

## UI: review and apply flow

| # | Scenario | Test |
| --- | --- | --- |
| 27 | Preview shows files, tokens and unknown cost without starting | `CodeImprovementPage.test.tsx` — previews files and tokens without calling a model |
| 28 | Start requires the preview confirmation | `CodeImprovementPage.test.tsx` — requires the preview confirmation before starting |
| 29 | An unverified external model requires charge acceptance | `CodeImprovementPage.test.tsx` — asks for charge acceptance for an unverified external model |
| 30 | Apply preview is required and explicitly confirmed | `CodeImprovementPage.test.tsx` — previews the exact diffs and applies only after confirmation |
| 31 | A conflict is reported as "nothing was written" | `CodeImprovementPage.test.tsx` — shows a conflict without writing anything |
| 32 | Undo and redo go through the recovery plan and confirmation | `CodeImprovementPage.test.tsx` — plans and applies an undo through the recovery contract |
| 33 | A finding opens the screen with the finding preselected | `CodeImprovementPage.test.tsx` — opens a finding improvement with the finding preselected |
| 34 | Navigation reaches the section from the shell | `App.test.tsx` — navigates to every section through the sidebar |
| 35 | Stored improvement history can be opened again | `CodeImprovementPage.test.tsx` — the session detail drives proposals and applications |

## Not covered by these tests

- Real provider/Ollama requests: mock adapters only (`P314-2`).
- Packaged macOS click-through and screenshots (`P314-3`, `P315-3`).
- Independent read-only review (`P315-1`).
- Price and cost estimation with a trusted source (`P314-5`).
- Exhaustive secret detection (`P314-6`).
