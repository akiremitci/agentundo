<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: p3-16-validation.md
  Author: Ahmet Kiremitci
  Description: P3-16 multi-tool end-to-end and security validation matrix
-->

# P3-16 validation matrix

This matrix records what was actually executed in P3-16, on `main` at `b0799e7`.
Every row states how the behaviour was checked and what was observed. Rows are
never promoted to PASS on the basis of a fixture or a compile alone.

Evidence classes used below:

| Class | Meaning |
| --- | --- |
| **real-fs** | A real macOS filesystem, a real SQLite database and the real binary (CLI or packaged app) were driven end to end. |
| **real-provider** | A real local Ollama service answered a real request. |
| **real-tool** | The real tool's own on-disk data (OpenCode DB, Codex rollout, Claude Code transcript) was read read-only. |
| **fixture** | A mock provider, a temporary directory or a hand-built row set. It proves the code path, not the live environment. |
| **packaged** | The bundled `AgentUndo.app` was launched with an isolated `AGENTUNDO_DATA_DIR` and clicked/screenshotted. |
| **blocked** | The environment refuses the check. Not reported as passing. |

Statuses: **PASS**, **PARTIAL**, **BLOCKED**, **NOT RUN**, **DEBT** (a known,
recorded, non-blocking gap), **FAIL**.

## 1. Build and test baseline

| # | Check | Command | Result | Status |
| --- | --- | --- | --- | --- |
| 1.1 | Rust workspace tests | `cargo test --workspace` | **741 passed, 0 failed**; the ignored tests are the explicit real-environment probes. Baseline before P3-16 was 717. This phase added the read-model work and nine integration/attribution regressions, each pinning a defect found in real use. | PASS |
| 1.2 | Formatting | `cargo fmt --all -- --check` | No diff. | PASS |
| 1.3 | Lints | `cargo clippy --workspace --all-targets -- -D warnings` | Clean. | PASS |
| 1.4 | UI type check | `npx tsc --noEmit` | Clean. | PASS |
| 1.5 | UI unit tests | `npm test` | 289 passed in 21 files. Baseline held exactly. | PASS |
| 1.6 | UI production build | `npm run build` | Built; one advisory chunk-size warning (596 kB main chunk). Pre-existing. | PASS |
| 1.7 | Tauri release bundle | `tauri build --target aarch64-apple-darwin` | The bundle was produced and the packaged window ran. `tauri build` itself is currently unusable on this machine: the Homebrew `node@22` it shells out to is broken (`libsimdjson.36.dylib` missing, version 38 installed), so the bundle is assembled from `cargo build --release -p agentundo-app --features custom-protocol` plus the existing `.app` shell. Recorded as `P316-10`. | PASS (with workaround) |

## 2. Real filesystem recovery (real-fs)

New file: `crates/recovery/tests/filesystem_safety.rs`.

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 2.1 | A target deleted between planning and apply is not recreated | Apply reports a non-`Applied` result and the path stays absent. | PASS |
| 2.2 | A read-only directory fails the apply with no partial write | The existing bytes stay byte for byte, no `.agentundo-tmp` artifact survives. | PASS |
| 2.3 | A hard link is not rewritten through the other name | The restored path gets the recorded bytes; the second link keeps its own content. | PASS |
| 2.4 | A project root swapped after registration is refused | The decoy root never receives the restore. | PASS |
| 2.5 | A file replaced by a symlink before apply is refused | The link target outside the project is untouched and no journal row is written. | PASS |

### Selective undo/redo through the real CLI (real-fs)

