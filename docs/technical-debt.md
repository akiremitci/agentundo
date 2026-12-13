<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: technical-debt.md
  Author: Ahmet Kiremitci
  Description: Register of known technical debt and deferred work
-->

# Technical Debt Register

## Purpose and rules

This document is the single register of accepted and deferred technical debt in
AgentUndo. It exists so that known gaps are recorded instead of being lost, and so
that no gap is ever silently presented as solved.

Rules:

- An item stays in this register until it is explicitly fixed or explicitly
  re-scoped, and the change is re-reviewed. Deleting an entry is not a fix.
- Every open item records: id, severity, status, discovery date, owning module,
  description, impact, prerequisite to trigger, and exit condition.
- **Windows items must not be closed without actual Windows runtime evidence.**
  A successful cross-compile, `cargo check`, or `clippy` run for
  `x86_64-pc-windows-msvc` is compile verification only; it is not runtime
  evidence, and it does not satisfy any exit condition in this register.
- Windows support claims must match the state of `WIN-2`: **compile-verified,
  runtime-unverified** while it is open, and only the exact runtime evidence
  recorded in that item once it is closed.

Phase 2 (recovery and storage hardening) was closed for the macOS/Linux surface at
commit `d7b3447`. The items below are what remains open after that close-out.

## Register summary

| Id | Severity | Status | Area | Owner |
| --- | --- | --- | --- | --- |
| WIN-1 | MINOR | OPEN | Windows delete batch rollback | recovery-engineer |
| WIN-2 | MAJOR (process gap) | CLOSED (2026-12-13) | Windows runtime verification | recovery-engineer |
| WIN-3 | NIT | CLOSED (2026-12-13) | Windows handle-close ordering | recovery-engineer |
| WIN-4 | NIT | CLOSED (2026-12-13) | Windows close exit condition | recovery-engineer |
| D-1 | NIT | OPEN | Post-read growth refusal branch untested | recovery-engineer |
| D-2 | NIT | ACCEPTED | `InspectError::too_large` clamped length | recovery-engineer |
| D-3 | NIT | OPEN | Windows-conditioned host test comment | recovery-engineer |
| D-4 | NIT | ACCEPTED | `pid=999999` stale-lock fixture fragility | recovery-engineer |
| D-5 | NIT | OPEN | UI badge on conflicting rows | desktop-engineer |
| P31-1 | MINOR | OPEN | Dead `requestError` state in projects page | desktop-engineer |
| P31-2 | MINOR | OPEN | Removal-guarantee wording pinned only in the English test | desktop-engineer |
| P31-3 | NIT | OPEN | Remove-dialog focus-trap/restore behaviour untested | desktop-engineer |
| P31-4 | NIT | ACCEPTED | Client-side "project restored" id heuristic | desktop-engineer |
| P31-5 | NIT | OPEN | `load_project` wording says "registered project" | desktop-engineer |
| P31-6 | NIT | OPEN | Loading flash on projects refresh | desktop-engineer |
| P31-7 | NIT | OPEN | Hand-rolled `TestRoot` fixture in `commands.rs` | desktop-engineer |
| P31-8 | NIT | OPEN | README Platforms line lacks the Windows caveat | orchestrator/docs |
| P32-1 | MINOR | OPEN | Activity commands sort and count on the IPC thread | desktop-engineer |
| P32-2 | NIT | OPEN | `list_activity` snapshot claim overstates consistency | rust-engineer |
| P32-3 | NIT | OPEN | Raw backend string for an absolute/`..` file filter | rust-engineer / desktop-engineer |
| P32-4 | NIT | ACCEPTED | Offset paging can repeat a row under live writes | desktop-engineer |
| P32-5 | NIT | OPEN | No refresh affordance on Activity History | desktop-engineer |
| P32-6 | NIT | OPEN | "Agent not recorded" conflates two cases | rust-engineer |
| P32-7 | NIT | OPEN | No escape route during a pending removal | desktop-engineer |
| P32-8 | NIT | OPEN | Turkish P31-S2 wording not pinned by a test | desktop-engineer |
| P32-9 | NIT | OPEN | SQL `TRIM()` vs Rust `trim()` agent-filter mismatch | rust-engineer |
| P32-10 | NIT | OPEN | Redundant `ReconciledPrefill.projectId` field | desktop-engineer |
| P32-11 | NIT | OPEN | Stale `handOverDropped` note after a selection | desktop-engineer |
| P32-12 | NIT | ACCEPTED | `previewDisabled` omits `projectsLoading` | desktop-engineer |
| P32-13 | NIT | CLOSED (2026-11-18) | `N-7` reference unaccounted for in this section | ai-engineer/docs |
| P33-1 | NIT | OPEN | Dashboard refresh flashes "Loading projects…" over rows | desktop-engineer |
| P33-2 | NIT | OPEN | Unreachable `recoveryView === null` error branch | desktop-engineer |
| P33-3 | NIT | OPEN | "N registered" badge counts active projects only | desktop-engineer |
| P33-4 | NIT | OPEN | Synchronous assertions after an unrelated `findBy` | desktop-engineer |
| P33-5 | NIT | OPEN | Turkish `dashboard.*` values unpinned; terse wording | desktop-engineer |
| P33-6 | NIT | OPEN | Bare `#<id>` for a soft-removed project's activity rows | desktop-engineer |
| P33-7 | NIT | OPEN | Non-focusable scroll container in the project list | desktop-engineer |
| P33-8 | MINOR | OPEN | Failed registry refresh does not re-read the recovery journal | desktop-engineer |
| P33-9 | NIT | OPEN | Refresh button reports done while the journal read is in flight | desktop-engineer |
| P33-10 | NIT | OPEN | `projectsUnavailable` cannot tell "never read" from an empty registry | desktop-engineer |
| P33-11 | NIT | OPEN | Null-project recovery guard is defence-in-depth and untestable | desktop-engineer |
| P33-12 | NIT | OPEN | `recoveryEpoch` doc says "completed", should say "successful" | desktop-engineer |
| P33-13 | NIT | OPEN | Dead nullable return of `loadProjects` | desktop-engineer |
| P33-14 | NIT | CLOSED (2026-11-19) | P3-3 section's review-ref provenance corrected | ai-engineer/docs |
| P39-1 | MAJOR (process gap) | OPEN | Windows/Linux tray, autostart and safe exit are compile-verified, runtime-unverified | desktop-engineer |
| P39-2 | MINOR | OPEN | Auto-start enable/disable not exercised at runtime on macOS | desktop-engineer |
| P39-3 | NIT | OPEN | Tray menu and window-lifecycle handlers have no automated test | desktop-engineer |
| P39-4 | NIT | ACCEPTED | Changes made while paused are not reconstructed retroactively | rust-engineer / desktop-engineer |
| P310-1 | MINOR | CLOSED | Fixed in P3-11: claim, identity, operation and change set are written in one `TransactionBehavior::Immediate` transaction; stale legacy claims are reclaimed after a bounded age | rust-engineer |
| P310-2 | MAJOR (process gap) | OPEN | Independent reviewer audit for P3-10 not performed | orchestrator/docs |
| P310-3 | MINOR | OPEN | Migration 007 duplicate-history fallback not validated at runtime | rust-engineer |
| P310-4 | NIT | CLOSED | `StorageEventSink` now bridges adapter events to the shared ingest path | rust-engineer |
| P34-1 | MINOR | OPEN | `handleCrashRecover` lacks a monotonic request token | desktop-engineer |
| P34-2 | MINOR | OPEN | "Newest request only" `finally` guards unpinned by tests | desktop-engineer |
| P34-3 | NIT | OPEN | Stale `handOverDropped` note after auto-selection | desktop-engineer |
| P34-4 | NIT | OPEN | `projectError` cleared one frame before the guarded commit | desktop-engineer |
| P34-5 | NIT | OPEN | Reload button is a no-op for one frame with no project | desktop-engineer |
| P34-6 | NIT | ACCEPTED | Apply outcome notice lost when switching mid-apply | desktop-engineer |
| P34-7 | NIT | OPEN | Refresh performs a redundant third bundle read | desktop-engineer |
| P34-8 | NIT | ACCEPTED | Error alerts have Retry but no Dismiss | desktop-engineer |
| P34-9 | NIT | OPEN | Registry-driven selection keeps the previous plan preview | desktop-engineer |
| P35-1 | NIT | ACCEPTED | A failed Settings refresh clears the last read payload | desktop-engineer |
| P35-2 | NIT | OPEN | Browser preview renders the real "missing directory" hint | desktop-engineer |
| P35-3 | NIT | OPEN | Version error branch and clear-on-error unpinned by tests | desktop-engineer |
| P35-4 | NIT | OPEN | `refreshing` flag is not token-guarded (defence-in-depth) | desktop-engineer |

