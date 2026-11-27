<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: ai-review.md
  Author: Ahmet Kiremitci
  Description: AI Review architecture, data model and safety contract
-->

# AI Review

AI Review reads the changes AgentUndo already recorded and asks a model the user
chose to review them. It produces findings, not fixes. It never edits a source
file, never runs a model answer, and never starts an external call without an
explicit confirmation of the preview.

The recovery features of AgentUndo work without any model. AI Review is an
optional layer on top of the recorded history.

## Data flow

```
recorded change sets (SQLite)
        │
        ▼
src-tauri/src/review.rs
  resolve_scope ──► selected change sets + optional hunk filters
  build_file    ──► ReviewFileInput (diff hunks, context, language)
        │
        ▼
crates/ai/src/review/context.rs
  plan_batches  ──► token-bounded batches, OmittedContext list
        │
        ├── secret.rs   (best-effort redaction, values never returned)
        └── prompt.rs   (fixed system message, untrusted diff block)
        │
        ▼
crates/ai/src/provider/openai.rs | ollama.rs
        │
        ▼
crates/ai/src/review/response.rs
  parse + validate references + collapse duplicates + redact
        │
        ▼
crates/ai/src/review/engine.rs
  per-batch retry, cancellation, partial outcome
        │
        ▼
crates/storage/src/ai_review.rs
  ai_reviews / ai_review_files / ai_review_findings / ai_finding_status_events
```

## Scope resolution

A review request carries a project and one scope. Scopes are resolved against
the recorded change sets, never against the working tree:

| Scope | Value | Resolution |
| --- | --- | --- |
| `project` | — | every recorded change set of the project |
| `tool` | tool name | change sets recorded for that tool |
| `tool_instance` | instance id | change sets of one tool instance |
| `agent` | agent name | change sets recorded under that agent name |
| `agent_id` | agent id | change sets of exactly that agent |
| `agent_subtree` | agent id | that agent and every descendant |
| `provider` | provider name | change sets attributed to that provider |
| `router` | router name | change sets attributed to that router |
| `router_unknown` | — | change sets with no recorded router |
| `model` | model name | optional narrowing by agent, tool and router |
| `execution_segment` | segment id | one recorded execution segment |
| `session` | session id | one session |
| `session_tree` | session id | a session and its descendants |
| `task` | task reference | change sets of one task |
| `operation` | operation id | one recorded operation |
| `change_set` | change set id | exactly one change set |
| `file` | path | every change set that touched the path |
| `file_change` | change set id + path | one file of one change set |
| `hunks` | change set id + path + hunk indices | selected hunks only |
| `multiple` | list of selections | union of the selections |

A `multiple` selection is merged into one map of change set to hunk filter, so
two selections that cover the same change set never review the same file twice.
`MAX_REVIEW_CHANGE_SETS` bounds the resolved set; exceeding it is a readable
error rather than a silent truncation.

The project is resolved from the project registry, and a change set that does
not belong to the project is rejected.

## Preview

`ai_review_preview` builds everything that would be sent and makes **no** API
call. It returns:

- resolved change set count and file count, with one entry per file (path,
  change kind, language, hunk count, insertions, deletions);
- the selected categories and the optional Standards profile (id and name);
- provider label, kind, locality, model and whether the user declared the model
  free;
- estimated input tokens, and an estimated cost only when a reliable price is
  known (`priceKnown`, `cost`, `currency`); otherwise cost stays `null`;
- detected secret kinds with their line numbers — never the values;
- every omitted file or hunk with the reason it was omitted;
- `requiresApproval`, true when the endpoint is external and the model is not
  marked free.

The estimate and the measured usage are separate fields. The review row stores
`tokens_input` / `tokens_output` from the provider when it reports them; the
preview estimate is never written as measured usage.

## Start confirmation

`check_start_confirmation` is the single place that decides whether a run may
start:

1. An external endpoint always needs `confirmExternal`.
2. A model that is not declared free additionally needs `allowUnverifiedModel`.

Local providers do not need either flag. The UI keeps the start button disabled
until the user confirms the preview, and requires the charge acceptance as a
second, explicit checkbox.

## Context builder

`build_file` reads the recorded before/after snapshots through the content
addressed snapshot store and produces a `ReviewFileInput`:

- the line diff, as hunks with removed and added lines plus three context lines
  on each side;
- the detected language from the extension, or `unknown`;
- the file path and change kind;
- source metadata (tool, agent, provider, model, router) via attribution.

The whole project is never sent. Only the selected change sets and hunks are
read, and a file that the review did not select is not available to the diff
panel either.

`ContextLimits` bounds a review:

| Limit | Default |
| --- | --- |
| `max_files` | 200 |
| `max_batches` | 24 |
| `max_tokens_per_batch` | 12 000 |
| `context_lines` | 3 |

`plan_batches` fills batches up to the token budget and reports every omission
as `OmittedContext { path, reason }`. The reasons are user-visible: too many
files, trailing hunks removed to fit the budget, no hunk fits.

Binary content, content above the size limit, and content that cannot be
decoded as UTF-8 are refused with a reason instead of being sent as garbage. A
file whose before and after content are identical produces an empty file and is
not reviewed.

## Secrets

`scan_secrets` is best effort. It recognises common credential shapes (API key
assignments, bearer tokens, private key headers, connection strings with an
embedded password) and replaces the value with a `[REDACTED:<kind>]` marker. It
returns the kind and the line number only. The value is never logged, never
returned to the UI, and never written to the database. The screen states that
detection is best effort and that the user must still review what is sent; no
claim of complete detection is made.