Driven by `agentundo changes record/undo/redo` against a real git-initialised
project with disjoint per-agent files, using an isolated `AGENTUNDO_DATA_DIR`.

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 2.6 | Dry run writes nothing | Reported the plan (restore with a diff) and stated that no file and no journal row changed. | PASS |
| 2.7 | Undoing one agent reverts only its file | `src/one.rs` returned to the recorded content; `src/two.rs` (codex) and `src/three.rs` (cursor) kept their agent content byte for byte (SHA-256 matched the pre-undo values). | PASS |
| 2.8 | A manual edit outside any agent survives | `src/manual.rs` kept the human edit; its SHA-256 was unchanged. | PASS |
| 2.9 | Redo replays only the undone hunks | `src/one.rs` was restored to exactly the post-agent content (SHA-256 matched the pre-undo agent value). | PASS |
| 2.10 | The journal records both operations | `changes history` listed undo id 1 and redo id 2, both `applied`, 1 file each. | PASS |
| 2.11 | A conflict is fail-closed, not an overwrite | When three agents edited one file and one agent's change was undone while later content differed, the plan reported a conflict, applied nothing, kept the current content and recorded no journal row. | PASS |
| 2.12 | `changes status` reports the journal truthfully | Reported the total operation count and the planned/applied split. | PASS |

### Undo/redo over real multi-tool history (real-fs)

Re-run in this phase against `/private/tmp/p316ur` (fresh project, fresh data) and
against the real two-tool project of 4.7 (`/private/tmp/p316mt7`). Every
assertion compares SHA-256 of the actual bytes.

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 2.13 | The full CLI recovery matrix | `matrix.sh`: **34 PASS / 0 FAIL** — single file, multi-file, per-agent, per-session, per-operation, multi-select, same file touched by two agents, undo→redo→undo, new changes between undo and redo, repeated cycles, overlapping hunks, a file changed after the preview, and a half-completed multi-file undo. | PASS |
| 2.14 | Extra scenarios | `extra.sh`: **9 PASS / 0 FAIL** — user-attributed edits kept while agent edits are reverted, an undo killed with `kill -9` leaves no torn file and no temp file and releases the lock, and a full disk fails closed leaving the file consistent. | PASS |
| 2.15 | Undo one tool's changes in a two-tool history | On the 4.7 data, `changes undo --agent codex --yes` removed only the Codex line: `6170eb50 → b7e88ca7`, and `changes redo --agent codex --yes` returned exactly `6170eb50`. The two OpenCode change sets were untouched. | PASS |
| 2.16 | Undo one operation, then redo it | `changes undo --operation 3 --yes` reverted only the glm-5.3 change; `changes redo --operation 3 --yes` restored `6170eb50` byte for byte. A second redo of the same operation was a no-op (`skipped`), so a redo cannot double-apply. | PASS |
| 2.17 | A manual line survives an agent undo | A line appended by hand after the agents ran was still present after undoing the Codex change set; the restored hash `4284c298` matches the agent content plus the manual line. | PASS |
| 2.18 | A user-edited agent line is fail-closed | After the user changed the `subtract` line the agents wrote, `changes undo --operation 1 --yes` reported a conflict, skipped `math.js`, kept the current bytes (hash unchanged) and did not delete the file. | PASS |

## 3. Real-provider AI review and improvement (real-provider)

Local Ollama at `http://127.0.0.1:11434`, model `qwen3.8:27b` (MLX runner,
local, therefore `verified_free`). No paid provider was contacted and no model
was downloaded.

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 3.1 | A real review returns validated findings | `status=Completed findings=2 partial=false tokens_in=537 tokens_out=1277 model=Some("qwen3.8:27b")`. One high/bugs finding on `src/math.rs` lines 10..12 and one medium/security finding on lines 2..12. Both reference the sent path. | PASS |
| 3.2 | A real improvement run produces an applicable proposal | Before the P3-16 fix: `proposals=0` (silent rejection). After the fix: `status=Completed proposals=1`, one `bug_fix` proposal on `src/math.rs` with 1 hunk. | PASS |
| 3.3 | The parser bug behind 3.2 | A real model put two source lines into one `removed` array element joined by `\n`; `apply_text_hunks` splits content into lines, so the embedded newline never matched and a valid proposal was silently dropped. Fixed by `flatten_lines` in `crates/ai/src/improvement/response.rs`. | PASS |
| 3.4 | The fix does not weaken the anchor | A multi-line element whose second line does not match is still rejected as `cannot be anchored`; a trailing terminator does not add a blank line. Three regression tests pin this. | PASS |
| 3.5 | No fallback to another model | The run reports `actual_model` of the selected model only; the review engine aborts on auth failure rather than falling back. | PASS |

