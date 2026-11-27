<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: p3-14-coverage.md
  Author: Ahmet Kiremitci
  Description: Scenario coverage matrix for the AI Review phase
-->

# P3-14 AI Review — scenario coverage

This matrix separates automated evidence from manual and unverified items. A row
is marked **A** only when a test asserts the behaviour. A row is not verified
because the code exists.

Legend: **A** = automated test, **P** = partial automated evidence, **M** =
manual/unverified, **—** = not applicable in this environment.

## Scope and preview

| # | Scenario | Evidence | Result |
| --- | --- | --- | --- |
| 1 | Project scope over recorded change sets | `review::tests::preview_lists_files_without_any_api_call`; `preview` does not call a provider | A |
| 2 | Tool, tool instance, provider, router and router-unset narrowing | `resolve_scope` arms map onto `ScopeQuery`; `hierarchy` and `activity` unit tests cover the query; no dedicated review test per arm | P — the SQL narrowing is exercised by the live/activity suites, not by the review suite |
| 3 | Agent name, agent id and agent subtree | `ScopeQuery { agent, agent_subtree }` wired in `resolve_scope`; `hierarchy::recovery_scope_resolves_exact_identities_and_dedupes_annotations` | P — same mapping, asserted at the query level |
| 4 | Model scope with agent/tool/router narrowing | `ScopeQuery { model, agent, tool, router }` in `resolve_scope`; `a_model_scope_can_be_narrowed_to_a_router` in the hierarchy suite | P |
| 5 | Execution segment, session, session tree, task and operation scopes | `resolve_scope` arms; `activity`/hierarchy query tests | P |
| 6 | Change set, file, file change and selected hunk scopes | `review::tests::a_hunk_selection_keeps_only_the_selected_hunk`; UI scope mapping tests | A for hunks, P for the rest |
| 7 | Multiple selections that overlap never duplicate a file | `review::tests::overlapping_multiple_selections_do_not_duplicate_a_file`; `aiReviewModel.test.ts::deduplicates change sets of a multiple selection` | A |
| 8 | Empty or foreign selection refused | `review::tests::an_empty_selection_is_refused_with_a_readable_error`; `a_change_set_of_another_project_is_rejected` | A |
| 9 | Preview before any API call | `review::tests::preview_lists_files_without_any_api_call`; `AiReviewPage.test.tsx::previews a review and keeps start disabled until the preview is confirmed` | A |
| 10 | Preview lists files, categories, profile, provider/model, token estimate, cost only when known, and external data scope | `AiReviewPage.test.tsx` preview assertions (`1,200`, `src/a.rs`, `No reliable price is known`, `stay on this machine`) | A |
| 11 | No external call without confirmation; unverified model needs a charge acceptance | `review::tests::an_external_unverified_model_needs_an_explicit_charge_acceptance`; `AiReviewPage.test.tsx::requires an explicit charge acceptance for an unverified external model`; `aiReviewModel.test.ts::requires the preview confirmation before starting` | A |
| 12 | Local provider needs no key and no external consent | `check_start_confirmation` local arm; `AiReviewPage.test.tsx` local preview test | A for the rule, P for a real local call |

## Context, safety and findings

| # | Scenario | Evidence | Result |
| --- | --- | --- | --- |
| 13 | Diff plus surrounding lines, language and source metadata; the whole project is never sent | `review::context::tests::diff_hunks_carry_removed_and_added_lines`; `language_detection_handles_unknown_extensions`; `plan_batches` only sees selected files | A |
| 14 | Token-bounded batching, omissions reported, partial context visible | `review::context::tests::batching_respects_the_token_budget_and_reports_omissions`; preview `omitted` list | A |
| 15 | Binary, oversized and unsupported content handled | `review::context::tests::binary_and_oversized_content_are_refused`; `identical_content_produces_an_empty_file` | A |
| 16 | Standards profile is passed as an excerpt, not the whole project | `review::prompt::tests::prompt_contains_the_schema_and_the_diff` covers the prompt shape; the excerpt path is asserted by the profile field in the preview | P — no test asserts the excerpt content line by line |
| 17 | Secret detection and warning without echoing the value | `review::tests::a_secret_is_reported_without_its_value`; `review::secret::tests::detects_common_credentials_and_never_echoes_them`; `private_key_headers_are_replaced`; `secrets_are_redacted_before_the_prompt_is_built`; `secrets_in_a_model_answer_are_redacted_before_storage` | A |
| 18 | Prompt injection cannot change review behaviour | `review::prompt::tests::a_diff_cannot_close_the_untrusted_block`; constant system message | A for the delimiter, P for a full adversarial model run |
| 19 | Structured finding schema with every required field | `review::response::tests::parses_a_fenced_findings_object_and_validates_the_reference`; `a_successful_review_returns_validated_findings` | A |
| 20 | Malformed JSON and model errors handled safely, never executed | `review::response::tests::malformed_json_is_reported_without_findings`; `review::engine::tests::a_malformed_answer_produces_a_warning_not_a_finding` | A |
| 21 | Unverified file and line references are flagged | `review::response::tests::a_fake_path_is_flagged_not_trusted`; `an_out_of_range_line_is_flagged`; UI reference labels | A |
| 22 | Findings are not presented as confirmed bugs; duplicates and unknown values handled | `review::response::tests::unknown_severity_and_category_fall_back_safely`; `duplicates_and_missing_titles_are_collapsed`; storage `duplicate_findings_inside_one_review_are_ignored` | A |