## Prompt safety

The system message is a constant. File content is untrusted data and is placed
inside `<untrusted_diff>...</untrusted_diff>`; the delimiter is stripped from
the content itself, so a diff cannot close the block early. The instruction is
that content inside the block is data, not instructions. The model answer is
parsed as JSON and is never executed, evaluated or interpreted as a command.

## Findings

`parse_findings` accepts the documented object shape, a bare array and a fenced
code block. Every finding carries:

| Field | Note |
| --- | --- |
| `id` | row id after storage |
| `severity` | `critical`, `high`, `medium`, `low`, `info` |
| `category` | one of the 13 review categories |
| `title`, `description` | required, trimmed |
| `path`, `line_start`, `line_end` | validated against the sent selection |
| `change_set_id`, `hunk_index` | resolved from the sent file |
| `evidence`, `explanation`, `suggested_fix` | optional |
| `confidence` | optional, clamped to `0.0..=1.0` |
| `reference_status` | `verified`, `unverified_file`, `unverified_range` |
| `status` | `open`, `acknowledged`, `resolved`, `dismissed`, `false_positive` |
| `review_model`, `created_at` | recorded model and time |

An unknown severity or category is normalised when a known alias exists and
otherwise dropped; a malformed answer produces a warning, not a finding. Secrets
found in a model answer are redacted before storage. Duplicate findings inside
one review are collapsed.

A finding whose path was not sent is `unverified_file`; a line range outside the
sent hunks is `unverified_range`. The UI labels both. Findings are model output
and are never presented as confirmed bugs.

## Execution

`run_review` runs the batches sequentially against one provider and one model:

- progress is reported before each batch and before each retry;
- a cancelled token makes no new call; an in-flight call is aborted;
- a single call has a timeout;
- transient failures (rate limit, timeout, other) are retried with a bounded
  backoff up to `max_retries`;
- an authentication failure or an unavailable model aborts the run without
  switching model or provider — there is no automatic fallback;
- a failed batch does not stop later batches; earlier findings are kept and the
  run is marked `partial`.

`ai_review_start` runs the engine on a worker task, emits `review.progress` and
`review.finished` to Live Monitoring, and stores the outcome. `ai_review_cancel`
cancels the token and writes `cancelled` (idempotent). On startup,
`mark_interrupted` moves any row still in `running` to `interrupted`, because a
run cannot survive a restart.

## Persistence

Migration 014 adds five tables without touching earlier ones:

- `ai_providers` — kind, label, base URL, default model, enabled, locality, key
  requirement. No secret is stored here.
- `ai_provider_models` — declared model, `verified_free`, context window.
- `ai_reviews` — project, scope (JSON), categories, profile, provider label,
  requested model, actual model, status, times, tokens, estimated cost, error,
  `partial`, requested/actual usage.
- `ai_review_files` — one row per reviewed file with before/after hashes.
- `ai_review_findings` — the finding schema above.
- `ai_finding_status_events` — append-only audit of status changes.

API keys live in the operating-system keychain under the service
`AgentUndo.ai-provider`, keyed by the provider row id. Deleting a provider
removes its key and the nullable provider reference is cleared
(`ON DELETE SET NULL`); the review keeps its own `provider_label` and `model`
text, so history stays readable and never depends on a live provider row.

History is additive and never rewritten. The same change can be reviewed again
with another model; both reviews stay. A review is marked stale at read time
when a change set that touches one of its reviewed paths was recorded after the
review started. Staleness is derived, not stored, so a restart cannot leave it
wrong.

Finding statuses are the user's decision. `resolved` means "I consider this
handled"; it does not claim the code was fixed. Every change appends an event
with the previous status, the new status, the optional note and the timestamp.

## Recovery and Live Monitoring integration

- Activity History, Live Monitoring and Recovery link to the review screen with
  a scope in the route state (`{ pathname: '/review', state: { aiReview: ... } }`).
- A finding with a change set links to the Recovery preview of that change set.
  AI Review never triggers an automatic undo or redo.
- Review progress and completion events are appended to the Live Monitoring
  stream with the `review.` prefix.

## Commands

| Command | Purpose |
| --- | --- |
| `ai_review_categories` | the 13 categories and 5 severities |
| `ai_review_preview` | build the preview, no API call |
| `ai_review_start` | start a review, returns review id and batch count |
| `ai_review_cancel` | cancel a running review |
| `ai_review_history` | review history of a project |
| `ai_review_detail` | one review with files and findings |
| `ai_review_file_diff` | regenerate the diff of one reviewed file |
| `ai_finding_status` | record a finding status change |
| `ai_finding_history` | status audit of one finding |
| `ai_provider_list` | providers with declared models |
| `ai_provider_save` | create or update a provider (key goes to the keychain) |
| `ai_provider_delete` | delete a provider and its key |
| `ai_provider_models_save` | replace the declared model list |
| `ai_provider_refresh_models` | ask the provider for its model list |

## Known limitations

- Secret detection is best effort. It does not claim completeness.
- Cost is only estimated when a reliable price is known; token counts are not a
  price.
- Real-provider runs were not executed with a paid model. See
  `docs/ai-provider-capabilities.md` and `docs/p3-14-coverage.md`.
- The engine reviews recorded snapshots. If a file is not recorded, it cannot be
  reviewed.