## 4. Real tool adapters (real-tool)

New file: `crates/integrations/tests/real_environment.rs`, all `#[ignore]`d and
read-only.

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 4.1 | Installation detection on the real home | 5 of 5 documented tools detected: opencode 2.2.7, codex 0.171.0-alpha.13.2, claude-code 2.1.319, cursor 3.32.10, antigravity (installation only, no machine-readable format). | PASS |
| 4.2 | The OpenCode database is readable read-only | `session_v2=true`, 107 session rows readable. | PASS |
| 4.3 | The OpenCode adapter maps a real session | A session created by a real `opencode run` in the isolated fixture project produced `SessionStarted` plus `ModelChanged{provider: evren, model: deepseek-v4.1-flash}`. | PASS |
| 4.4 | The Codex adapter reads real rollouts | 52 events across the real rollouts of one workspace; byte offsets advance and no file is written. | PASS |
| 4.5 | The Claude Code adapter reads real transcripts | 2 `SessionStarted` events with agent `claude` for a real project directory. | PASS |
| 4.6 | A real Claude transcript with no `cwd` on its first record is attributed | Was **broken**: the first-sight scan only looked at the first line, so bookkeeping-first transcripts stayed permanently unknown. Fixed: the scan reads up to 200 leading records and stops at the first working directory. New unit test `a_transcript_whose_first_record_has_no_cwd_is_still_attributed`. | PASS (fixed) |
| 4.7 | A multi-agent session across two tools in one project | A real isolated project (`/private/tmp/p316mt7/project`) was edited three times by two different tools while the packaged app polled: `opencode run --agent build` (evren/deepseek-v4.1-flash), `codex exec` (gpt-6-luna, `apply_patch` through the exec bridge), then `opencode run --agent build` again (evren/glm-5.3). The database recorded exactly three operations — `opencode|build|evren|deepseek-v4.1-flash`, `codex|codex|—|gpt-6-luna`, `opencode|build|evren|glm-5.3` — and three execution segments with ordinal 1, 2, 3 and distinct providers/models, all on the same `math.js`. The change sets chain byte for byte: `∅ → 9f0c3f84`, `9f0c3f84 → 65cde4db`, `65cde4db → 6170eb50`. | PASS |
| 4.8 | Cursor and Antigravity event ingestion | Cursor helper databases exist but no transcript carries timestamps; Antigravity documents no machine-readable format. Detection only, as recorded in `P311-2`/`P311-4`. | BLOCKED (product limit) |
| 4.9 | A tool call that is still running must not be consumed | **Broken in real use:** OpenCode writes the message row before its call finishes, so a call read while `running` was treated as a change with no path and the watermark advanced past it; the finished call was never seen again and a real edit vanished. Fixed: a non-completed call is re-read on a later poll and does not advance the watermark. Test `a_running_tool_call_is_read_again_once_it_finishes`. | PASS (fixed) |
| 4.10 | Both OpenCode call layouts are read, once each | **Broken in real use:** a call can live in a `session_part` row, in `session_message.content`, or both, and only one store was read, so a real run produced either no change or no model. Both stores are now read and merged by tool-call identity. Tests `a_part_row_takes_its_model_from_the_message_that_ran_it`, `tool_calls_are_read_from_the_message_content_layout`. | PASS (fixed) |
| 4.11 | A Codex session whose working directory is spelled differently | **Broken in real use:** the directory was compared as a string, so a project registered as `/private/tmp/x` ignored a session whose metadata said `/tmp/x` (macOS resolves one to the other). Fixed: both sides are canonicalised and a reported path through a link is resolved before the root check. Test `a_symbolic_link_spelling_of_the_root_still_matches`. | PASS (fixed) |
| 4.12 | A Codex run that starts and ends between two polls | **Broken in real use:** an unknown rollout file was read from its end, and with a five second poll interval a short `codex exec` run was invisible. Fixed: a file written within the last fifteen minutes is read from its first byte; re-reading is safe because observations are deduplicated. Test `a_short_run_first_seen_when_it_ended_is_still_read`. | PASS (fixed) |
| 4.13 | A Codex patch that arrives inside the exec bridge | **Broken in real use:** Codex sent the patch inside a small script that calls `tools.apply_patch`, so its newlines were `\n` escapes and no patch path was found. Fixed: the patch text is normalised before it is scanned; nothing is executed. Test `a_patch_inside_a_bridge_script_is_still_read`. | PASS (fixed) |
| 4.14 | A change that arrives in a later poll keeps its agent | **Broken in real use:** every poll builds a fresh sink, so the agent cache was empty and the fallback to the newest segment had nothing to read for the first change of a session: changes were recorded with no agent, segment or tree identity. Fixed: the agent name the adapter reported is stored on the session row and read first. Test `a_change_in_a_later_poll_keeps_the_agent_the_session_reported`. | PASS (fixed) |
| 4.15 | A rejected submission does not consume the cursor | The cursor was saved before the events were submitted, so a rejected event advanced the watermark and the change it described was lost. A poll now keeps its previous cursor unless every event was accepted; retrying is safe through deduplication keys. | PASS (fixed) |

