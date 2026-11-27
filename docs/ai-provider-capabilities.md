<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: ai-provider-capabilities.md
  Author: Ahmet Kiremitci
  Description: AI review provider and model capability report for P3-14
-->

# AI Review — provider and model capability report

This report separates what the code implements from what was actually exercised
against a real service. Real-service runs are listed only when they happened;
"implemented" is not reported as "verified".

## Adapters

| Kind | Adapter | Transport | Model listing | Usage reporting | Key storage |
| --- | --- | --- | --- | --- | --- |
| `ollama` | `OllamaProvider` (existing) | local HTTP, `/api/chat` | yes | yes when reported | none |
| `openai-compatible` | `OpenAiCompatibleProvider` | `POST /chat/completions`, `GET /models` | yes | `usage.prompt_tokens` / `completion_tokens` | OS keychain |
| `openrouter` | `OpenAiCompatibleProvider` (`OpenAiKind::OpenRouter`) | same OpenAI-compatible wire format | yes | same | OS keychain |

Both external kinds share one adapter because OpenRouter exposes the
OpenAI-compatible wire format. The kind is stored separately so the UI can show
the right label and so the endpoint defaults can differ.

Capabilities the adapter reports:

- `supports_streaming: true` — the review engine does not stream; it waits for
  one complete answer per batch so a partial answer is never parsed as JSON.
- `supports_json_mode: true` — the request asks for `response_format:
  json_object`; a provider that ignores it still works because the parser also
  accepts a fenced block and a bare array.
- `max_output_tokens: 8192`, `max_context_tokens` from the provider
  configuration.
- `is_local` is `true` only for an `openai-compatible` base URL whose host is
  `localhost`, `127.0.0.1` or `::1`. The flag is advisory; the confirmation rule
  uses the stored provider locality and always requires `confirmExternal` for an
  external endpoint.

## Locality and confirmation

| Provider locality | Model marked free | Start needs |
| --- | --- | --- |
| local | — | preview confirmation only |
| external | yes | preview confirmation + `confirmExternal` |
| external | no | preview confirmation + `confirmExternal` + `allowUnverifiedModel` |

`check_start_confirmation` enforces this in the backend; the UI cannot bypass it
by crafting a request.

## Models

Models are declared per provider in `ai_provider_models` with a
`verified_free` flag and an optional context window. A model is never assumed
free. `ai_provider_refresh_models` asks the provider for its list and stores the
declared selection; the refresh itself does not mark anything free.

A model that is not in the declared list can still be used on a local provider,
because a local Ollama install may serve a model under a tag the user did not
list. For a non-local provider the model must be declared, so a typo fails
before any cost is incurred.

The model that writes the code and the model that reviews it are independent:
the review request names the provider and the model explicitly, and the review
row stores both the requested model and the model the provider reported as
`actual_model`.

## What was verified

| Item | Evidence | Status |
| --- | --- | --- |
| OpenAI-compatible success mapping (content, usage, reported model) | `provider::openai::tests::a_successful_completion_maps_content_and_usage` | Automated, mocked HTTP |
| Rejected key never echoes the response body | `a_rejected_key_does_not_echo_the_body` | Automated |
| Rate limit mapped to a retryable error | `a_rate_limit_is_reported_as_retryable` | Automated |
| Cancellation prevents the call | `a_cancelled_token_prevents_the_call` | Automated |
| Model list mapping | `a_model_list_is_mapped` | Automated |
| Ollama chat, streaming and non-streaming | `provider::ollama::tests::*` | Automated, mocked HTTP |
| Real external provider call | — | **Not run** — no free key was available and paid models are not allowed |
| Real local Ollama run inside AgentUndo | — | **Not run** — no Ollama service on the build machine; the adapter is covered by its own tests |

## Cost

Cost is estimated only when a reliable price is known. No provider price table is
shipped in this phase, so the preview reports `priceKnown: false` and
`cost: null`, and the stored `estimated_cost` column stays `null`. Token counts
are reported separately and are never converted into an invented price.

## Open items

- Real end-to-end run against a free hosted model (for example a free OpenRouter
  model) has not been performed. It needs an explicit allowance for that model
  and a key.
- A local Ollama run inside the packaged app has not been performed.
- No price source is integrated, so no monetary estimate is claimed.
