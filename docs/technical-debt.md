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
- Windows support must never be described as "verified", "tested", or
  "release-ready" while `WIN-2` is open. The accurate statement is
  **compile-verified, runtime-unverified**.

Phase 2 (recovery and storage hardening) was closed for the macOS/Linux surface at
commit `d7b3447`. The items below are what remains open after that close-out.

## Register summary

| Id | Severity | Status | Area | Owner |
| --- | --- | --- | --- | --- |
| WIN-1 | MINOR | OPEN | Windows delete batch rollback | recovery-engineer |
| WIN-2 | MAJOR (process gap) | OPEN | Windows runtime verification | recovery-engineer |
| WIN-3 | NIT | OPEN | Windows handle-close ordering | recovery-engineer |
| WIN-4 | NIT | OPEN | Windows close exit condition | recovery-engineer |
| D-1 | NIT | OPEN | Post-read growth refusal branch untested | recovery-engineer |
| D-2 | NIT | ACCEPTED | `InspectError::too_large` clamped length | recovery-engineer |
| D-3 | NIT | OPEN | Windows-conditioned host test comment | recovery-engineer |
| D-4 | NIT | ACCEPTED | `pid=999999` stale-lock fixture fragility | recovery-engineer |
| D-5 | NIT | OPEN | UI badge on conflicting rows | desktop-engineer |
| P31-1 | MINOR | OPEN | Dead `requestError` state in projects page | desktop-engineer |
| P31-2 | MINOR | OPEN | Removal-guarantee wording pinned only in the English test | desktop-engineer |
| P31-3 | NIT | OPEN | Remove-dialog accessibility behaviour untested | desktop-engineer |
| P31-4 | NIT | ACCEPTED | Client-side "project restored" id heuristic | desktop-engineer |
| P31-5 | NIT | OPEN | `load_project` wording says "registered project" | desktop-engineer |
| P31-6 | NIT | OPEN | Loading flash on projects refresh | desktop-engineer |
| P31-7 | NIT | OPEN | Hand-rolled `TestRoot` fixture in `commands.rs` | desktop-engineer |
| P31-8 | NIT | OPEN | README Platforms line lacks the Windows caveat | orchestrator/docs |

The `P31-*` rows come from the P3-1 review (see the last section). Two further
MINOR items from the same review are scheduled work rather than debt: they are
recorded as `PLANNED (P3-2)` in that section and are deliberately not listed here.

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
| Status | OPEN |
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

### WIN-3 — Handle-close ordering cannot be pinned by a host test

| Field | Value |
| --- | --- |
| Severity | NIT |
| Status | OPEN |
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

### WIN-4 — Windows close exit condition

| Field | Value |
| --- | --- |
| Severity | NIT |
| Status | OPEN |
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
`F-3` are Windows-only code paths; their fixes are compile- and clippy-verified for
`x86_64-pc-windows-msvc` only, and their runtime proof is tracked by `WIN-2` and
`WIN-3` above.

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
| P31-3 | NIT-1 | NIT | OPEN | The remove dialog's accessibility behaviour (Escape, focus trap, focus restore, no backdrop dismiss) is implemented but untested. Exit: tests covering those four behaviours. |
| P31-4 | NIT-2 | NIT | ACCEPTED | The "project restored" notice relies on a client-side id heuristic, valid only while ids are `AUTOINCREMENT`-only; after an app restart a restoration shows "Project registered." instead. Accepted and documented in code; revisit with any identity-model change. |
| P31-5 | NIT-3 | NIT | OPEN | `src-tauri/src/recovery.rs` `load_project` doc and error wording say "registered project" although it deliberately resolves removed projects too (required by the history-preservation rule). Wording only. Exit: wording aligned with the behaviour. |
| P31-6 | NIT-4 | NIT | OPEN | Refreshing the projects list flashes the loading state over existing rows; a `loading && projects.length === 0` guard would avoid the flicker. |
| P31-7 | NIT-5 | NIT | OPEN | `src-tauri/src/commands.rs` `TestRoot` hand-rolls a temp-dir fixture because `tempfile` is not a `src-tauri` dev-dependency (adding it is an orchestrator-owned `Cargo.toml` change). Revisit when the root manifest is next touched. |
| P31-8 | NIT-7 | NIT | OPEN | `README.md` "Platforms" lists Windows without this register's caveat; add a one-line pointer to `docs/technical-debt.md` (see `WIN-2`: compile-verified, runtime-unverified). |

### Scheduled fixes from the same review (not debt)

Two MINOR findings are being fixed as small UI changes during the P3-2 integration.
They are tracked here so they are not duplicated as open debt and not forgotten;
they are removed from this table once the fix is merged and reviewed.

| Id | Review ref | Severity | Status | Item |
| --- | --- | --- | --- | --- |
| P31-S1 | MINOR-1 | MINOR | PLANNED (P3-2) | Escape pressed during a pending removal can swallow a removal failure. |
| P31-S2 | MINOR-3 | MINOR | PLANNED (P3-2) | The empty-state copy still gives stale "register with the AgentUndo CLI" guidance. |