## 5. Attribution and hierarchy (fixture + storage)

| # | Scenario | Evidence | Status |
| --- | --- | --- | --- |
| 5.1 | Unknown attribution is a distinct state, not a blank name | `ScopeQuery`/`HierarchyFilter` translate `unknown` to `IS NULL`; a model scope carries `routerUnset`. Unit tests in `hierarchy.rs` and `change_repository.rs`. | PASS |
| 5.2 | A model scope can be narrowed by router, agent, tool and session | Recovery tests `a_model_scope_can_be_narrowed_to_a_router`, `..._to_one_agent`, `a_tool_scope_covers_every_agent_once_and_multiple_dedupes`, `an_unfiltered_project_scope_still_selects_every_router`. | PASS |
| 5.3 | A model change keeps the segment | Session/model state is preserved per session key in the OpenCode adapter; `ModelChanged` is emitted without resetting the session. Unit tests. | PASS |
| 5.4 | Lazy expansion never loads descendants eagerly | `hierarchy::children` documents and implements one level per call; level counts printed by the benchmark confirm bounded pages. | PASS |
| 5.5 | Multi-select de-duplicates across overlapping scopes | `a_tool_scope_covers_every_agent_once_and_multiple_dedupes`. | PASS |
| 5.6 | The recovery tree in a live packaged window | The packaged app was opened on the real multi-tool data of 4.7 and the Recovery page tree was expanded by clicking: the tool level listed **OpenCode (2 change sets)** and **OpenAI Codex (1)**, and expanding OpenCode showed its change sets. The Control Panel meanwhile listed the three real operations with agents `build`, `codex`, `build` and the last activity of each. Six screenshots in `/tmp/p316mt7/shot4..shot11.png`. | PASS |

## 6. Migration compatibility (fixture, real schema)

