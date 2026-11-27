<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: p3-16-security-report.md
  Author: Ahmet Kiremitci
  Description: P3-16 security review of the AI, adapter, recovery and apply paths
-->

# P3-16 security report

Scope: the code that handles untrusted model output, untrusted tool data and
filesystem writes — `crates/ai`, `crates/integrations`, `crates/recovery`,
`src-tauri/src/review.rs`, `src-tauri/src/improvement.rs`.

This was a manual, static review plus the targeted tests named below. It is
**not** an independent audit: there is no reviewer or subagent in this
environment (`P316-1`).

## 1. Threat model

| Asset | Threat |
| --- | --- |
| The user's source tree | A model or a compromised agent answer makes AgentUndo write outside the project, overwrite unrelated content, or run a shell command. |
| API credentials | A key is written to SQLite, echoed into a log, or left in the keychain after the provider is deleted. |
| The user's decision | A suggestion is applied without showing what changes, or a stale plan is applied silently. |
| The model request | Injected file content escapes the untrusted block and becomes an instruction. |
| Other projects | Data from one project leaks into a review or an apply of another. |

## 2. Findings

### 2.1 No command execution from untrusted input — PASS

`grep` over `crates/ai`, `crates/integrations`, `src-tauri/src/review.rs` and
`src-tauri/src/improvement.rs` finds no `Command::new`, no `sh -c` and no
`std::process` use. The single `Command::new("cmd")` in the workspace is inside a
Windows-only test in `crates/recovery/src/anchor_windows.rs` and never runs on a
user path. A model answer therefore cannot cause a process to start.

### 2.2 A model answer cannot choose where to write — PASS

A review finding and an improvement proposal must reference a path that was
actually sent in the request (`response::tests::a_fabricated_path_is_rejected`).
The apply path then resolves the path against the canonical project root:
`anchor_unix.rs` canonicalises and reopens the file, and a path that resolves
outside the canonical root is rejected with "path escapes the canonical project
root". This is proven on the real filesystem by
`filesystem_safety::a_file_replaced_by_a_symlink_before_apply_is_refused`.

### 2.3 Apply is fail-closed on a changed file — PASS

Every hunk must have one unique exact anchor in the current content, and the
whole file must match the recorded state unless the user explicitly overrides one
conflicted path. A plan carries a fingerprint of the selection, and
`applying_a_stale_plan_is_refused_without_a_journal` proves a stale plan is
refused before anything is written. The real-CLI run in this phase confirmed the
observable behaviour: with three agents on one file and later content, the undo
reported a conflict, applied nothing, kept the current bytes and wrote no journal
row.

### 2.4 Prompt injection is contained — PASS

File content and the custom instruction are each wrapped in a delimited
untrusted block and a helper strips any attempt to close the block
(`prompt::tests::a_file_cannot_close_the_untrusted_block`,
`an_instruction_cannot_close_its_block`). The prompt states that everything
inside is data.

### 2.5 Credentials — PASS

- API keys are stored with the `keyring` crate in the platform keychain, never in
  SQLite. `has_api_key` is a boolean derived from the keychain.
- Deleting a provider and clearing a key both call `delete_api_key`
  (`src-tauri/src/review.rs`), so a removed provider leaves no orphan secret.
- No `println!`, `eprintln!` or `dbg!` exists in the review or improvement
  modules, so a key cannot reach a log through them.
- The keychain falls back to an in-memory store only for tests.

### 2.6 Secrets in a model answer — PASS, best effort

Recognised credentials in a proposal are redacted before storage
(`improvement::response::tests::secrets_in_a_proposal_are_redacted`), and file
secrets are redacted before the prompt is built. The detector is a pattern
matcher: it is documented as best effort in the UI and in `P314-6`, and no
completeness claim is made. A secret in an unrecognised format can still be sent.

### 2.7 Cost is never fabricated — PASS by decision

`estimated_cost` stays `null` when no reliable price source exists. The preview
says so instead of showing zero (`P314-5`, `P315-6`).

### 2.8 Timeout, cancellation and retry — PASS

A cancellation token is checked before each call. Retry is bounded and applies
only to transient failures; an authentication failure aborts without a fallback
to another provider or model
(`an_authentication_failure_aborts_without_fallback`). A cancellation before the
first call makes no request (`a_cancelled_token_makes_no_call`).

### 2.9 Cross-project isolation — PASS

A review and an improvement resolve their scope from an exact identity query for
one project; the scope is stored with the session and the fingerprint covers the
selection, so a plan built for one project cannot be applied to another. The
real-CLI run used one isolated data directory per project and the second project
never appeared in the first one's history.

## 3. Residual risk

| Risk | Why it stays open |
| --- | --- |
| A `sk-` style secret in an unusual layout is sent to the model | The detector is a pattern matcher by design (`P314-6`). |
| A model produces a semantically wrong but syntactically valid patch | The apply path proves the bytes; it cannot prove the intent. The user confirms the preview, and the change is recorded as a normal change set that can be undone. |
| A compromised local tool database feeds AgentUndo | The adapters read read-only and never execute anything from the data; the worst case is a wrong attribution, which is visible and reversible. |
| No independent audit | `P316-1`. |

## 4. What was not tested

- A malicious local tool database (crafted SQLite file) against the adapters.
  The adapters open read-only and parse defensively, and malformed lines are
  skipped; a fuzz pass is not part of this phase.
- Windows path semantics in the apply path. The code has a dedicated Windows
  implementation, but no Windows runtime exists here (`WIN-2`, `P316-4`).
- Keychain behaviour when the user denies keychain access. The code returns a
  typed error; the packaged-app path was not exercised.
