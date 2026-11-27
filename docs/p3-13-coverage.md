<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: p3-13-coverage.md
  Author: Ahmet Kiremitci
  Description: Scenario coverage matrix for the Live Monitoring phase
-->

# P3-13 Live Monitoring — scenario coverage

This matrix separates automated evidence from manual and unverified items. A
row is marked **Automated** only when a test asserts the behaviour; a row is not
marked verified because the code exists.

Legend: **A** = automated test, **P** = partial automated evidence, **M** =
manual/unverified, **—** = not applicable in this environment.

## Storage and IPC

| # | Scenario | Evidence | Result |
| --- | --- | --- | --- |
| 1 | No tool at all | `crates/storage/tests/live.rs::an_empty_project_still_returns_a_complete_zero_series`; UI `LiveMonitoringPage.test.tsx::shows an honest empty state` | A |
| 2 | Watcher only (no agent identity) | Unknown-group narrowing in `identity_filters_narrow_counters_and_series_without_widening`; unreported state in `unreported_run_state_is_not_active_and_reported_state_is`; UI unknown filter test | P — the watcher itself is not driven end to end |
| 3 | One tool, one agent | `counters_series_and_distributions_describe_one_window`; UI counters and card test | A |
| 4 | Several tools at once | `buildAgentGraph` two-tool test; per-tool distribution query | A |
| 5 | Several agents with sub-agents | `LiveMonitoringPage.test.tsx::draws the real agent relationship`; storage window test with parent/child | A |
| 6 | Same model used by different agents | Model distribution groups by agent plus model; covered indirectly by the distribution query | P — no dedicated assertion that the same model stays two rows |
| 7 | Agent model switch | `a_model_switch_is_reported_once_and_keeps_each_segment`; graph latest-segment test | A |
| 8 | Return to an earlier model | Same storage test (`deepseek → gemini → deepseek` = two switches) | A |
| 9 | Unknown model / provider / router | `eventMatchesFilter` unknown test; storage unknown filter; requested model shown as unsupported | P — the router-specific SQL narrowing is not asserted directly |
| 10 | Adapter connection error | `an_adapter_error_is_reported_without_hiding_its_capabilities` | A |
| 11 | Watcher pause / resume | `a_watcher_state_is_recorded_once_per_transition`; UI pause-stream test | A for the state transition and the visual pause; backend keep-recording is by design |
| 12 | Event deduplication | `recent_facts_are_deduplicated_bounded_and_ordered`; `the_ring_buffer_is_bounded_and_deduplicated`; `mergeLiveEvents` dedup test | A |
| 13 | Late or reordered events | `mergeLiveEvents` keeps the later observation; facts are newest first | A |
| 14 | Live filtering | `identity_filters_narrow_counters_and_series_without_widening`; UI filter test | A |
| 15 | Recovery scope navigation | `eventRecoveryTarget`, `liveRecoveryRoute` tests; page link `href` assertions; `recoveryPrefillFromSearch` accepts every emitted scope | A — navigation only, no apply |

## Screen

| # | Scenario | Evidence | Result |
| --- | --- | --- | --- |
| 16 | Window hidden then reopened | Visibility handler stops polling and one fresh snapshot runs on return | M — not covered by an automated test |
| 17 | Long-running stream memory | Backend ring buffer and frontend limit tests | A |
| 18 | Large data chart performance | Series capped at 500 facts and a bucketed series; no timing measurement | M — no performance number recorded |
| 19 | Full-screen mode | `requestFullscreen`/`exitFullscreen` wired to the section; CSS `:fullscreen` | M — blocked by the missing screen-recording permission |
| 20 | English/Turkish and light/dark | Full UI suite passes in both locales; translation keys are typed; theme tokens shared with the rest of the app | P — the Live page is not rendered in Turkish by a test |
| 21 | Reduced motion | `prefers-reduced-motion` disables every transition and animation globally | P — CSS rule exists, no browser-level assertion |
| 22 | Unsupported telemetry | `lists unsupported measurements instead of showing a fake zero`; limitations list in the health DTO | A |

## Packaged runtime

The release build succeeded (`AgentUndo.app` 15.42 MiB, DMG 5.21 MiB). The
packaged binary was launched with a dedicated data directory; it created the
SQLite database and its migration set, and the window existed as a 1280×820
onscreen window (`CGWindowListCopyWindowInfo`). The process quit through the
normal quit path.

A visual screenshot and click-through could not be produced in this session:
`screencapture` failed with "could not create image from display", and the
accessibility tree was not exposed to `System Events` for the window content.
This means the visual and interaction claims in this phase rest on component
tests and the release build, not on a recorded click-through. The P3-12
packaged-window click-through (P312-4) therefore remains open for the same
reason.

## Commands and counts

- `cargo fmt --all --check` — clean
- `cargo clippy --workspace --all-targets -- -D warnings` — clean
- `cargo test --workspace` — 634 passed (baseline 619, +15)
- `npx tsc --noEmit` — clean
- `npm test` — 237 passed (baseline 214, +23)
- `npm run build` — success
- Tauri release build — success