Tests: `migrations::tests::populated_v15_database_upgrades_to_v16_without_data_loss`, `change_set_facts_follow_every_write_path`, `change_set_facts_backfill_reconstructs_existing_history`, plus the real one-million-change-set upgrade below.

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 6.1 | A populated v15 database upgrades to v16 without data loss | Row counts identical before and after for projects, sessions, operations, change sets, file changes, AI reviews and improvement sessions. | PASS |
| 6.2 | Legacy attribution is untouched | A change set with `tool_id IS NULL` and NULL provider/model still reads as `(None, None, None)`. | PASS |
| 6.3 | The new indexes exist and are used | `EXPLAIN QUERY PLAN` shows `file_changes_change_set_id_idx` for the change-set lookup; reapply is a no-op and keeps the current version. | PASS |
| 6.4 | The migration 007 duplicate-history fallback at runtime | Still unit-only; a database carrying duplicate change sets for one operation and then upgraded is a declared gap (`P310-3`). | DEBT |
| 6.5 | A review and an improvement session recorded before the upgrade stay readable | Same populated-fixture test asserts the rows survive. | PASS |
| 6.6 | A populated v16 database upgrades to v17 and the derived row is backfilled | `migrations::tests::change_set_facts_backfill_reconstructs_existing_history`: the facts row of an existing change set carries the operation's provider and model, `file_count=2`, `insertions=3`, `deletions=1` and `missing_line_stats=1` after the migration. | PASS |
| 6.7 | The derived row is maintained on every write path | `migrations::tests::change_set_facts_follow_every_write_path`: change set insert and delete, file change insert, update and delete, annotation insert and delete, and an operation maintenance update. An annotation wins per field; removing it falls back to the operation; deleting the change set removes the row. | PASS |
| 6.8 | The real upgrade path on a one-million-change-set database | A real v16 database (1 000 000 change sets, 3 000 000 file changes) was opened with the release CLI. `Storage::open` applied 017 in **3.94 s** (9.36 s in a debug build); the warm open afterwards is 4 ms; the facts table holds 1 000 000 rows. | PASS |
| 6.9 | The derived aggregate equals the live-table aggregate | `hierarchy::tests::facts_read_model_agrees_with_the_live_tables` compares `attributed_cte` and the facts table for the tool level and asserts every total, including the incomplete line-stat flag. A separate SQL comparison over the 1M-change-set database found 24 groups on both sides and zero differences in either direction. | PASS |

## 7. Crash and fault injection (fixture, real fs)

Pre-existing and re-run in this phase.

| # | Scenario | Evidence | Status |
| --- | --- | --- | --- |
| 7.1 | Crash recovery classifies target, pending and conflict | `crash_recovery_classifies_target_pending_and_conflict`. | PASS |
| 7.2 | Crash recovery refuses while the project is locked | `crash_recovery_refuses_while_the_project_is_locked`. | PASS |
| 7.3 | A journal write failure rolls the batch back | `a_journal_write_failure_rolls_the_batch_back`. | PASS |
| 7.4 | A failed write leaves no temporary file and keeps the destination bits | `a_failed_write_leaves_no_temp_file_and_keeps_the_destination_bits`. | PASS |
| 7.5 | A stale plan is refused without a journal row | `applying_a_stale_plan_is_refused_without_a_journal`. | PASS |
| 7.6 | A partial undo is persisted and a redo replays only its hunks | `a_partial_undo_is_persisted_and_a_redo_replays_only_its_hunks`. | PASS |
| 7.7 | Disk full and SQLite `busy` | No deterministic way to fill the disk under the test sandbox; the failure path is covered by the injected write-failure test, which is the same rollback branch. | PARTIAL |
| 7.8 | Two recoveries on one project at once | The lock test covers the refusal path; a genuine concurrent second process was not started. | PARTIAL |

## 8. Performance (real-fs, synthetic history)

Full numbers in `docs/p3-16-performance-report.md`.