The `P31-*` rows come from the P3-1 review, the `P32-*` rows from the P3-2 review,
the `P33-*` rows from the P3-3 review, the `P34-*` rows from the P3-4 review, and
the `P35-*` rows from the structured self-review of P3-5 (see the last five
sections). The two MINOR items from the P3-1 review that were
scheduled work rather than debt (`P31-S1`, `P31-S2`) are now CLOSED; they stay
recorded in their own subsection there for traceability instead of being deleted.
The `fix-round` rows `P32-9`..`P32-13` were added by the review of that fix round,
the seven `P33-8`..`P33-14` rows by the re-review of the P3-3 fix round (range
`33adc01..1bd95a3`), and the nine `P34-*` rows by the P3-4 review (range
`7c3bebc..eed44a0`). The four `P35-*` rows were added while closing P3-5
(range `c4a290a..9fb2ed1`); that close-out used a structured self-review because
the independent reviewer could not be delegated in that session, so those rows
carry the self-review as their only provenance.

## Windows — open items

All four items were discovered on 2026-11-16 during the Phase 2 close-out and the
final security review that preceded it.

### WIN-1 — Delete-pending success vs. batch rollback

| Field | Value |
| --- | --- |
| Severity | MINOR |
| Status | OPEN |
| Discovered | 2026-11-16 |
| Owning module | `crates/recovery` (Windows remove path) |
| Source | Phase 2 final security review |

**Description.** On Windows, the remove path re-checks the target after deletion.
When that re-check classifies `ERROR_DELETE_PENDING` (Win32 error 303) as a
successful remove, but a foreign handle — for example an antivirus scanner or the
search indexer holding the file open with `FILE_SHARE_DELETE` — keeps the file
present, the removal is reported as complete although the bytes are still there.
If a later row of the same batch fails, the batch is rolled back; during rollback
`entry_exists` observes 303 again, which is not `NotFound`, so the precondition
check cannot confirm the entry is absent and reports "cannot inspect" instead of
restoring it.

**Runtime note (2026-12-13).** The delete-pending success half is now covered on
real Windows by
`removing_a_file_kept_open_with_delete_sharing_reports_removed`; the rollback
half below is unchanged and keeps this item open.

**Impact.** The affected entry is not restored, so the rollback of that batch is
incomplete and is reported as a loud `Failed` result. There is **no data loss**:
the journal and the safety snapshot retain the bytes, and the failure is surfaced
rather than swallowed. The impact is a degraded, noisy rollback path on Windows,
not a loss of user data.

**Prerequisite to trigger.** Windows host, NTFS, a delete re-check that returns
`ERROR_DELETE_PENDING` while a foreign process holds the file open with
`FILE_SHARE_DELETE`, and a later row in the same batch that fails.

**Exit condition.** Either (a) fix it — treat 303 during rollback as an explicit
"delete pending, not restored" skip note that is reported per entry, or
(b) document it as a permanent Windows limitation with the same wording in the
recovery documentation — in both cases verified on a Windows host, not only
compiled.

### WIN-2 — No Windows runtime verification for Phase 2

| Field | Value |
| --- | --- |
| Severity | MAJOR (process gap; not a code defect) |
| Status | CLOSED (2026-12-13) |
| Discovered | 2026-11-16 |
| Owning module | `crates/recovery` (Windows code paths) |
| Source | Phase 2 close-out |

**Description.** No Windows runtime verification exists for the Phase 2 recovery
surface. The following were compile-checked and clippy-checked only for
`x86_64-pc-windows-msvc` and have never been executed:

- The five `cfg(windows)` remove tests:
  - `removing_a_verified_file_reports_success`
  - `removing_a_file_with_an_unshared_open_handle_is_reported_as_an_error`
  - `removing_a_file_kept_open_with_delete_sharing_reports_removed`
  - `removing_a_read_only_file_is_reported_as_not_removed`
  - `removing_a_file_whose_content_changed_is_refused_without_deleting`
- The junction and parent-swap tests (Windows reparse-point behaviour).
- The `NtCreateFile` anchored temporary-file creation path.

**Impact.** Windows support is **compile-verified, runtime-unverified**. Behaviour
of the delete-verification, reparse-point, and anchored-temp paths on a real
Windows kernel is unknown; defects such as `WIN-1` and `WIN-3` cannot be detected
or refuted by any host test. Windows must not be presented as verified or
release-ready anywhere — README, changelog, release notes, UI, or commit messages.

**Prerequisite to trigger.** Any Windows build is shipped or declared supported
without this evidence.

**Exit condition.** The full recovery crate test suite runs green on a real Windows
host satisfying the `WIN-4` environment requirements, and the run is recorded in
this register with the host and OS build.