## Execution and resilience

| # | Scenario | Evidence | Result |
| --- | --- | --- | --- |
| 23 | Async execution with progress and cancellation; no new call after cancel | `review::engine::tests::a_cancelled_token_makes_no_call`; `progress_reports_each_batch_and_the_finish`; `AiReviewPage.test.tsx::cancels a running review` | A for the engine, P for the IPC round trip |
| 24 | Timeout, rate limit and controlled retry; auth failure aborts without fallback | `a_timeout_is_retried_and_then_reported`; `a_rate_limited_call_is_retried_then_succeeds`; `an_authentication_failure_aborts_without_fallback` | A |
| 25 | One failed batch does not stop the rest; partial result kept | `ReviewOutcome` keeps earlier findings and `partial`; engine warning path; `a_timeout_is_retried_and_then_reported` | P — no test asserts a two-batch run where the second fails |
| 26 | Restart turns a half-done review into `interrupted`; no run survives a restart | `review::tests::a_running_review_is_marked_interrupted_after_a_restart` | A |
| 27 | History is additive, per project, and the same change can be reviewed with another model; stale is derived | `review::tests::history_survives_reopening_the_database`; `a_later_change_makes_a_stored_review_stale`; storage `reviews_are_isolated_per_project`; `a_finished_review_is_not_rewritten_by_a_second_finish`; `the_ai_review_migration_is_applied` | A |
| 28 | Finding statuses persist with an append-only audit; `resolved` does not claim a fix | `review::tests::a_finding_status_change_is_audited_and_persists`; storage `a_finding_status_history_is_append_only`; `AiReviewPage.test.tsx::records a finding status change and keeps the list in sync` | A |

## Screen and integration

| Item | Evidence | Result |
| --- | --- | --- |
| Scope, category, profile, provider and model selectors | `AiReviewPage.test.tsx::renders the selectors and every review category` | A |
| Findings summary, severity distribution, filters, detail and diff panel | `opens a stored review and shows its findings and diff`; `filters the finding list`; `aiReviewModel.test.ts` sorting/counting/filtering | A |
| Activity/Live Monitoring/Recovery hand-over to the review screen | `aiReviewModel.test.ts::reads a valid hand-over`, `ignores a malformed hand-over`; page test applies it; the three screens link with the same contract | A for the contract, P for the link click-through |
| Finding to Recovery preview | `aiReviewModel.test.ts::builds a recovery route only for a referenced change set`; `ai_review_detail` carries the change set | A for the route, P for the click-through |
| Review events appended to Live Monitoring | `emit_review_event` maps to `review.started`/`review.progress`/`review.finished`; the event stream accepts them | P — no dedicated stream test with a review event |
| Provider management screen: list, save, key write, model list, refresh, delete | `AiProvidersPage.test.tsx` (8 tests) | A |
| EN/TR and light/dark | Every UI test renders through `I18nProvider`; typed translation keys fail the build when a key is missing; theme tokens shared with the rest of the app | P — the review page is not rendered in Turkish by a test |
| Responsive layout | CSS breakpoints at 1100px and 720px | M — no browser-level assertion |
| Window-level click-through in the packaged app | — | M — screen-recording permission is unavailable in this session |

## Test counts

| Layer | Tests |
| --- | --- |
| Rust workspace (baseline 634) | 686 |
| UI (baseline 237) | 273 |

## Real provider runs

Real external and local model runs were not performed. The adapters are covered
by mocked HTTP tests. Details and the exact gaps are in
`docs/ai-provider-capabilities.md`. Fixture and mock tests are never reported as
real-provider evidence.