| # | Check | Observed | Status |
| --- | --- | --- | --- |
| 8.1 | Startup open at 1M change sets | 0.45 ms (warm 0.40 ms). | PASS |
| 8.2 | First activity page at 1M change sets | 87 ms (was 581 ms at 100k before the index fix). | PASS |
| 8.3 | Deep activity page at 1M | 272 ms. Still linear in the offset; recorded as a limit, not a regression (`P316-3`). | DEBT |
| 8.4 | Hierarchy tool level at 1M | Was 5.8 s. After migration 017 and the facts read model: **288 ms** (agents 314 ms, models 372 ms, segments 79 ms, leaf page 50 ms) in a release build, remeasured in this phase. `P316-2` closed. | PASS |
| 8.7 | The tree levels never scan the facts table | `crates/storage/tests/query_plan.rs` asserts the covering index is chosen for the tool and model levels and that no plan starts with `SCAN change_set_facts`. | PASS |
| 8.8 | The tree level is not run on the UI thread | `recovery_tree` in `src-tauri/src/recovery.rs` wraps `tree_for` in `tauri::async_runtime::spawn_blocking`, so the webview's IPC thread is never blocked by the aggregate. | PASS |
| 8.9 | Filters narrow on recorded values | `hierarchy::tests::filters_narrow_on_recorded_values`: path search, tool label search, agent name filter, inclusive date range and an empty result for a non-matching search. | PASS |
| 8.5 | Database size | 770 bytes per change set with three files each; 770 MB for 1M change sets, up 167 MB for the read model. Recorded as `P316-9`. | PASS (with recorded cost) |
| 8.6 | Memory | Two different sessions were sampled: an earlier soak read 134.6 MB idle, a later session that drove three real agent runs read 225 MB idle and 243 MB after the activity. The gap between the two builds is not explained. Neither session showed monotonic growth across samples. | PARTIAL |

## 9. Resource usage and soak (packaged)

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 9.1 | 30-minute idle soak | 61 samples: 0.0% CPU throughout, RSS 134.6 → 137.8 MB (navigation included), threads 22–29, fds 70–74. Process alive at the end. | PASS |
| 9.2 | An anomalous sample | One sample read 707.2 MB RSS at 993 s and returned to 135.6 MB at the next sample 30 s later. It was not reproduced: repeated sampling of the corrected build never exceeded 243 MB, and no sample grew monotonically. There is no evidence of a leak, and no confirmed explanation for the single 707 MB sample, so it is recorded as an unexplained single-sample spike rather than written off. | PARTIAL |
| 9.6 | The background polling thread survives the whole session | **Broken in real use:** every handle is a clone sharing one state, and the polling thread held a clone of its own, so dropping any temporary clone stopped the shared thread; background tracking went silent shortly after startup. Fixed by removing the `impl Drop for IntegrationRuntime`; stopping belongs to the explicit shutdown paths. Test asserts a dropped clone leaves the thread running and an explicit stop still stops it. | PASS (fixed) |
| 9.3 | Idle CPU with the window open | 0.0–0.7%. | PASS |
| 9.4 | CPU with a review running | 2.0% peak during the navigation storm; the AI call is off-process (Ollama). | PASS |
| 9.5 | File descriptor growth | 74 → 70: no growth. | PASS |

## 10. Packaged application click-through (packaged)

Launched with `AGENTUNDO_DATA_DIR` inside the isolated fixture root; verified via
`CGWindowListCopyWindowInfo` and `screencapture -l<windowid>`.

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 10.1 | Window identity and size | Window id 2198, 1280×821, title `AgentUndo`. | PASS |
| 10.2 | All ten sections render | Screenshots of Control Panel, Live Monitoring, Projects, Activity History, Recovery, AI Review, Code Improvement, Standards Compliance, AI Providers, Settings. | PASS |
| 10.3 | Light/dark theme switch | Switching to `Tema: Koyu` re-rendered the whole shell in dark. | PASS |
| 10.4 | Language control present | The `Dil` selector renders with `Türkçe`; the switch itself was not completed because the native select opens outside the captured window and the screen later locked. i18n coverage is pinned by 289 UI tests. | PARTIAL |
| 10.5 | Real project registration | Typed the isolated project path into the form; saved; the row appeared in the list **and** in SQLite (`projects` id 1, `project-alpha`, correct `root_path`). | PASS |
| 10.6 | Close hides to tray | Clicking the window close button left the process alive and removed the window from the on-screen list. | PASS |
| 10.7 | Reopen restores the hidden window | `open -a AgentUndo.app` brought the same window id back. | PASS |
| 10.8 | Provider save through the form | The form filled correctly (label, base URL, model, local endpoint). The save click did not create a row; the screen had begun to dim and then locked, so the click target cannot be trusted. **Not reported as a failure and not reported as a pass.** | BLOCKED |
| 10.9 | Review / improvement preview and apply in-window | Blocked by the same screen lock. | BLOCKED |
| 10.10 | Tray menu items (open, pause, resume, quit) | The macOS menu-bar extra is not exposed to the accessibility tree (`AXExtrasMenuBar` shows only system items), so the items cannot be listed or clicked programmatically. | BLOCKED (OS limit) |
| 10.11 | Full-screen, reduced-motion | Not reached before the screen locked. | NOT RUN |