**Closure (2026-12-13).** Met on both real Windows runners of CI run
[49064639414](https://github.com/akiremitci/agentundo/actions/runs/49064639414):

- `windows-latest`, image `windows-2025-vs2026` (Microsoft Windows Server 2025,
  x64): `cargo test --workspace --no-fail-fast` green, including all
  `cfg(windows)` remove, junction and anchored-temp tests.
- `windows-11-arm`, image `windows-11-vs2026-arm64` (Microsoft Windows 11,
  ARM64): the same suite green.

Both jobs run on NTFS. The evidence was produced by the hosted runners
themselves, not by a local cross-compile or a partial test filter.

### WIN-3 — Handle-close ordering cannot be pinned by a host test

| Field | Value |
| --- | --- |
| Severity | NIT |
| Status | CLOSED (2026-12-13) |
| Discovered | 2026-11-16 |
| Owning module | `crates/recovery` (Windows remove path) |
| Source | Phase 2 final security review |

**Description.** The Windows remove path relies on an explicit `drop(reader)` to
close the file handle before the post-delete re-check runs; the ordering is what
makes the 303 classification meaningful. No test on a non-Windows host can pin this
ordering, because the code path is not compiled there and the underlying handle
semantics do not exist.

**Impact.** A future refactor could move or remove the `drop` without any test
failing, silently reintroducing the misclassification that `WIN-1` describes.

**Prerequisite to trigger.** A refactor of the Windows remove path; detection
requires executing the Windows tests.

**Exit condition.** A Windows runtime test proves the ordering (the
`removing_a_file_kept_open_with_delete_sharing_reports_removed` and
`removing_a_verified_file_reports_success` cases executed on Windows), or the
ordering is enforced structurally so that it no longer depends on statement order.

**Closure (2026-12-13).** Both named tests ran green on `windows-latest` and
`windows-11-arm` in CI run
[49064639414](https://github.com/akiremitci/agentundo/actions/runs/49064639414).
The delete-pending case additionally proves that the post-delete re-check now
surfaces `STATUS_DELETE_PENDING` as Win32 error 303 instead of
`ERROR_ACCESS_DENIED`.

### WIN-4 — Windows close exit condition

| Field | Value |
| --- | --- |
| Severity | NIT |
| Status | CLOSED (2026-12-13) |
| Discovered | 2026-11-16 |
| Owning module | `crates/recovery` (Windows code paths) |
| Source | Phase 2 close-out |

**Description.** A concrete, checkable definition of what "Windows is verified"
means, so that `WIN-2` cannot be closed by a partial or informal run.

**Environment required.** Windows 10 1809+ or Windows Server 2019+, on NTFS.

**Exit condition.** Both of the following hold:

1. The recovery crate test suite runs green on a real Windows host in that
   environment.
2. On target builds, a delete-pending re-open surfaces as 303 (treated as success)
   rather than `ACCESS_DENIED`. If it surfaces as `ACCESS_DENIED`, `WIN-1`
   re-opens as a usability regression and must be re-triaged before `WIN-2` can
   be closed.

**Closure (2026-12-13).** Condition 1 is met by the green suite on
`windows-latest` and `windows-11-arm` (CI run
[49064639414](https://github.com/akiremitci/agentundo/actions/runs/49064639414)).
Condition 2 is met on the delete re-check: `nt_error` maps
`STATUS_DELETE_PENDING` back to Win32 error 303, and
`removing_a_file_kept_open_with_delete_sharing_reports_removed` proves it on
both runners. The separate rollback-side `entry_exists` observation described in
`WIN-1` is outside this exit condition and keeps `WIN-1` open.

## Accepted Phase 2 risks (informational, not debt)

The Phase 2 security review examined these and accepted them as documented residual
risk. They are listed here for traceability only; they are not scheduled work.

- The post-publish swap window is detected via the `NotStable` outcome rather than
  prevented.
- Windows path-based handle acquisition leaves a residue window; handle-relative
  access cannot cover every step.
- Root-swap writes only ever go into the pinned object, so a swapped root cannot
  redirect writes.
- A predictable temporary file name allows a fail-closed denial of service, but
  never a misdirected write.
- The `verify_root` internal TOCTOU can only produce false refusals, never false
  acceptances.

## Fixed and verified debt (closed)

| Id | Item | Closed by (implementation commit / merge commit) |
| --- | --- | --- |
| F-1 | Parent-directory TOCTOU anchoring (Phase 2 MAJOR, M3): path resolution is anchored so a swapped parent cannot redirect the operation. | `5f9794b` (implementation) / `f3aaa07` (merge) |
| F-2 | Windows temporary-file content spill: temp creation now uses handle-relative `NtCreateFile` instead of a path-based create. | `bfd964b` (implementation) / `f6620db` (merge) |
| F-3 | Windows delete verification misclassification: handle drop before the re-check plus explicit 303 classification. | `da33db8` (implementation) / `8cb21b9` (merge) |

`F-1` was verified by executing the test suite on macOS/Linux hosts. `F-2` and
`F-3` are Windows-only code paths; their runtime proof is the green suite on
`windows-latest` and `windows-11-arm` recorded in `WIN-2`/`WIN-3` above.

## Deferred non-Windows items

Open NITs left by the Phase 2 final review. None of them affects data safety.

| Id | Status | Item |
| --- | --- | --- |
| D-1 | OPEN | The post-read growth refusal branch is untested; it is defense-in-depth and unreachable without a concurrent growth race. |
| D-2 | ACCEPTED | `InspectError::too_large` reports the clamped length rather than the observed length; diagnostics-only, no behavioural effect. |
| D-3 | OPEN | A host test comment is Windows-conditioned, so the comment is misleading on macOS/Linux runs. |
| D-4 | ACCEPTED | The `pid=999999` stale-lock fixture is fragile: it assumes that pid is never alive, which is not guaranteed on every host. |
| D-5 | OPEN | The UI badge is shown on conflicting rows whose resolution may become `keep_current`, so the badge can overstate a conflict that is later resolved away. |

## P3-1 review findings (recorded 2026-11-17)

The independent review of the P3-0/P3-1 slices (range `d7b3447..6c7f9bf`) returned
no BLOCKER or MAJOR finding. The remaining MINOR/NIT findings are recorded here
against the debt-register rules above, so that integration of the slices does not
require a further review round and no finding is lost or silently treated as
fixed. Severity and ids follow the review; owners are recorded in the register
summary above.

None of these items affects data safety or recovery correctness. They are test
coverage, wording, dead code, and polish.

| Id | Review ref | Severity | Status | Item |
| --- | --- | --- | --- | --- |
| P31-1 | MINOR-2 | MINOR | OPEN | `ui/src/pages/ProjectsPage.tsx`: `requestError` is dead state — it is only ever assigned `null`, so `bannerError` always resolves to `loadError` and the setters and one branch are unreachable. Exit: wire a refresh-specific error into it, or delete the state. |
| P31-2 | MINOR-4 | MINOR | OPEN | The removal-guarantee wording is pinned only by an English UI test (`ProjectsPage.test.tsx`); the i18n test compares key sets, not values, so a Turkish regression would pass every gate. Exit: assert the guarantee in the Turkish locale too, or assert both locale values. |
| P31-3 | NIT-1 | NIT | OPEN | The remove dialog's accessibility behaviour is partly tested: Escape during a pending and during a non-pending removal is now covered in `ProjectsPage.test.tsx` (added during the P3-1/P3-2 work). What remains untested is the focus trap, focus restore, and backdrop-dismiss behaviour. Exit: tests covering those three behaviours. |
| P31-4 | NIT-2 | NIT | ACCEPTED | The "project restored" notice relies on a client-side id heuristic, valid only while ids are `AUTOINCREMENT`-only; after an app restart a restoration shows "Project registered." instead. Accepted and documented in code; revisit with any identity-model change. |
| P31-5 | NIT-3 | NIT | OPEN | `src-tauri/src/recovery.rs` `load_project` doc and error wording say "registered project" although it deliberately resolves removed projects too (required by the history-preservation rule). Wording only. Exit: wording aligned with the behaviour. |
| P31-6 | NIT-4 | NIT | OPEN | Refreshing the projects list flashes the loading state over existing rows; a `loading && projects.length === 0` guard would avoid the flicker. |
| P31-7 | NIT-5 | NIT | OPEN | `src-tauri/src/commands.rs` `TestRoot` hand-rolls a temp-dir fixture because `tempfile` is not a `src-tauri` dev-dependency (adding it is an orchestrator-owned `Cargo.toml` change). Revisit when the root manifest is next touched. |
| P31-8 | NIT-7 | NIT | OPEN | `README.md` "Platforms" lists Windows without this register's caveat; add a one-line pointer to `docs/technical-debt.md` (see `WIN-2`: compile-verified, runtime-unverified). |

### Scheduled fixes from the same review (not debt)

Two MINOR findings were fixed as small UI changes during the P3-2 integration and
merged in `ebd17e7`; both were verified PASS in the independent P3-2 review. They
are kept here, with their status updated in place, for traceability only — deleting
an entry is not a fix, and they were never open debt.

| Id | Review ref | Severity | Status | Item |
| --- | --- | --- | --- | --- |
| P31-S1 | MINOR-1 | MINOR | CLOSED (2026-11-18) | Escape during a pending removal no longer swallows a removal failure: Escape is gated behind `removePendingRef` and late errors still surface; both paths are tested. Fixed in `ebd17e7`, verified PASS in the P3-2 review. |
| P31-S2 | MINOR-3 | MINOR | CLOSED (2026-11-18) | The empty-state copy now points at the in-app Projects form instead of the stale "register with the AgentUndo CLI" guidance, in `en` and `tr`; the old phrase is asserted absent. Fixed in `ebd17e7`, verified PASS in the P3-2 review. |

## P3-2 review findings (recorded 2026-11-18)

The independent review of the Activity History slice (merged in `afd9928` and
`790d2b1`) returned no BLOCKER finding. The remaining findings are recorded here
against the same rules as the P3-1 section, so that no finding is lost or silently
treated as fixed. `M-*` references were fixed during the P3-2 fix round; `N-*`
references are open debt. Owners are recorded in the register summary above.
`N-7` is accounted for by this register update itself: it covered register
maintenance only (closing P31-S1/S2 and narrowing P31-3), all three of which are
reflected in the P3-1 section above, so no separate row is added for it. The
five `fix-round` rows (P32-9..P32-13) come from the independent review of the
fix round itself (range `5ff6f70..03168bc`; no BLOCKER or MAJOR, all seven fixes
verified). They carried no `M-*`/`N-*` id, so their review-ref cell records only
provenance. They are polish items and do not reopen any fix.

None of these items affects data safety or recovery correctness. They are IPC-thread
performance, documentation accuracy, error wording, and polish.

Fixed during the P3-2 fix round and merged, therefore CLOSED: M-1 (load-more stuck
flag), M-2 (agent trim mismatch), M-3 (kind counts vs `change_kind`), M-5/M-6/M-7
(list-race, debounce and DTO-key test gaps), M-8 (unregistered hand-over keeping a
foreign session scope). M-1/M-5/M-6/M-7/M-8 shipped in `b1f1f61` (merged
`790d2b1`); M-2/M-3 in `71f9f9f` (merged `afd9928`).

| Id | Review ref | Severity | Status | Item |
| --- | --- | --- | --- | --- |
| P32-1 | M-4 | MINOR | OPEN | `src-tauri/src/activity.rs`: `activity_page`, `activity_detail` and `activity_agents` are synchronous Tauri commands, so an unindexed `ORDER BY created_at DESC, id DESC` full sort plus a total count run on the IPC thread; a large history with a file filter can stall the shell. Exit: make them `async` and reuse the existing `blocking(...)` helper used by `recovery_history`/`recovery_status`. |
| P32-2 | N-1 | NIT | OPEN | `crates/storage/src/change_repository.rs` `list_activity` rustdoc claims the page and its total "always describe the same state"; two statements on one connection are two WAL read snapshots. Exit: soften the claim, or read both from a single `COUNT(*) OVER ()` query. |
| P32-3 | N-2 | NIT | OPEN | A file filter pasted as an absolute path or containing `..` is rejected with the raw backend string "path must be relative to the project root" in the error banner, with no client-side hint. Exit: validate on the client with a user-facing message. |
| P32-4 | N-3 | NIT | ACCEPTED | Offset paging over the append-only change-set table can show a duplicate row (React key collision warning) when a live agent records between pages; deterministic ordering itself is correct. Accepted; a keyset cursor is a future option. |
| P32-5 | N-4 | NIT | OPEN | The Activity History screen has no refresh affordance (Recovery has one), so a live agent's new operations appear only after a filter change or a remount. Exit: add an explicit refresh control. |
| P32-6 | N-5 | NIT | OPEN | The list shows "Agent not recorded" both for a session without an agent and for a row whose `sessions` row is missing (LEFT JOIN case). The LEFT JOIN behaviour is accepted; exit: a doc line making the distinction explicit. |
| P32-7 | N-6 | NIT | OPEN | While a removal is pending the dialog has no escape route at all (buttons disabled, Escape gated); the wait is bounded by `busy_timeout`. Exit: the one-line code comment noting the trade-off. |
| P32-8 | N-8 | NIT | OPEN | The P31-S2 Turkish wording is not pinned by a test: the i18n structural test compares key sets only, the same mechanism as the still-open P31-2. Exit: assert the Turkish value too. |
| P32-9 | fix-round | NIT | OPEN | `crates/storage/src/change_repository.rs` agent filter (~:614-615) mixes trim domains: the SQL `TRIM()` strips only spaces while the bound parameter is stripped with Rust `str::trim()` (all Unicode whitespace). A stored agent name padded with a tab or newline is therefore listed un-stripped but filtered stripped, selecting nothing. Not reachable with known producers. Exit: make both sides use the same trim domain, or document the asymmetry in the query. |
| P32-10 | fix-round | NIT | OPEN | `ui/src/pages/recoveryModel.ts`: `ReconciledPrefill.projectId` is returned but only the tests consume it; production derives the kept project from the separate `setProjectId` fallback updater. Exit: remove the redundant field, or wire production to it so readers are not misled. |
| P32-11 | fix-round | NIT | OPEN | `ui/src/pages/RecoveryPage.tsx` (~:416-420): the `handOverDropped` note is never reset, so its closing sentence stays visible and stale after the user has chosen a project and scope. Exit: clear the note once a selection exists. |
| P32-12 | fix-round | NIT | ACCEPTED | `ui/src/pages/RecoveryPage.tsx` (~:391-392): `previewDisabled` omits `projectsLoading`, so Preview is briefly actionable between mount and the first registry read. The route pair is self-consistent and only `recovery_plan` (a read/plan call) can fire, so nothing is written. Accepted; add `projectsLoading` only if it costs nothing. |
| P32-13 | fix-round | NIT | CLOSED (2026-11-18) | The section stated `N-*` references are open debt while the table mapped N-1..N-6 and N-8, leaving N-7 unaccounted for. Closed by this register update: the `N-7` clause in the section preamble records that N-7 was register maintenance (closing P31-S1/S2 and narrowing P31-3), already satisfied in the P3-1 section. |

## P3-3 review findings (recorded 2026-11-19)

The independent review of the Dashboard slice (range `03168bc..3d4d947`) returned
one MAJOR and three MINOR findings plus seven NITs. `MAJOR-1` (a stuck recovery
loading state) and `MINOR-2`/`MINOR-3`/`MINOR-4` were addressed in a separate fix
round, so they are not registered as debt here; they are referenced by id only for
traceability. That fix round was then re-reviewed as an independent pass (range
`33adc01..1bd95a3`): it found no BLOCKER and no MAJOR, and verified every targeted
item FIXED with mutation-tested tests; it left one new MINOR and six NITs, which are
the seven newest rows below. The original review's NITs carried no per-item
review ids, so for `P33-1`..`P33-7` the `Review ref` column records provenance only;
the re-review mapped its findings 1:1 in review order, so the cells of its seven
rows record `MINOR-1` and `NIT-1`..`NIT-6` respectively. Owners are recorded in the
register summary above.

None of these items affects data safety or recovery correctness. They are UI
flicker, dead code, wording, test-wait robustness, accessibility polish, and
refresh-completeness details.

| Id | Review ref | Severity | Status | Item |
| --- | --- | --- | --- | --- |
| P33-1 | P3-3 review | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` (~:409-413, :432): pressing Refresh replaces the project list with "Loading projects…" and hides the count badge — the same flicker class as P31-6. Exit: guard with `loading && projects.length === 0`. |
| P33-2 | P3-3 review | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` (~:653): the `recoveryView === null` clause in the error branch is unreachable (defensive dead code). Exit: remove it, or document why it is kept. |
| P33-3 | P3-3 review | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` (~:410-412): the badge counts active projects (`listProjects` is active-only) but reads "N registered"; with soft-removed projects the true registry total is larger. Wording only. Exit: align the label with what is counted. |
| P33-4 | P3-3 review | NIT | OPEN | `ui/src/pages/DashboardPage.test.tsx` (~:355, :371): assertions on recovery definitions run synchronously (`getBy`/`definitionValues`) right after an unrelated `findBy`, relying on microtask flush. Exit: `findBy`-based waits to remove the flake risk. |
| P33-5 | P3-3 review | NIT | OPEN | Turkish `dashboard.*` values are unpinned (the i18n test compares key sets only, the same mechanism as P31-2/P32-8), and "En yeni 5 / 120" is terse. Exit: pin the Turkish values and/or improve the wording. |
| P33-6 | P3-3 review | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` (~:568-570): activity rows of a soft-removed project render a bare `#<id>` instead of a name. Exit: a "(removed)" suffix or a similar honest label. |
| P33-7 | P3-3 review | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` (~:450-453) and `ui/src/styles/global.css` `.dashboard-project-list`: the `max-height: 16rem` scroll container is not keyboard focusable; only matters with many projects. Exit: make the container focusable. |
| P33-8 | MINOR-1 | MINOR | OPEN | `ui/src/pages/DashboardPage.tsx` `refreshAll` (~:352-354) and the `loadProjects` failure path (~:230-242): when a refresh's `listProjects` fails after a successful first load, `recoveryEpoch` is not bumped (it is only bumped on success), so the journal is not re-read and the widget keeps showing data nobody re-read, with only the alert/Retry as signal. Not a dead end, since the next successful read re-reads. Exit: bump the epoch in the catch path, or accept deliberately and document that a failed registry read does not re-read the journal. |
| P33-9 | NIT-1 | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` (~:360-367): the Refresh button's `refreshing`/`aria-busy` state now releases when registry and activity settle, while the journal read dispatched by the effect may still be in flight, so the button reports done while one widget still shows its own loader. Cosmetic. |
| P33-10 | NIT-2 | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` `projectsUnavailable` (~:404, :475, :663) cannot distinguish "never read" from "read an empty registry": after an empty registry followed by a failed refresh the empty-state card and both "Open Projects" CTAs disappear, leaving only the alert and Retry. An intended trade of the `MINOR-2` fix, and `/projects` stays reachable via shell nav. Exit: a `projectsLoaded` flag to avoid the information loss. |
| P33-11 | NIT-3 | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` null-project branch (~:333-339): mutation analysis proved deleting the whole branch (`recoveryRequestRef` bump plus `setRecovery(null)`) keeps all 15 tests green — the protection is defence-in-depth and unobservable in RTL because `recoveryView`/`recoveryLoading` are already gated on `projectId`. Exit: a code comment (or this row) stating the branch is intentionally untestable, so a future refactor does not remove it silently. |
| P33-12 | NIT-4 | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` (~:179-188): the `recoveryEpoch` doc comment says "Counter of completed registry reads" but only successful reads bump it. Exit: reword it to "successful". |
| P33-13 | NIT-5 | NIT | OPEN | `ui/src/pages/DashboardPage.tsx` (~:212): `loadProjects` still declares a promise of a nullable number although no caller consumes the return value (dead return; same class as P33-2). Exit: narrow it to `Promise<void>`. |
| P33-14 | NIT-6 | NIT | CLOSED (2026-11-19) | This section's preamble claimed the NITs carried no per-item review ids, yet the fix-round re-review mapped its findings 1:1 in review order. Closed by this register update: the preamble now states the re-review range and the 1:1 mapping, and the `Review ref` cells carry the re-review ids, so the column is honest. |

## P3-4 review findings (recorded 2026-11-20)

The independent review of the P3-4 Recovery UX slice (range `7c3bebc..eed44a0`)
returned no BLOCKER and no MAJOR. The gates were confirmed at 384 Rust and 160 UI
tests, and scope items 2-6 were PASS while item 1 was PARTIAL. Plan/apply safety
semantics were verified unchanged: the fingerprint check, the confirm flow, the
resolution handling, and the `stalePlan` path are byte-equivalent to the reviewed
baseline. The rows below are the residual findings of that review.

The review mapped its findings 1:1 in review order, so for the first eight rows the
`Review ref` column carries the review's own `MINOR-*`/`NIT-*` ids; the final row is
a pre-existing defect surfaced by this review and carries provenance only. The two
MINOR findings were deliberately recorded as debt rather than fixed in a further
round, per the user's instruction to close P3-4 once no BLOCKER or MAJOR remains.
Owners are recorded in the register summary above.

None of these items affects data safety or recovery correctness. They are request
race hardening, test coverage of existing guards, refresh economy, and UI polish.

| Id | Review ref | Severity | Status | Item |
| --- | --- | --- | --- | --- |
| P34-1 | MINOR-1 | MINOR | OPEN | `ui/src/pages/RecoveryPage.tsx` (~:499-522): `handleCrashRecover` is the only async path without a monotonic request token; it checks project identity only, so a late `loadProjectBundle(id)` follow-up can overwrite a newer read of the same project and lose the "newest wins" property. No cross-project render and no stranded flag (the button is disabled while crashing and the clear is unconditional), so the impact is a stale same-project read. Exit: add a `crashRequestRef` token like the other paths. |
| P34-2 | MINOR-2 | MINOR | OPEN | The "only the newest request may clear the busy flag" `finally` guards (`projectsRequestRef`, `projectRequestRef`, `planRequestRef`, `applyRequestRef` matched clears, `RecoveryPage.tsx` ~:295-299, :329-333, :421-427, :492-496) are not pinned by any test: mutating them to unconditional clears keeps all 22 page tests green, so the P3-2 `M-1` failure mode (a stale `finally` hiding a live spinner) can regress silently. The `bundleView` payload-identity guard is likewise unpinned defence-in-depth. Exit: a test that fails when a stale `finally` clears a newer attempt's flag (needs a deferred dual-attempt harness). |
| P34-3 | NIT-1 | NIT | OPEN | `ui/src/pages/RecoveryPage.tsx` (~:281-287, :354-383): the `handOverDropped` note is cleared only in user handlers, so after the automatic selection of `list[0]` the screen shows a selected project and a ready scope while the "hand-over was cleared" note persists until the first interaction. The sentence stays true but is stale (same class as P32-11). Exit: clear the note when the auto-selection completes too. |
| P34-4 | NIT-2 | NIT | OPEN | `ui/src/pages/RecoveryPage.tsx` (~:306): `projectError` is cleared at the start of the read inside the effect, so one painted frame can show project B selected next to project A's error text. Exit: clear the error in the guarded commit path instead. |
| P34-5 | NIT-3 | NIT | OPEN | `ui/src/pages/RecoveryPage.tsx` (~:846-853): the Reload button inside the `projectError` alert is a no-op for one frame when `projectId === null`. Exit: disable or hide it in that state. |
| P34-6 | NIT-4 | NIT | ACCEPTED | `ui/src/pages/RecoveryPage.tsx` (~:459-461): switching projects mid-apply early-returns, so the apply success/outcome notice is never shown even though the write happened and is journaled (the journal is authoritative and a refresh reveals it). Self-reported by the reviewer. Exit: optional — attach the outcome by operation id instead of by selection. |
| P34-7 | NIT-5 | NIT | OPEN | `ui/src/pages/RecoveryPage.tsx` (~:818-826): Refresh now reads the registry and the journal bundle, and a registry-driven re-selection can trigger a third read. Correct by request tokens, but the extra IPC is redundant. Exit: skip the direct bundle read when the registry read already re-selected. |
| P34-8 | NIT-6 | NIT | ACCEPTED | `ui/src/pages/RecoveryPage.tsx` (~:586-604, :836-856): the `projectsError`/`projectError` alerts offer Retry but no Dismiss, so the dismiss affordance of the old aggregated banner is gone. Consistent with the rule that a failed read must stay visible. Accepted; add Dismiss only if it cannot hide a failure permanently. |
| P34-9 | P3-4 review | NIT | OPEN | `ui/src/pages/RecoveryPage.tsx` (~:287): a registry-driven project change (`loadProjects` setting `projectId`) does not call `resetPlan()`, so a previous project's plan preview or `crashResult` can stay on screen until the next user action; the backend fingerprint is the only guard and Apply refuses. Pre-existing — surfaced by this review, not introduced by the slice. Exit: reset the plan when the selection changes from the registry path. |

## P3-5 close-out findings (recorded 2026-11-21)

The P3-5 Settings slice (range `c4a290a..9fb2ed1`, backend `19fbc27`, frontend
`001d9f1`) was closed after a structured self-review rather than an independent
review: the reviewer subagent was unavailable in that session. The self-review
checked the changed paths of both commits against their allowlists (exact), the
merged gates (386 Rust / 169 UI, clippy, fmt, tsc and the production build), the
`storage_info` contract, the reuse of the existing providers, and two mutation
checks (removing the stale-response guard and disabling the error branch each
turned a settings test red). No BLOCKER and no MAJOR were found, so the slice was
closed per the user's instruction; the independent reviewer should still be run
over `c4a290a..9fb2ed1` when it becomes available, and any finding it adds belongs
in this section.

The rows below are the residual findings of the self-review. None affects data
safety or the recovery contract: the backend command is a pure read, and no
mutating command is reachable from the screen.

| Id | Review ref | Severity | Status | Item |
| --- | --- | --- | --- | --- |
| P35-1 | SELF-1 | NIT | ACCEPTED | `ui/src/pages/SettingsPage.tsx` (~:70-77, :95-102): a failed refresh clears the previously read payload, so the application-information and data-directory panels drop their last known values and show only the alert. Deliberate (a failed read must not keep stale values on screen) and consistent with the other pages; accepted, and the alert states the failure. Exit: only if a future UX decision prefers last-known values with an error banner. |
| P35-2 | SELF-2 | NIT | OPEN | `ui/src/pages/SettingsPage.tsx` (~:318-326): in a plain browser the preview payload has `exists: false`, so the panel renders the real "the directory does not exist; AgentUndo creates it the first time it stores data" hint under the preview note. The note keeps it honest, but the hint describes a real directory that the preview never resolves. Exit: a preview-specific state or badge instead of the missing-directory hint. |
| P35-3 | SELF-3 | NIT | OPEN | `ui/src/pages/SettingsPage.test.tsx`: the data-directory error branch is mutation-verified, but the application-information error branch and its clear-on-error path have no test, so disabling that branch would keep the suite green. Exit: an `appVersion` rejection test that fails when the version error branch is removed. |
| P35-4 | SELF-4 | NIT | OPEN | `ui/src/pages/SettingsPage.tsx` (~:115-123): `handleRefresh` owns the `refreshing` flag without a monotonic token. The Refresh button is disabled while the flag is set, so the UI cannot start two refreshes; the guard would only matter for a programmatic caller. Defence-in-depth, same class as P34-2. Exit: a request token, or a test that pins the disabled state while refreshing. |

## P3-9 close-out findings (recorded 2026-11-26)

The P3-9 background-monitoring slice was closed after a structured self-review: no
independent reviewer agent was available in that session, so no independent review
is claimed. The self-review checked the changed paths, the merged gates, and the
macOS runtime scenarios (hidden-window recording, pause/resume, single instance,
AppleEvent quit). The rows below are its residual findings; none affects data
safety, and the recovery write path is unchanged apart from the suppression
window around an apply.

| Id | Severity | Status | Item |
| --- | --- | --- | --- |
| P39-1 | MAJOR (process gap) | OPEN | The system tray, the tray menu, auto-start and the safe-exit path are written against the shared Tauri APIs but were only runtime-verified on macOS. Windows and Linux therefore remain **compile-verified, runtime-unverified**, the same rule that applies to `WIN-2`. Exit: runtime evidence (tray icon, menu actions, login item, quit) on both platforms. |
| P39-2 | MINOR | OPEN | Auto-start reads the real operating-system state at startup (the stored value was confirmed to follow it), but enabling and disabling the login item was never exercised in a release build, because doing so would leave a login item behind on the development machine. Exit: a manual enable/disable check on a clean machine, including removing the item by hand while AgentUndo runs. |
| P39-3 | NIT | OPEN | `desktop.rs`, `tray.rs` and the window-event handlers are exercised only by unit tests of the pure state machines (`DesktopState`, the monitor) and by manual scenario runs. `CloseRequested`, `ExitRequested`, tray clicks and the notifier bridge have no automated test, because they need a real Tauri event loop. Exit: an integration harness, or a documented manual checklist repeated per release. |
| P39-4 | NIT | ACCEPTED | Changes made while monitoring is paused are not reconstructed retroactively. The watcher only records what it observes, so a file changed during the pause is recorded at its next observation after resuming, compared against its last recorded revision. This is deliberate: replaying a paused interval would either need a full tree scan (recording every pre-existing file as created) or claim changes nobody observed. The behaviour is stated in the Settings screen in both languages. |

## P3-10 close-out findings (recorded 2026-11-26)

The P3-10 universal-integration slice was implemented and validated without an
independent reviewer agent: none was available in this session, so no independent
review is claimed. The changed paths, build, tests and the shared ingest path were
checked directly. The rows below are the residual findings.

| Id | Severity | Status | Item |
| --- | --- | --- | --- |
| P310-1 | MINOR | CLOSED | Fixed in P3-11. Original finding: `integration_repository.rs` claimed a deduplication key in its own transaction, then records the operation and change set in later transactions. If the process crashes between the claim and `complete_event`, the claim row keeps `change_set_id = NULL` and every retry reports "still being recorded" instead of recovering. No duplicate is written and no history is lost, but the delivery can stay stuck. Exit: reclaim a claim older than a bounded age inside one transaction, or record the claim and change set atomically. |
| P310-2 | MAJOR (process gap) | OPEN | P3-8, P3-9 and P3-10 have no independent read-only reviewer audit. Their close-outs used structured self-review, which is not a substitute and is not reported as independent review. Exit: an independent reviewer pass over each phase range, with any findings recorded here. |
| P310-3 | MINOR | OPEN | Migration 007 falls back to a plain index when a database already carries duplicate change sets for one operation. The fallback is covered by unit tests that construct the duplicate fixture directly, but it has not been exercised against a real pre-007 database copy. Exit: run the migration on a copied real database with duplicates and verify every row and owner survives. |
| P310-4 | NIT | CLOSED | Fixed in P3-11: `StorageEventSink` translates `AdapterEvent` into the shared ingest path. The watcher keeps recording directly because it owns its safety-checked reader, which is the same reader the sink uses. |

## P3-11 close-out findings (recorded 2026-11-26)

| ID | Severity | Status | Finding |
| --- | --- | --- | --- |
| P311-1 | MAJOR (process gap) | OPEN | No independent reviewer/subagent is available in this environment, so P3-8, P3-9, P3-10 and P3-11 are still unaudited by a read-only reviewer. The close-out used structured self-review and is **not** reported as independent review. Exit: independent reviewer pass over each phase range, findings recorded here. |
| P311-2 | MINOR | OPEN | Antigravity ships only installation detection. No documented machine-readable session or event source was verified. Exit: document a supported source and implement it when Google publishes one. |
| P311-3 | MINOR | OPEN | Claude Code claims are limited by the available sample: the observed sessions contained `<synthetic>` models and `billing_error` records and no real edit tool calls. Provider detection is deliberately not claimed. Exit: verify Edit/Write/tool_use and usage fields against a normal session. |
| P311-4 | NIT | OPEN | Cursor agent transcripts have no timestamps or token counts, so the adapter uses the file modification time and claims neither usage nor run state. Exit: verify any newer transcript format that carries these fields. |

## P3-12 close-out findings (recorded 2026-11-26)

| ID | Severity | Status | Finding |
| --- | --- | --- | --- |
| P312-1 | MAJOR (process gap) | OPEN | No independent reviewer is available in this environment, so P3-12 is unaudited by a read-only reviewer and is **not** reported as independently reviewed. Exit: independent reviewer pass over the P3-12 range. |
| P312-2 | MINOR | CLOSED | Fixed after the first P3-12 delivery: `crates/diff` evaluates every hunk (unique exact anchor, no overlap) and `crates/recovery` applies only the safe, selected hunks. `crates/recovery/tests/hunk_merge.rs` proves the untouched regions, another agent's lines and a manual edit stay byte for byte, and the plan fingerprint covers the merged content. |
| P312-3 | NIT | CLOSED | Fixed: the tree sends `unknown` for an unreported identity, `ScopeQuery`/`HierarchyFilter` translate it to `IS NULL`, and a model scope carries `routerUnset` (mutually exclusive with a router name). Verified by `an_unknown_router_scope_filters_with_is_null_instead_of_widening`, `a_model_scope_can_be_narrowed_to_a_router` and `tree_filters_narrow_by_identity_router_and_date`. |
| P312-4 | NIT | OPEN | The recovery tree is exercised by storage, recovery and UI helper tests but not by a live Tauri window interaction; the macOS runtime check covers planning/applying through the engine. Exit: click-through verification of expand, search, hunk selection and multi-select in the packaged app. |

### Carried forward to P3-16 (not closed by P3-12)

The P3-11 items P311-1 through P311-4 remain open and unchanged. The 5-second
watcher polling interval, the missing OpenCode live end-to-end run, the
unverified router attribution and the missing independent audit of P3-8 through
P3-12 all move to P3-16. They are not marked as completed by P3-12.

## P3-13 close-out findings (recorded 2026-11-27)

| ID | Severity | Status | Finding |
| --- | --- | --- | --- |
| P313-1 | MAJOR (process gap) | OPEN | No independent reviewer is available in this environment, so P3-13 is unaudited by a read-only reviewer and is **not** reported as independently reviewed. Exit: independent reviewer pass over the P3-13 range. |
| P313-2 | MINOR | OPEN | The packaged app was launched and its window verified through `CGWindowListCopyWindowInfo`, but `screencapture` is denied screen-recording permission and the window content is not exposed to `System Events`. No screenshot or click-through exists for the Live Monitoring screen. Exit: run the packaged-window click-through with screen-recording and accessibility permission. |
| P313-3 | MINOR | OPEN | No CPU/RAM measurement was recorded for the open and hidden window. AgentUndo does not sample its own process in this build, and external tool usage cannot be attributed, so the screen shows no estimate. Exit: add process-level sampling or measure with an external profiler and report both states. |
| P313-4 | NIT | OPEN | The "current session" window falls back to the last hour when no session start is known. This is visible in the scope note only indirectly. Exit: state the fallback in the empty state or the window selector. |

## P3-14 close-out findings (recorded 2026-11-27)

| ID | Severity | Status | Finding |
| --- | --- | --- | --- |
| P314-1 | MAJOR (process gap) | OPEN | No independent reviewer/subagent is available in this environment, so P3-14 is unaudited by a read-only reviewer and is **not** reported as independently reviewed. Exit: independent reviewer pass over the P3-14 range. |
| P314-2 | MINOR | CLOSED (2026-11-28) | Closed by P3-16: a real local Ollama run (`qwen3.8:27b`, local, therefore free) returned two validated review findings with `status=Completed`, and a real improvement run returned one anchored proposal after the `flatten_lines` fix. Recorded in `docs/p3-16-validation.md` section 3 and separate from the fixture suites. A free hosted provider was still not available, so the hosted adapter path remains fixture-only; that part of the exit condition is not claimed. |
| P314-3 | MINOR | OPEN | P3-16 captured the packaged provider screen and filled the form through the real window, but the save click did not create a provider row before the screen locked, so a complete click-through still does not exist. Exit: packaged-window click-through with screen-recording and accessibility permission, saving a provider and running a review. |
| P314-4 | NIT | CLOSED (2026-11-28) | Closed by P3-16: `crates/ai/src/review/engine.rs::tests::a_failed_second_batch_keeps_the_first_batch_findings` forces two batches through `probe_one_file_tokens()`, fails the second with a transient connection reset, and asserts the run is `partial` with the first-batch findings retained. |
| P314-5 | NIT | OPEN | The preview never shows a cost estimate because no reliable price source is integrated; `estimated_cost` therefore stays `null`. This is deliberate, not a silent zero. Exit: integrate a documented price source and record its provenance. |
| P314-6 | NIT | OPEN | Secret detection is best effort and the UI says so; no completeness claim is made. Exit: keep the wording, or extend the detector with evidence. |

### Carried forward to P3-16 (not closed by P3-14)

The P3-12 item P312-1 and P3-12 item P312-4, and the P3-13 items P313-1 through
P313-4, remain open and unchanged. P311-1 through P311-4 and the P3-10 items
also stay where they were. P3-14 does not mark any of them completed.

## P3-15 close-out findings (recorded 2026-11-27)

| ID | Severity | Status | Finding |
| --- | --- | --- | --- |
| P315-1 | MAJOR (process gap) | OPEN | No independent reviewer/subagent is available in this environment, so P3-15 is unaudited by a read-only reviewer and is **not** reported as independently reviewed. Exit: independent reviewer pass over the P3-15 range. |
| P315-2 | MINOR | CLOSED (2026-11-28) | Closed by P3-16: a real local Ollama run (`qwen3.8:27b`) produced `status=Completed proposals=1` with one anchored `bug_fix` hunk after the `flatten_lines` fix; before the fix the same setup produced zero proposals. Recorded in `docs/p3-16-validation.md` section 3. A free hosted run was not available and is not claimed. |
| P315-3 | MINOR | OPEN | P3-16 rendered the packaged improvement screen and captured it, but the preview → confirm → apply click-through was not completed before the screen locked (`P316-5`). Exit: packaged-window click-through with recorded evidence. |
| P315-4 | MINOR | OPEN | Apply, undo and redo are verified against a real temporary macOS filesystem through the recovery engine, but not by a click-through in the packaged app. The engine path and byte preservation are proven; the packaged runtime path is not. Exit: packaged macOS apply/undo/redo run with recorded evidence. |
| P315-5 | NIT | OPEN | New files, deletions and renames are not offered because the current safe apply path only replaces exact existing text. Exit: add explicit, separately confirmed support through the recovery engine. |
| P315-6 | NIT | OPEN | Cost stays `null` for improvements because no reliable price source exists (`P314-5`); the preview says so instead of showing zero. Exit: same as P314-5. |

### Carried forward to P3-16 (not closed by P3-15)

P311-1 through P311-4, P312-1, P312-4, P313-1 through P313-4 and P314-1 through
P314-6 remain open and unchanged. P3-15 does not mark any earlier item completed.

## P3-16 close-out findings (recorded 2026-11-28)

| ID | Severity | Status | Finding |
| --- | --- | --- | --- |
| P316-1 | MAJOR (process gap) | OPEN | No independent reviewer/subagent exists in this environment, so P3-16 is unaudited by a read-only reviewer and is **not** reported as independently reviewed. Everything in `docs/p3-16-validation.md` is structured self-review. Exit: independent reviewer pass over the P3-8 through P3-16 range. |
| P316-2 | MEDIUM | **CLOSED (2026-11-28)** | Closed by migration 017 (`change_set_facts`, a derived per-change-set read model with triggers on every write path) and by moving all five tree levels onto it. Measured at one million change sets in a release build, remeasured at the end of the phase: tool level **5835 ms → 288 ms**, agent level **3380 ms → 314 ms**, model level 372 ms, segment level 79 ms, leaf page 50 ms. The 500 ms objective is met, `EXPLAIN QUERY PLAN` shows a covering index walk and no table scan, and a test asserts the derived aggregate equals the live-table aggregate. Evidence: `docs/p3-16-performance-report.md` sections 3–5. |
| P316-3 | LOW | OPEN | `activity_page_deep` and the file-path filter grow linearly (272 ms and 379 ms at 1M change sets after 017; they were 799 ms and 1.1 s before) because offset paging and `instr(fc.path, ?)` cannot use an index. A text search on the tool level costs 1.08 s at 1M for the same reason: `LIKE '%…%'` cannot use an index and the search must also reach into `file_changes`. Exit: cursor-based paging, a path search structure and a prefix-capable search, measured at 1M. |
| P316-4 | MAJOR (process gap) | OPEN | No Windows or Linux runtime exists in this environment. The recovery engine has a dedicated Windows implementation (`anchor_windows.rs`) and `cargo clippy --all-targets` passes for the host, but neither target has been executed. Tray, autostart and safe exit are compile-only there (`P39-1`, `WIN-2`). Exit: platform runtime matrix in P3-17. |
| P316-5 | MINOR | OPEN | The packaged review and improvement flow is proven through the engine, the real provider and rendered screens, but the in-window preview → confirm → apply → undo click-through was not completed. A local Ollama provider was registered in the isolated database and the service was started, then the machine screen locked (`CGSSessionScreenIsLocked = 1`) and no click or screenshot was possible. Exit: one recorded packaged run of the full cycle. |
| P316-6 | MINOR | OPEN | The packaged language switch, full-screen mode and reduced-motion were not exercised. The native `<select>` opens outside the captured window and the screen later locked. i18n values are pinned by 289 UI tests. Exit: a packaged-window run of each. |
| P316-7 | NIT | OPEN | The macOS menu-bar extra is not exposed to the accessibility tree (`AXExtrasMenuBar` lists only system items), so the tray menu items cannot be listed or clicked programmatically on this OS. Exit: document the manual check, or add an in-app equivalent action that is automatable. |
| P316-8 | NIT | OPEN | Adding the 016 indexes alone slowed the filtered activity views (51 ms → 173 ms) because the planner had no statistics; `Storage::open` now runs `PRAGMA optimize` (measured at 15 ms). Revisit if SQLite changes its default analysis behaviour. |
| P316-9 | LOW | OPEN | The 017 read model grows the database by 167 MB at one million change sets (603 MB → 770 MB, +28 %): 58 MB of facts rows and 100 MB of two covering indexes. The trade is deliberate and measured — it buys a 7–18× faster tracking tree. Exit: revisit if a cheaper index layout appears, or shard/retire facts for history older than a retention window once a retention policy exists. |
| P316-10 | MINOR (environment) | OPEN | `tauri build` cannot run on this machine: the Homebrew `node@22` it shells out to fails to load `libsimdjson.36.dylib` (version 38 is installed), so the bundler never starts. The release bundle was assembled from `cargo build --release -p agentundo-app --features custom-protocol` plus the existing `.app` shell. The `custom-protocol` feature is mandatory; without it the window opens empty because the UI is not embedded. Exit: build on a machine with a working Node/tauri-cli, or vendor the CLI in CI. |
| P316-11 | LOW (measurement gap) | OPEN | The packaged app read ~225 MB RSS idle and ~243 MB after three real agent runs, against 134.6 MB in the earlier soak of the same product. The difference between the two builds was not isolated to a component, no series grew monotonically and the single 707 MB sample was never reproduced. Exit: sample per-component memory (webview vs. Rust) across a longer session and attribute the difference. |

### Fixes delivered by P3-16 (not debt)

| Item | Finding |
| --- | --- |
| Improvement proposals were silently rejected | A real model returned several source lines inside one `removed` array element joined by `\n`; the exact-match hunk applier splits content into lines, so the embedded newline never matched and a valid proposal was dropped. `flatten_lines` in `crates/ai/src/improvement/response.rs` now splits each element, keeps the anchor exact, and fails closed when the split does not match. Three regression tests pin it. Real-provider evidence: 0 proposals before, 1 after. |
| Claude Code transcripts could stay permanently unattributed | The first-sight scan read only the first record; a real transcript starts with bookkeeping records that carry no `cwd`, so the session was never attributed and the offset then skipped the metadata forever. The scan now reads up to 200 leading records and stops at the first working directory. Unit test `a_transcript_whose_first_record_has_no_cwd_is_still_attributed` plus real-transcript evidence. |
| The activity history scanned `file_changes` per change set | Migration `016_query_indexes` adds `file_changes_change_set_id_idx` and `change_sets_project_created_idx`. First activity page at 100k change sets went from 581 ms to 25 ms. |
| A real agent run recorded no changes at all (OpenCode) | Two defects in one reader. A tool call read while still `running` was treated as a change with no path, and the watermark advanced past it, so the finished call was lost; a non-completed call is now re-read on a later poll. The reader also read only one of the two stores OpenCode uses (`session_part` rows and `session_message.content` blocks); both are now read and merged by tool-call identity so a call is counted once and gets the model of its own message. Tests: `a_running_tool_call_is_read_again_once_it_finishes`, `a_part_row_takes_its_model_from_the_message_that_ran_it`. |
| A real Codex run was invisible | Three defects. The working directory was compared as a string, so `/tmp/x` and `/private/tmp/x` were different projects on macOS; both sides are now canonicalised and a reported path through a link is resolved. An unknown rollout file was read from its end, so a short `codex exec` run that ended between polls was skipped; a file written within fifteen minutes is now read from its first byte. The patch inside an `exec` bridge script had escaped newlines, so no path was found; the patch text is normalised before scanning and nothing is executed. Tests: `a_symbolic_link_spelling_of_the_root_still_matches`, `a_short_run_first_seen_when_it_ended_is_still_read`, `a_patch_inside_a_bridge_script_is_still_read`. |
| A change was recorded with no agent, segment or tree identity | Every poll builds a new sink, so the in-memory agent cache was empty; the fallback read the newest execution segment, which a session's first change has not created yet. The agent name the adapter reported is now stored on the session row and read first. Test: `a_change_in_a_later_poll_keeps_the_agent_the_session_reported`. |
| A rejected event still consumed the adapter cursor | The cursor was saved before the events were submitted, so a rejected submission advanced the watermark and lost the change. The cursor is now saved only when every event was accepted; retrying is safe through deduplication keys. |
| Background tracking went silent after startup | Every runtime handle is a clone sharing one inner state, and the polling thread held a clone of its own; dropping any temporary clone ran the `Drop` impl and stopped the shared thread. The `Drop` impl is removed and stopping belongs to the explicit shutdown paths. A test asserts a dropped clone leaves the thread running while an explicit stop still stops it. |

### Carried forward to P3-17 (not closed by P3-16)

WIN-1 through WIN-4, D-1, D-3, D-5, P31-1 through P31-8, P32-1 through P32-11,
P33-1 through P33-13, P34-1 through P34-9, P35-2 through P35-4, P39-1 through
P39-3, P310-2, P310-3, P311-1 through P311-4, P312-1, P312-4, P313-1 through
P313-4, P314-1, P314-3, P314-5, P314-6 and P315-1, P315-3 through P315-6 remain
open. P3-16 closed P314-2, P314-4 and P315-2 with real evidence (rows above) and
did not close any other earlier item. Where P3-16 partially exercised an open
item, its row now names that evidence so the next phase does not repeat it.
