<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: usage.md
  Author: Ahmet Kiremitci
  Description: End-user guide for using AgentUndo screens and workflows
-->

# Using AgentUndo

AgentUndo records the file changes that AI coding agents make inside the
projects you register, lets you inspect them, and restores an earlier state
safely when something goes wrong. Everything is recorded locally, and the
recovery features work without any AI model configured.

This guide describes the `0.1.0-alpha.1` build. Installation (including the
Gatekeeper step for the unsigned macOS build) is covered in
[docs/install.md](install.md); the project overview, build instructions and
current platform matrix are in [README.md](../README.md).

> **Status.** AgentUndo is alpha software. macOS on Apple Silicon is the only
> platform exercised end to end through the packaged app; Windows and Linux
> packages are built and their full test suites pass on real runners, with a
> best-effort launch smoke but no GUI click-through. Some screens described here
> are implemented but have not yet passed an independent review or a
> packaged-app click-through — those cases are marked explicitly.

## Contents

1. [Automatic project and agent discovery](#1-automatic-project-and-agent-discovery)
2. [Dashboard and the AI Command Center](#2-dashboard-and-the-ai-command-center)
3. [Live agent and model tracking](#3-live-agent-and-model-tracking)
4. [Local branch and worktree tracking](#4-local-branch-and-worktree-tracking)
5. [Inspecting file changes](#5-inspecting-file-changes)
6. [The Recovery screen](#6-the-recovery-screen)
7. [Diff and code-block comparisons](#7-diff-and-code-block-comparisons)
8. [Undo and redo operations](#8-undo-and-redo-operations)
9. [Conflict management](#9-conflict-management)
10. [AI Review, Code Improvement and Standards Compliance](#10-ai-review-code-improvement-and-standards-compliance)
11. [Settings](#11-settings)
12. [Security boundaries and known limitations](#12-security-boundaries-and-known-limitations)

## Interface basics

The window is split into a numbered sidebar (ten sections), a header and the
content area. The header shows the active section, a language switcher
(English / Turkish) and a light/dark theme toggle. Both preferences are applied
immediately and stored on this machine; the language is also mirrored to the
macOS menu bar and the system tray, which cannot read the interface language
themselves.

![Dashboard in dark theme](assets/screenshots/dashboard-dark.png)

Closing the window does **not** quit AgentUndo. The process keeps running in the
macOS menu bar (or the Windows/Linux system tray), where monitoring can be
paused or resumed and where **Quit** lives. A second launch focuses the running
window instead of starting a second writer against the same database.

If you open the frontend in a plain browser without the desktop shell, every
screen shows a preview notice and most panels stay empty: the browser preview
cannot reach the database or the filesystem.

## 1. Automatic project and agent discovery

AgentUndo separates two kinds of "discovery":

| What | How it happens | Where you see it |
| --- | --- | --- |
| Projects | **Manual.** You register an absolute folder path; nothing is scanned. | Projects, Dashboard |
| AI tools (adapters) | **Automatic.** Documented install and data locations are probed read-only. | Settings → AI tool integrations |
| Agents, models, providers, tasks | **Automatic, from what a tool already wrote.** No guessing and no invented attribution. | Live Monitoring, Activity History, Recovery |

Projects are never discovered by walking your disk. Registration is what makes a
folder protectable, and registering a folder writes nothing into it.

### Register a project

1. Open **Projects** (03) from the sidebar.
2. Enter the absolute path of the project folder, for example
   `/Users/you/Projects/my-app`. A leading `~` is not expanded.
3. Optionally enter a display name. Leave it empty to derive the name from the
   folder.
4. Select **Register project**. The project appears under **Registered projects**
   with its root folder and registration time.

![Projects screen with a registered project](assets/screenshots/projects.png)

Selecting a row opens **Project details** with the registry entry, a recovery
readiness summary, and the recent recovery operations of that project. If
another recovery run holds the project lock, a warning explains that the figures
may change until it finishes.

To stop protecting a folder, use **Remove from registry**. The confirmation
dialog is explicit: only the AgentUndo registry entry is removed. The folder,
its files and the recorded history stay exactly as they are, and registering the
same folder again restores the project with the same identifier and history.

### Tool and agent discovery

Five adapters ship in this build: **OpenCode**, **OpenAI Codex**,
**Claude Code**, **Cursor** and **Google Antigravity**. Each one is independent
and read-only. AgentUndo only claims what an adapter can actually report, so an
adapter that can detect an installation but not read its history says
**Detection only** in its capabilities list — Google Antigravity is in that state
in this build.

1. Open **Settings** (10) → **AI tool integrations**.
2. Each adapter row shows whether the tool was detected (**Installed** /
   **Not detected**), its recorded version, the last event it reported, its
   declared capabilities, and its setup note.
3. Use the adapter switch to enable or disable one adapter. Disabling stops
   AgentUndo from reading that tool's local data; it never changes the tool's
   configuration and never installs a plugin or a hook.
4. **Live events** lists the newest notifications as they arrive, and **Clear**
   empties only that on-screen list.

A tool that is missing or broken never blocks the others: its failure is
reported on its own row and the remaining adapters keep polling. The adapters
poll roughly every five seconds while monitoring is active.

Agents are not configured anywhere. They appear as they are observed: an adapter
that finds an agent name, session, model switch or task reference in a tool's
own files records it. When a tool does not report an identity, the value stays
**unknown** instead of being merged into a real agent or model.

## 2. Dashboard and the AI Command Center

The **Dashboard** (01) is a read-only overview built from three panels. It
contains no charts and no controls that write: planning, applying and crash
recovery live on the Recovery screen.

![Dashboard overview in light theme](assets/screenshots/dashboard-light.png)

| Panel | What it shows |
| --- | --- |
| **Projects** | Every registered project with its root folder and registration time, plus an **Open Projects** shortcut. |
| **Recent activity** | The number of recorded operations across all projects, how many agents have been recorded, the latest operation time, and the newest change sets with their created/modified/deleted file counts. **Open Activity History** continues there. |
| **Recovery readiness** | For one selected project: root folder, number of recorded sessions, newest change set, the journal status counts (planned, applying, applied, failed, rolled back) and the newest journaled operations. **Open Recovery** carries the selection over. |

Notes on what the Dashboard deliberately does **not** claim:

- It lists only the newest rows and states the size of the total next to them
  ("Showing the newest N of M"); the full history is on the other screens.
- A failed read is reported as a failure. It never turns into an empty state, so
  an unreachable database cannot look like "no activity yet".
- The recovery panel shows a lock badge (**Project locked** / **Project
  unlocked**) because a running apply changes what the figures mean.

The **AI Command Center** is the Live Monitoring screen described in the next
section; the Dashboard links to it rather than duplicating it.

## 3. Live agent and model tracking

**Live Monitoring** (02) is titled **AI Command Center** on the screen. It
answers "what is running right now" from recorded facts only, so a detected tool
is never presented as a connected tool, and a historical agent is never counted
as active.

![AI Command Center with live counters and agent cards](assets/screenshots/live-monitoring.png)

### Window, filters and controls

1. Pick a **Window**: last 5, 15 or 30 minutes, last hour, today, or the current
   session (the session window falls back to the last hour when no session start
   is known).
2. Narrow the view with the toolbar filters: **Project**, **Development tool**,
   **Agent**, **Model**, **Provider**, **Router**, **Task** and **Event type**.
   Each select is populated from the data actually present, and every list
   offers an explicit **Unknown** option for records whose identity was never
   reported.
3. **Clear filters** resets all of them at once.
4. **Pause stream** / **Resume stream** freezes or resumes the event list.
   Counters, agent cards and charts keep refreshing; only the stream list stops
   taking new rows, so nothing scrolls away while you read it.
5. **Full screen** expands the screen for a wall display; **Refresh** re-reads
   immediately. Otherwise the screen re-reads every five seconds while the
   window is visible, and stops reading (and animating) while it is hidden — the
   backend keeps recording.

### What the panels show

| Panel | Content |
| --- | --- |
| **Live counters** | Monitored projects, detected/connected/active tools, active agents and subagents, active models, sessions, tasks, changed files, recorded operations, lines added and removed, model switches, recovery conflicts, and token usage (or **Not reported** when the tool never reported usage). |
| **Agents and orchestration** | Agent cards grouped by tool, nested by recorded parent-agent and parent-session links. Each card shows its run state (working, waiting, testing, reviewing, completed, error, unknown), current/requested model, project, session, task, execution segment, runtime, last observed time, changed files, line statistics and tokens. A tool without a reported parent appears as one main group. |
| **Live charts** | File change activity, added/removed lines, operation activity, token usage (only when usage is reported), tool/agent/model distributions, and a model switch timeline. Every chart names its metric; an empty chart means "no recorded data", not an estimate of zero. |
| **Live event stream** | Recorded facts merged with adapter pushes, deduplicated, newest first, each with severity, kind, time, and the tool/agent/model/provider/router that produced it. |
| **Watcher and adapter health** | Watcher state and enablement, watched projects, last watcher record, last successful poll, polling interval, pending events (**Not measurable** when the backend cannot report them), per-adapter connectivity and support level, the last adapter error, and the known limitations list the backend reports. |

**AgentUndo resource usage** (CPU and RAM) is not sampled in this build. The
panel says so instead of showing an estimate, because external tool usage cannot
be attributed reliably.

When nothing is recorded yet, the screen shows **Nothing is being monitored
yet** with a shortcut to Projects instead of a grid of zeroes.

## 4. Local branch and worktree tracking

AgentUndo does **not** track Git branches or worktrees. There is no branch
metadata, no branch diff and no worktree awareness anywhere in the interface —
no screen reads Git at all.

What this means in practice:

- Recording is per **project folder**, independent of the branch checked out in
  it. File contents are what get recorded, not commits.
- `.git` is on the watcher's skip list (together with `.agentundo`,
  `node_modules`, `target` and `dist`), so a checkout does not flood the history
  with internal object files.
- A `git checkout`, `git switch` or `git stash` that rewrites tracked files is
  visible only through its effect: if the file watcher is enabled, the changed
  files are recorded as change sets whose agent is deliberately **unknown**,
  because a filesystem event carries no agent identity.
- If the working tree moved since a change set was recorded, a later undo turns
  the affected files into **conflicts** (section 9) rather than overwriting them.
- If you run agents in a separate worktree directory, register that directory as
  its own project. Histories are per project and are never merged.

## 5. Inspecting file changes

**Activity History** (04) is the chronological record of every tracked agent
operation and the files it changed.

![Activity History with filters and operation list](assets/screenshots/activity-history.png)

### Browse and filter

1. Open **Activity History**.
2. Use **Filters**: project, agent, provider, model, task reference and part of
   a project-relative file path. Filters combine, and the typed file filter is
   applied after you stop typing.
3. The list always starts from the newest operation and loads 50 entries at a
   time; **Load more** appends the next page. **Showing N of M** tells you where
   you are.
4. If a tool adapter reports new activity while the list is open, a banner offers
   **Refresh list**. The list is never replaced under your cursor.

Each row shows the time, project, agent (or **Agent not recorded**), provider,
model, task, and compact created/modified/deleted file counts.

### Read the detail panel

1. Select a row. The **Operation detail** panel loads the change set.
2. It shows project, session, operation, change set, the recording time, and the
   full **Changed files** list with one row per file.
3. Each file row states its kind (**created / modified / deleted**) and the
   recorded state on both sides: permission mode and size, with **absent** for a
   side where the file did not exist. `legacy mode` means the permission bits
   were never recorded for that change; it is never displayed as `0000`.
4. **Open in Recovery** hands the project and the change set to the Recovery
   screen. **Review this change set** opens AI Review with that scope
   preselected.

Line-level insertion/deletion counts are **not** part of this list; they belong
to the Recovery tree and to the Live Monitoring counters and charts, and they are
marked incomplete (never estimated) for binary or legacy records.

The Activity screen never writes. Nothing there can modify a file.

## 6. The Recovery screen

**Recovery** (05) is where a plan is previewed, reviewed and applied. It is the
only screen that can write into a project.

![Recovery screen with the hierarchical tree and plan preview](assets/screenshots/recovery.png)

### Choose what to restore

1. Select a **Project**. The screen reads that project's journal: status counts,
   lock state, sessions and recovery history.
2. Either pick a **Scope** and a **Direction**, or select nodes in the
   **Hierarchical tracking** tree below the controls. A tree selection replaces
   the text scope for the next plan; clearing it returns to the selectors.
3. Select **Preview**. Nothing is written by a preview.

| Scope | Value it needs |
| --- | --- |
| Project (latest change set) | none |
| Agent | an agent name recorded in this project |
| Session / Session tree | a session id (tree = the session and every sub-agent session below it) |
| Task | a task reference such as `AG-42` |
| File | a project-relative path |
| Operation / Change set | a numeric id |
| Tool / Tool instance | a tool key, or its numeric instance id |
| Agent id / Agent subtree | a numeric agent id (subtree includes its children) |
| Provider / Router / Model | a recorded name |
| Execution segment | a numeric segment id |

**Undo** moves the files back to the recorded state before the change;
**Redo** re-applies a change that was undone. Both directions go through the
same planning and confirmation steps.

### The hierarchical tree

The tree is a read-only projection of what was recorded, loaded one level at a
time, in the order `tool → agent → model → execution segment → change set`.

![Recovery tree with lazily loaded levels](assets/screenshots/recovery-tree.png)

- **Search** matches files, tools, agents or models; the filter fields narrow by
  tool, agent, provider, model and router, and **From**/**To** bound the date
  range.
- Each row shows its file, session and change set counts, its inserted/deleted
  line count (or that statistics are incomplete), its time range, and whether it
  is undoable, redoable or **partial undo** already applied.
- Expanding a node loads its children; selecting a parent covers its **whole
  branch**, including rows that are not loaded yet. An unchecked node is never
  included in a plan.
- **Select all loaded** checks every loaded row; **Clear selection** empties the
  selection.
- An identity the tool never reported is labelled **Unknown** and is never merged
  into a real tool, agent or model.

### Read the plan preview

After **Preview**, the **Plan preview** panel shows the direction badge, a
summary, the plan **Fingerprint**, the number of change sets, actionable files
and files already at their target, and the resolved scope. A **Review these
change sets** link opens AI Review for the first change set in the plan.

![Plan preview with file list and diff](assets/screenshots/recovery-plan.png)

The **Files** list is the core of the screen. Each row carries:

| Badge | Meaning |
| --- | --- |
| **Restore** / **Delete** / **Keep current** | The action that would be taken for that file. |
| Octal mode or **legacy** | The permission bits that would be written. Setuid, setgid and sticky bits are never restored. |
| **Already at target** | The file already matches, so the action is skipped. |
| **Conflict** | The current content no longer matches the recorded state; the reason is printed under the row. |

Selecting a file opens its **Diff preview** in the right column. Nothing in the
plan has touched the disk yet.

## 7. Diff and code-block comparisons

AgentUndo shows diffs in two places, and both are read-only.

**Recovery plan diff.** Selecting a file in the plan renders the recorded
difference as a line-numbered block: hunk headers (`@@`), added lines, removed
lines, context lines and metadata lines each get their own colour and a line
number gutter. The diff is rebuilt from the stored snapshots of that change, so
it is the same text an apply would write.

**Hunk selection.** When the current content no longer matches the recorded
start state, the plan offers a per-hunk list instead of blocking the file
outright. Each hunk shows its header and diff and a checkbox; the warning on the
panel matters: selecting hunks merges them into the current file with a
**line-based merge**, and the screen does not promise textual merge semantics.
Unsafe hunks stay visible with the reason they cannot be applied (an ambiguous or
missing anchor, overlapping ranges, binary content), and only safe hunks are
selectable. **Preview selection** re-plans with your hunks, which produces a new
plan and a new fingerprint — that is the plan an apply is bound to.

![Hunk selection with a diff preview](assets/screenshots/recovery-diff.png)

**AI Review diff.** A finding opens the diff of its file rebuilt from the
recorded snapshots, with a language label, separate old/new line-number columns
and the target hunk highlighted. Suggested fixes are displayed as text and are
never applied by that screen.

## 8. Undo and redo operations

An undo or redo is an atomic restore from the content-addressed snapshot store.
The whole sequence is enforced by the backend, not by the screen.

![Select a change set, preview the dry-run plan, apply the undo, then switch the
direction to Redo and apply it again](assets/undo-redo.gif)

### Undo a change set

1. Open **Recovery** and select the project.
2. Pick a scope (or check tree nodes) and set the direction to **Undo**.
3. Select **Preview** and read the plan as described in section 6. The preview
   is a dry run and writes nothing.
4. Resolve every conflict (section 9). While any conflict is set to **Abort**,
   the apply button explains that the plan cannot be applied.
5. Tick **I reviewed this plan and want to apply it.** If you chose **Restore
   anyway** for any file, also tick the safety-snapshot acknowledgement.
6. Select **Apply plan**.

What the backend then does:

- It takes the project lock, so only one recovery run can write to a project at
  a time. A lock left behind by a dead process is reported and taken over by the
  next run.
- It re-checks the plan fingerprint before writing. If the plan changed between
  preview and apply, the apply is refused, nothing is written, and the screen
  says the reviewed plan is stale.
- It validates every target file against the recorded hash of that side of the
  change. Clean files are written atomically: the new content goes to a private
  temporary file in the same directory and is renamed into place, and the final
  permission bits are applied to the destination afterwards. A crash therefore
  never leaves a world-readable temporary file, and a restore never widens
  permissions at an intermediate step.
- It journals the operation (planned → applying → applied / failed / rolled
  back) and records a safety snapshot for every file restored with **Restore
  anyway**.

The **Apply outcome** panel then lists, per file, whether it was applied,
skipped, conflicted, rolled back or failed, together with the journal operation
id and any message. A failed apply that already wrote files is rolled back to
the recorded start state.

### Redo

1. Find the change in the **Recovery history** table or in the tree; rows that
   can be redone are marked.
2. Set the direction to **Redo**, preview the plan and apply it exactly as above.

Redo is not "the inverse of the last thing you did": it re-applies the recorded
content of the selected change sets, through the same fingerprint, conflict and
atomic-write rules as an undo.

### History and crash recovery

The **Recovery history** table lists every journaled operation with its id, kind,
status, file count, creation/finish times and error. It is a journal: entries are
added and their status is updated as the operation progresses, but nothing is
deleted or rewritten afterwards.

**Crash recovery** reconciles operations that were interrupted while applying.
It never writes file content itself: it inspects the affected files and marks
the interrupt as reconciled, failed or conflicting. Run it after a crash or a
forced quit, before starting a new apply.

## 9. Conflict management

A conflict means the file on disk no longer matches what the plan expects, for
example because you edited it, another agent touched it, or the branch changed.
AgentUndo never resolves this silently.

1. The conflicted file is marked **Conflict** in the plan, with a reason
   underneath, and the **Conflict resolution** panel lists it.
2. Choose one resolution per file:
   - **Keep current content (skip)** — the file is left exactly as it is. This is
     the default.
   - **Restore the recorded content anyway** — the file is overwritten, but only
     after a safety snapshot of its current content is stored. This requires the
     explicit acknowledgement that a snapshot will be taken.
   - **Abort the operation** — nothing is applied, and the apply button stays
     disabled until you change the resolution and preview again.
3. A resolution change keeps the plan you already reviewed. Preview again
   whenever the scope, the direction or the working tree changed, because the
   plan and its fingerprint are rebuilt from the current state.
4. Apply only when no conflict is set to abort.

Additional guarantees:

- **A conflicted delete is never carried out.** A file that the plan would
  delete, but whose current content differs from the recorded content, is kept.
- Hunk-level merging is the only partial path, and it too is fail-closed: an
  ambiguous anchor, an overlapping range or binary content keeps the file at the
  file-level conflict options above.
- The backend repeats the same checks at apply time: a replayed, edited or
  hand-crafted request is rejected exactly like a stale plan.

![Conflict resolution with per-file choices](assets/screenshots/recovery-conflict.png)

## 10. AI Review, Code Improvement and Standards Compliance

Both AI screens are optional and consent-gated. Recovery, Activity and Standards
never need a model.

> **Feature status.** AI Review and Code Improvement are implemented, reachable
> from the sidebar, and covered by automated tests. They have **not** yet passed
> an independent review, a hosted-provider run or a packaged-app click-through,
> so treat their output as advisory until those verification items close.

### Configure a provider first

1. Open **AI Providers** (09).
2. **Add provider** and choose a kind: **Ollama** (local), **OpenAI-compatible
   API**, or **OpenRouter**. Enter a label, the base URL (for example
   `http://127.0.0.1:11434` for Ollama) and an optional default model.
3. Mark **Local endpoint** when the endpoint runs on your machine, and **Requires
   an API key** when it does. An API key is write-only: it is stored in the
   operating system keychain, never in the database, and the screen only reports
   whether a key is stored.
4. Declare the models you want to use under **Declared models**, with an optional
   context window. Only declared models can be selected for a review. **Refresh
   models** asks the provider for its list; you can also add an entry by hand.
5. Mark a model **Free** only when you are sure it does not charge. A model that
   is not marked free asks for explicit charge approval before a run starts.
6. **Save provider**. Deleting a provider keeps its review history readable.

![AI Providers screen](assets/screenshots/providers.png)

### Run a review

![AI Review screen with findings and diff](assets/screenshots/review-findings.png)

1. Open **AI Review** (06) and select a **Project**.
2. Choose the **Review scope**: project, tool, tool instance, agent, agent
   subtree, provider, router, model, execution segment, session, session tree,
   task, operation, change set or file. Overlapping selections are merged, so the
   same change is never reviewed twice.
3. Select at least one **Review category** (general, security, bug detection,
   performance, architecture, code quality, maintainability, error handling,
   resource management, concurrency, database/transaction safety, standards
   compliance, test coverage).
4. Optionally pin a **Standards profile**; otherwise the project's own profile is
   applied.
5. Choose the **Provider and model**. The reviewing model is independent of the
   model that wrote the code.
6. Select **Preview review**. The preview makes **no API call**. It shows the
   change sets, files, estimated input tokens, a cost only when a real price is
   known, the detected sensitive value kinds, the context left out, and what data
   would leave the machine:
   - **Local endpoint**: the selected diff and context stay on this machine.
   - **External endpoint**: the selected diff, surrounding lines, file paths and
     the standards excerpt are sent to that endpoint.
7. Confirm the preview. For an external endpoint, confirm the external call; for
   a model not marked free, confirm the possible charge.
8. Select **Start review**. Progress, batch position and findings appear while it
   runs. **Cancel review** stops new requests; a request already in flight may
   still complete and be charged.

Sensitive values are replaced with placeholders before the prompt is built and
before anything is stored, but detection is best effort — it cannot find every
secret. Do not review code you would not allow to leave the machine with an
external provider.

### Read findings

- Findings are **candidates, not verified defects**. Each one carries severity,
  category, path and line range, evidence, explanation, a suggested fix (shown,
  never applied), confidence, the reviewing model and the time.
- A file or line reference that does not match the reviewed diff is flagged as
  unverified.
- Filter by severity, status, category and free text. Setting a status (open,
  acknowledged, resolved, dismissed, false positive) records **your decision**;
  `resolved` does not mean the code was fixed. Status changes are kept as an
  append-only history.
- Reviews persist across restarts. A review whose paths were touched later is
  marked **Stale**; a review where some batches failed is marked **Partial** and
  says so instead of pretending to be complete.
- This screen only reviews and reports. It never edits a file.

### Code Improvement

![Code Improvement with proposals and an application preview](assets/screenshots/improvement-proposals.png)

1. Open **Code Improvement** (07) and select a project.
2. Choose the **Improvement mode**: start from **stored review findings**, or from
   a **direct** instruction.
3. In finding mode, select the findings to address. Findings are never marked
   resolved by an improvement; change their status yourself after verifying the
   result.
4. Select the **Improvement scope** and at least one **Improvement category**.
   A **Custom instruction** is optional and is data for the model — it cannot
   change the file scope or the safety rules.
5. Pick the provider, model and optional standards profile, then **Preview
   improvement** (again, no API call) and confirm it before **Start
   improvement**.
6. Select **Accept** or **Reject** per proposal and per hunk. Accepting records a
   decision; it writes nothing.
7. Select **Preview application** to see the exact files and diffs that would be
   written, tick **I reviewed these exact diffs**, then **Apply selected
   proposals**.

The apply goes through the recovery engine, so it is atomic, conflict-checked and
recorded as a normal change set with its own operation. An applied improvement is
therefore undone and redone with **Preview undo** / **Preview redo** exactly like
any other change set (sections 8 and 9). If the file or the selection changed
after the preview, nothing is written and the screen says so.

Code Improvement never runs shell commands, installs packages, changes
dependencies, writes migrations or commits.

### Standards Compliance checks

**Standards Compliance** (08) is deterministic, offline and needs no model. It
scans project files against a profile of rules. The four rules shipped with
AgentUndo's built-in profile check for a missing source header, a header that
names another file, a missing `LICENSE` and a missing `README.md`.

1. Select a **Project**.
2. Choose a **Standards Profile**, or leave **Not configured (no checks)**. A
   project without a profile resolves to a neutral profile that reports no
   findings, so an unassigned project is never mistaken for a clean one.
3. Select **Scan**. **Manage profiles** opens the profile manager, where a custom
   profile can be created, edited, duplicated or deleted, and where each rule's
   id, title, description, severity and category are edited.
4. Read the summary (files inspected, files skipped, errors, warnings, and whether
   the report was truncated by a limit) and the **Findings** list.
5. The **Rule catalogue** shows which rules were applied, and a note lists the
   standards this scan does **not** check. No overall compliance score is shown:
   a percentage over an incomplete rule set would overstate what was verified.

The scan reads files only. It never writes, migrates or reformats anything.

## 11. Settings

**Settings** (10) holds preferences and read-only diagnostics. No setting on this
screen can weaken the recovery safeguards.

![Settings screen](assets/screenshots/settings.png)

| Panel | What you can do |
| --- | --- |
| **Color theme** | Choose light or dark. Applies immediately, here and in the header toggle, and is stored on this machine. |
| **Interface language** | Choose English or Turkish. Applies immediately and is mirrored to the tray menu. |
| **Background monitoring** | Pause or resume recording; see the watcher state, the number of watched projects and the last watcher record. |
| **Watch project files (experimental)** | Off by default. When enabled, changes made while AgentUndo runs are recorded as change sets whose agent is unknown, because a file event carries no agent identity. Build output and internal state directories are ignored. |
| **Start at login** | Starts AgentUndo when you sign in. The tray opens first; no window is shown. The operating system remains the source of truth, and the switch is left untouched where the platform does not support it. |
| **AI tool integrations** | The adapter list described in section 1. |
| **Application information** | Product name, version and the Tauri runtime version. |
| **Data directory** | Where the database and snapshots live, and whether the directory is present. Opening the screen creates nothing. |
| **Safety safeguards** | The fixed policy: explicit confirmation, fingerprint check, per-file conflict resolution, plus the note that they are enforced by the backend. |

Pausing matters: while paused, nothing new is recorded, already recorded history
is never changed or deleted, and a recording already in progress is allowed to
finish. Changes made during the pause are **not** reconstructed retroactively —
after resuming, the next observed change of a file is compared against its last
recorded revision, so the real difference is recorded then and history never
claims a change nobody made.

![Adapter health and monitoring controls](assets/screenshots/settings-integrations.png)

The default data directory is `~/Library/Application Support/AgentUndo` on macOS
(`%APPDATA%\AgentUndo` on Windows, `$XDG_DATA_HOME/agentundo` on Linux). It holds
`agentundo.sqlite3` and the content-addressed `snapshots/` directory. It can be
relocated with the `AGENTUNDO_DATA_DIR` environment variable; see
[docs/install.md](install.md) for the exact layout and the caveat about doing so
while the app is running.

## 12. Security boundaries and known limitations

### Security boundaries

These are enforced by the backend, not by the screens
([SECURITY.md](../SECURITY.md)):

- **Local first.** Recording, standards checks and recovery need no network.
  There is no telemetry and no automatic source code upload.
- **AI is optional.** No provider is contacted without a preview, a
  confirmation and, for an external endpoint, an explicit external-call
  acknowledgement. A paid model additionally needs charge approval.
- **No silent overwrite.** Conflicts stop the operation and ask you.
- **No automatic application.** No AI output is ever applied on its own; a
  proposed diff is written only after an exact preview and confirmation.
- **No destructive Git.** AgentUndo never runs `git reset`, checkouts, stashes or
  commits on your repositories.
- **Keys stay in the keychain.** API keys are never written to SQLite.
- **Untrusted model output.** Model answers are parsed as data, never executed,
  and file content is sent inside a delimited untrusted block. Repository
  instruction files such as `AGENTS.md` are read as data, never executed as
  instructions.
- **Safe filesystem writes.** Writes are anchored to the project root, atomic,
  bounded in size, and never follow a symlink out of the project.

### Known limitations

- **Alpha, macOS-first.** `0.1.0-alpha.1`; macOS on Apple Silicon is
  runtime-verified, Windows and Linux packages are build- and test-verified with
  a best-effort launch smoke. No package is signed with a paid certificate: the
  macOS DMG is ad-hoc signed and not notarized, so the first launch needs the
  Gatekeeper step in [docs/install.md](install.md), and Windows shows the
  SmartScreen prompt for an unknown publisher. There is no in-app updater.
- **No branch or worktree model.** See section 4. Git state is invisible to
  AgentUndo by design.
- **Projects are manual.** Nothing scans your disk for repositories, and an
  agent's changes are only recorded if the project is registered.
- **Attribution has limits.** A fact a tool never reported stays *unknown*: the
  watcher cannot know which agent changed a file, and an agent name that a tool
  never wrote cannot be invented.
- **Line statistics can be incomplete.** Binary and legacy records have no
  insertion/deletion counts; the interface reports that instead of estimating
  from file size.
- **Token usage only when reported.** Otherwise the counters say **Not
  reported**, and the token chart is hidden.
- **AgentUndo does not measure its own CPU or RAM** in this build, and it says so
  instead of guessing.
- **Large hierarchies are slow.** The tool level of the recovery hierarchy takes
  several seconds at around one million change sets; it is a known, tracked item.
- **Unverified screens.** AI Review, Code Improvement, AI Providers and Standards
  Compliance are implemented but have not passed an independent review or a
  packaged-window click-through.
- **The header subtitle** still reads "Phase 1 · Foundation" although later-phase
  screens are present. It is a label, not a functional limit.
- **The Standards scan has a fixed scope.** It does not check commit message
  format (Conventional Commits), language rules, headers on auto-generated files,
  or ownership/migration rules, and it deliberately shows no overall compliance
  percentage. The screen lists exactly what it checked and what it did not.

### Related documentation

- [docs/install.md](install.md) — install, update, uninstall, data locations.
- [README.md](../README.md) — overview, build and test commands, platform matrix.
- [SECURITY.md](../SECURITY.md) — security policy and principles.
- [docs/recovery-hierarchy.md](recovery-hierarchy.md) — scopes, hunk merging and
  the safety rules behind the Recovery screen.
- [docs/live-monitoring.md](live-monitoring.md) — the data contract of the AI
  Command Center.
- [docs/ai-review.md](ai-review.md),
  [docs/code-improvement.md](code-improvement.md),
  [docs/improvement-apply-recovery.md](improvement-apply-recovery.md) — the AI
  screens and how an applied improvement becomes a change set.
- [docs/technical-debt.md](technical-debt.md) — the open limitations referenced
  above, by identifier.