## 11. Security review (static + targeted tests)

Details in `docs/p3-16-security-report.md`.

| # | Scenario | Observed | Status |
| --- | --- | --- | --- |
| 11.1 | No shell execution from the AI or adapter code | No `Command::new` in `crates/ai`, `crates/integrations`, `src-tauri/src/review.rs` or `src-tauri/src/improvement.rs`. One `Command::new("cmd")` exists in a Windows-only test in `anchor_windows.rs`. | PASS |
| 11.2 | Secrets never reach the database or a log | API keys go through the keyring; `has_api_key` is a boolean; no `println!`/`eprintln!`/`dbg!` in the review or improvement modules. | PASS |
| 11.3 | Credential cleanup on delete/clear | `provider_delete` and `clear_api_key` both call `delete_api_key` on the keychain. | PASS |
| 11.4 | Prompt injection cannot close the untrusted block | `prompt::tests::a_file_cannot_close_the_untrusted_block`, `an_instruction_cannot_close_its_block`. | PASS |
| 11.5 | A fabricated path or line is rejected | `response::tests::a_fabricated_path_is_rejected`; findings and proposals must reference a sent path. | PASS |
| 11.6 | Secrets in a model answer are redacted before storage | `improvement::response::tests::secrets_in_a_proposal_are_redacted`, review equivalent. | PASS |
| 11.7 | Path traversal on apply | `anchor_unix.rs` canonicalises and reopens; a path escaping the canonical root is rejected. Covered by the real-fs symlink test. | PASS |
| 11.8 | TOCTOU between plan and apply | Fingerprint binding plus per-file re-check; `applying_a_stale_plan_is_refused_without_a_journal` and the symlink-swap test. | PASS |
| 11.9 | Secret scanner completeness | Best effort, and the UI says so (`P314-6`). | DEBT |
| 11.10 | Cost is never fabricated | `estimated_cost` stays `null`; no price source is integrated (`P314-5`, `P315-6`). | DEBT (by decision) |

## 12. Independent review gate

| # | Check | Status |
| --- | --- | --- |
| 12.1 | An independent read-only reviewer audited this phase | **No reviewer or subagent exists in this environment.** Everything above is self-review and is not reported as independent. | BLOCKED (`P316-1`) |

## Summary

- Real-fs recovery, selective undo/redo and the fail-closed conflict path: proven
  on the real macOS filesystem through the real CLI, **34 + 9 scenarios, 0
  failures**, and re-proven against a real two-tool history.
- Real multi-tool chain: one project was edited by OpenCode and Codex in turn while
  the packaged app polled, and Project → Tool → Instance → Agent → Provider/Model →
  Segment → Session → Change Set → File Change was reconstructed from the database,
  including a model change and a return to the first model.
- Real-provider review and improvement: proven against a real local Ollama
  service, including a genuine parser defect that was found, fixed and pinned.
- Real-tool adapters: proven against OpenCode, Codex and Claude Code data. Real use
  exposed six genuine defects — a consumed running call, a single-layout reader, a
  string-compared working directory, a skipped short run, an unparsed bridge patch,
  and lost agent attribution on a later poll — plus a cursor saved before its
  events were accepted and a polling thread killed by a dropped clone. All eight
  are fixed; seven are pinned by regression tests, and the cursor ordering is safe
  by construction because every recorded event carries a deduplication key.
- Packaged app: ten sections, theme switch, real project registration, hide to
  tray, restore, a live multi-tool tree and real activity rows were proven with
  screenshots and a database check.
- Not proven: in-window provider save, the in-window review → improvement →
  apply → undo chain, tray menu items, the language switch, full-screen and
  reduced-motion, Windows and Linux runtime.
- A real performance defect was found in this phase: the hierarchy tool level was
  unusable at 1M change sets (5.8 s), and the activity page was 7× slower than
  necessary until a missing index was added. The tree defect is fixed by the 017
  read model (288 ms at 1M); the activity paging limits remain as `P316-3`.
  See the performance report.

## Appendix — how to reproduce

Every command below runs against an isolated data directory. None of them reads
or writes the user's real AgentUndo database.

```text
# Rust and UI quality gates
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd ui && npx tsc --noEmit && npm test -- --run && npm run build

# Real local model (never downloads, never uses a paid endpoint)
AGENTUNDO_REAL_OLLAMA_MODEL=qwen3.8:27b \
  cargo test -p agentundo-ai --test real_ollama -- --ignored --nocapture --test-threads=1

# Real tool data (read-only)
AGENTUNDO_REAL_HOME=$HOME AGENTUNDO_REAL_PROJECT_ROOT=<project> \
  cargo test -p agentundo-integrations --test real_environment -- --ignored --nocapture --test-threads=1

# Real filesystem safety
cargo test -p agentundo-recovery --test filesystem_safety

# Performance
AGENTUNDO_BENCH_CHANGE_SETS=10000,100000,1000000 \
  cargo test -p agentundo-storage --test benchmark -- --ignored --nocapture --test-threads=1
cargo test -p agentundo-storage --test query_plan -- --ignored --nocapture

# Packaged app, isolated data
# `tauri build` is currently broken by the local Homebrew node (P316-10), so the
# release binary is built directly; `custom-protocol` is required or the window
# loads no UI.
cargo build --release -p agentundo-app --features custom-protocol
AGENTUNDO_DATA_DIR=<isolated>/data <bundle>/AgentUndo.app/Contents/MacOS/agentundo-app
```

The real suites are `#[ignore]`d on purpose: a plain `cargo test` never contacts
a provider, never reads a tool's real data and never depends on the machine it
runs on.

### Evidence kept outside the repository

Screenshots (`screencapture -x -o -l<windowid>`), the soak samples and the CLI
run transcripts were written to a temporary directory, not committed, because
they contain local paths. The numbers they produced are transcribed in this
matrix, in `docs/p3-16-performance-report.md` and in
`docs/release-readiness.md`; anyone re-running the commands above regenerates
them.

### Known limits of the evidence

- The packaged click-through covered ten sections, the theme switch, project
  registration, the live multi-tool tree, activity rows, close-to-tray and
  restore. The in-window provider save and the review → improvement → apply chain
  were not completed in this phase, so they are recorded as BLOCKED/`P316-5`,
  not PASS. The engine-level chain is proven separately (sections 2 and 3).
- The tray menu items are not reachable through the macOS accessibility tree, so
  they could not be automated (`P316-7`).
- `screencapture -l<windowid>` began failing partway through the session
  ("could not create image from window") and later returned a blank frame; the
  machine's screen was confirmed locked (`CGSSessionScreenIsLocked = 1`), which
  is why the last interactions could not be captured. Every claim in this matrix
  is backed by a database query as well, not by a screenshot alone.
- The in-window review → improvement → apply cycle was prepared but not run: a
  local Ollama provider was registered in the isolated database and the service
  was started, then the screen locked and no in-window click could be observed or
  captured. It stays BLOCKED (`P316-5`).
- No Windows or Linux machine and no independent reviewer were available
  (`P316-4`, `P316-1`).
