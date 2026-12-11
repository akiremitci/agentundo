<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: development.md
  Author: Ahmet Kiremitci
  Description: Developer guide for building, testing, and contributing to AgentUndo
-->

# Development Guide

How to build, run, test, debug and extend AgentUndo on a local machine.

This guide is written for contributors who already know Rust and TypeScript. It
describes the repository as it exists today; every command below exists in the
repository and can be copied verbatim. Related documents:

- [README.md](../README.md) — product overview and quick start.
- [CONTRIBUTING.md](../CONTRIBUTING.md) — contribution rules.
- [AGENTS.md](../AGENTS.md) — repository layout, module ownership, coding standards.
- [SECURITY.md](../SECURITY.md) — security policy and reporting.
- [docs/integration-architecture.md](integration-architecture.md) — integration
  layer and adapter contract.
- [docs/recovery-hierarchy.md](recovery-hierarchy.md) — hierarchical tracking and
  selective recovery.
- [docs/technical-debt.md](technical-debt.md) — known gaps and recorded risk.
- [docs/release-readiness.md](release-readiness.md) — current release decision
  and evidence.

## Table of contents

1. [Technologies](#1-technologies)
2. [Architecture and layers](#2-architecture-and-layers)
3. [Directory structure](#3-directory-structure)
4. [Development tools required](#4-development-tools-required)
5. [Cloning the source](#5-cloning-the-source)
6. [Installing dependencies](#6-installing-dependencies)
7. [Running in development](#7-running-in-development)
8. [Debugging](#8-debugging)
9. [Running tests](#9-running-tests)
10. [Release build and packaging](#10-release-build-and-packaging)
11. [Developing a new agent adapter](#11-developing-a-new-agent-adapter)
12. [Coding standards](#12-coding-standards)
13. [Contribution rules](#13-contribution-rules)

---

## 1. Technologies

| Area | Technology | Version |
| --- | --- | --- |
| Systems language | Rust, edition 2021, workspace resolver 2 | stable toolchain (CI tracks `stable`; verified locally with `rustc` 1.99.1) |
| Desktop shell | Tauri | `tauri = "2"`, locked at 2.12.5 |
| Desktop plugins | `tauri-plugin-autostart` 2.7.0, `tauri-plugin-single-instance` 2.5.5 | `Cargo.lock` |
| Frontend | React + React DOM | 19.3.1 |
| Frontend routing | `react-router-dom` | 7.18.5 |
| Frontend language | TypeScript | 7.0.2 (strict) |
| Frontend build | Vite | 8.3.8 |
| Frontend tests | Vitest + jsdom + Testing Library | 5.1.0 / 31.0.0 / 16.3.3 |
| Tauri JS API | `@tauri-apps/api` / `@tauri-apps/cli` | 2.12.4 |
| Metadata database | SQLite through `rusqlite` (bundled) | 0.42.0 |
| Filesystem watching | `notify` | 8.2.2 |
| CLI | `clap` (derive) | 4.6.7 |

Notes:

- The crate manifests declare ranges (`tauri = "2"`, `react = "^19.3.1"`); the
  exact versions above come from `Cargo.lock` and `ui/package-lock.json`.
- `rusqlite` is built with the `bundled` feature, so SQLite itself is compiled
  into the binary and no system SQLite installation is required.
- The workspace version is `0.1.0-alpha` (root `Cargo.toml`,
  `[workspace.package]`).

## 2. Architecture and layers

AgentUndo is a Cargo workspace. The desktop shell is a view and an IPC surface;
business rules live in the library crates.

| Path | Crate | Responsibility |
| --- | --- | --- |
| `crates/core` | `agentundo-core` | Domain types and inter-module contracts: projects, snapshots, change sets, activity queries, standards rule identifiers, integration event model. Pure logic; no persistence. |
| `crates/storage` | `agentundo-storage` | SQLite schema, append-only migrations, repositories implementing the `core` traits, content-addressed snapshot blob store, cross-process project lock, settings, review and improvement persistence. |
| `crates/diff` | `agentundo-diff` | Line diff and patch application. Exact-match only: a hunk is applied only when the expected lines are present at the expected position; there is no fuzzy apply. |
| `crates/recovery` | `agentundo-recovery` | Plan/apply undo and redo, dry-run plans, conflicts, journaling, crash reconciliation, and the anchored (`dirfd`/handle based) filesystem layer. |
| `crates/ai` | `agentundo-ai` | Deterministic standards compliance checks, provider abstraction (local Ollama, OpenAI-compatible), consent, quota, keychain-backed secrets, AI review and code improvement. |
| `crates/integrations` | `agentundo-integrations` | Independent, read-only adapters that translate each AI tool's own local records into neutral `AdapterEvent` values. |
| `crates/cli` | `agentundo-cli` | The `agentundo` binary (clap): `init`, `projects`, `changes` (`record`, `undo`, `redo`, `history`, `status`) and `version`. |
| `src-tauri` | `agentundo-app` | Tauri 2 shell: window, tray, autostart, single-instance guard, IPC commands, background monitor and adapter runtime. |

Dependency direction (from each crate's `Cargo.toml`):

```
agentundo-core
  ├── agentundo-diff        -> core
  ├── agentundo-storage     -> core, diff
  ├── agentundo-recovery    -> core, storage, diff
  ├── agentundo-ai          -> core, diff
  ├── agentundo-integrations -> core
  ├── agentundo-cli         -> core, storage, recovery
  └── agentundo-app         -> core, storage, recovery, ai, diff, integrations
```

Architectural rules that the code enforces or assumes:

- **`core` owns contracts, `storage` owns SQL.** Repositories are traits in
  `agentundo-core` and implementations in `agentundo-storage`
  (`SqliteProjectRepository`, `FileSnapshotStore`, `SqliteChangeRepository`,
  `SqliteRecoveryJournalStore`, `SqliteStandardsProfileRepository`, and so on).
  No other crate writes SQL.
- **The desktop shell contains no business rules.** `src-tauri/src/lib.rs` calls
  the public APIs of `core`, `storage`, `recovery`, `ai` and `integrations`.
- **Safety posture.** `core`, `storage`, `cli` and `ai` declare
  `#![forbid(unsafe_code)]`. `recovery` declares `#![deny(unsafe_code)]` and
  allows it only in `anchor_unix.rs` / `anchor_windows.rs`, which wrap the POSIX
  `*at` syscalls and Win32 handle calls.
- **Migrations are append-only.** Applied migrations
  (`crates/storage/src/migrations/001_*.sql` …) are never edited; a change is a
  new numbered migration registered in `MIGRATIONS`
  (`crates/storage/src/migrations.rs`) and tracked in `schema_migrations`.
- **Storage is pluggable.** Recovery and AI depend on the `core` traits, not on
  `rusqlite`.

## 3. Directory structure

```
AgentUndo/
├── crates/
│   ├── core/            Domain types and contracts (no I/O, no SQL)
│   │   ├── src/         activities, changes, projects, snapshots, standards, integration model
│   │   └── tests/       cross-module contract tests
│   ├── storage/         SQLite persistence and snapshot blobs
│   │   ├── src/         database, migrations, repositories, journal, settings, locks
│   │   └── tests/       persistence, live, ai review, query-plan and benchmark tests
│   ├── diff/            Line diff and exact-match patch application
│   ├── recovery/        Undo/redo engine, plans, conflicts, anchored filesystem layer
│   ├── ai/              Standards checks, providers, review, improvement, quota, keychain
│   ├── integrations/    Read-only adapters: OpenCode, Codex, Claude Code, Cursor, Antigravity
│   └── cli/             `agentundo` binary (clap) and its tests
├── src-tauri/           Tauri 2 desktop shell
│   ├── src/             commands, activity, recovery, review, improvement, live, monitor, tray, state
│   ├── capabilities/    Tauri capability set (`default.json`)
│   ├── icons/           Bundler icons
│   ├── build.rs         `tauri_build::build()`
│   └── tauri.conf.json  Window, CSP, dev URL, bundler configuration
├── ui/                  React + TypeScript frontend
│   ├── src/             pages, components, ipc client and types, i18n (en/tr), theme, test setup
│   ├── index.html
│   ├── package.json     npm scripts, dependencies
│   ├── tsconfig.json
│   └── vite.config.ts   Dev server (127.0.0.1:1420) and Vitest configuration
├── docs/                Technical documentation
├── .github/workflows/   CI (`ci.yml`: Rust and UI jobs)
├── Cargo.toml           Workspace members and shared dependencies
├── Cargo.lock
├── AGENTS.md            Development standards and module ownership
├── CONTRIBUTING.md
├── SECURITY.md
└── CHANGELOG.md
```

Ignored by Git (see `.gitignore`): `target/`, `ui/node_modules/`, `ui/dist/`,
`src-tauri/gen/`, `.agentundo/`, `.worktrees/`.

## 4. Development tools required

1. **Rust toolchain** — stable, installed with
   [rustup](https://rustup.rs), plus the `rustfmt` and `clippy` components:

   ```bash
   rustup toolchain install stable
   rustup component add rustfmt clippy
   ```

   There is no `rust-toolchain.toml`, so the active toolchain is used; CI installs
   `stable` with `rustfmt` and `clippy`.

2. **Node.js 22 and npm** — CI uses `actions/setup-node` with `node-version: 22`;
   the local reference run used Node v22.15.0 / npm 10.9.2.

3. **macOS only:** Xcode Command Line Tools (or full Xcode), needed by the
   WebKit-based Tauri build and the linker:

   ```bash
   xcode-select --install
   ```

   Linux additionally needs the usual Tauri 2 system dependencies (WebKitGTK and
   friends) from the Tauri prerequisites page; Windows needs the MSVC build
   tools and WebView2.

4. **Optional:** the `sqlite3` command line tool, for inspecting the metadata
   database described in [section 8](#8-debugging).

Verify the setup:

```bash
rustc --version
cargo --version
cargo clippy --version
node --version
npm --version
```

## 5. Cloning the source

```bash
git clone https://github.com/ahmetkiremitci/agentundo.git
cd agentundo
```

All commands in this guide are run from the repository root unless stated
otherwise.

## 6. Installing dependencies

Frontend dependencies are pinned by `ui/package-lock.json`, so use `ci` rather
than `install`:

```bash
npm --prefix ui ci
```

Rust dependencies are resolved from `Cargo.lock` on the first Cargo command, so
no separate install step is needed. Warming the build once is recommended:

```bash
cargo build
```

`cargo build` at the workspace root builds every member, including the Tauri
application. The first build compiles the full Tauri dependency tree and takes
several minutes; later builds are incremental.

## 7. Running in development

### Desktop development shell

```bash
npm --prefix ui run desktop:dev
```

What happens, in order:

1. The npm script runs `cd .. && tauri dev`. The Tauri CLI binary comes from
   `ui/node_modules/.bin`, which npm puts on `PATH`; the working directory becomes
   the repository root so the CLI finds `src-tauri/tauri.conf.json`.
2. Tauri resolves the frontend directory by locating the nearest `package.json`
   (`ui/`) and runs `build.beforeDevCommand`, which is `npm run dev`. That starts
   the Vite dev server on `http://127.0.0.1:1420` — the port is fixed and
   `strictPort` is on, so Vite fails instead of silently moving to another port.
3. Cargo builds the `agentundo-app` debug binary.
4. The desktop window opens and loads `build.devUrl`
   (`http://127.0.0.1:1420`).

The UI reloads on frontend changes through Vite HMR; Rust changes rebuild the
binary. Stop the session with `Ctrl+C` in that terminal.

> **The window is not the application.** Closing the window hides it to the tray
> and the background monitor keeps running (`src-tauri/src/lib.rs`,
> `on_window_event`). A single-instance guard makes a second launch focus the
> running instance instead of starting a second writer against the same database.
> Always stop development with `Ctrl+C`, not by closing the window.

### Frontend only

```bash
npm --prefix ui run dev
```

Starts Vite on `http://127.0.0.1:1420` without the desktop shell. Useful for pure
styling work, but every `invoke` call fails because there is no Tauri IPC host in
a plain browser.

### CLI

```bash
cargo run -p agentundo-cli -- --help
cargo run -p agentundo-cli -- projects
```

The binary is named `agentundo`. It resolves the data directory the same way the
desktop app does (see [section 8](#8-debugging)) and accepts a global
`--data-dir <PATH>` override.

### Inspecting the Tauri environment

```bash
npm --prefix ui run desktop:info
```

Runs `tauri info` and prints the resolved toolchain, WebView and dependency
versions — the first thing to check when a desktop build behaves differently
from a plain `cargo build`.

## 8. Debugging

### Rust output

- In `tauri dev`, the Rust process inherits the terminal streams, so panics and
  anything written to stdout/stderr appear in the terminal that runs
  `desktop:dev`.
- The desktop shell initialises **no logging subscriber** today. `tracing::info!`
  / `tracing::warn!` calls exist in `crates/ai` (keychain fallback, execution
  service) but stay silent without a subscriber; adding one in `src-tauri` is a
  deliberate change, not an existing feature.
- IPC command failures are returned as `Result<_, String>` and surface as
  rejected promises in the frontend (`ui/src/ipc/client.ts`), so the webview
  console is usually the fastest place to read a backend error.
- Do not scatter `println!` through libraries to debug them: `crates/cli` is the
  only place that prints by design.

### Frontend inspector (devtools)

Tauri enables the web inspector for debug builds (`cfg(debug_assertions)`;
`open_devtools` is additionally available in release builds only with the
`devtools` feature). In a `desktop:dev` session:

- right-click inside the window and choose **Inspect Element**, or
- on macOS, use Safari's **Develop** menu with the app selected, or
- call `webview.open_devtools()` from Rust in a debug build.

`devCsp` is `null`, so the development window is not restricted by the production
CSP in `tauri.conf.json`.

### Repository unit tests as a debugging tool

A filtered run is often faster than reproducing through the UI. Pass a substring
of the test name before `--`; `--nocapture` shows the test's output. Examples are
in [section 9](#9-running-tests).

### Where the data lives

Data paths are resolved by `crates/storage/src/data_dir.rs`
(`DataPaths::resolve`). The database is SQLite in WAL mode, so `-wal` and `-shm`
sidecar files sit next to it.

| Platform | Data directory | Database |
| --- | --- | --- |
| macOS | `~/Library/Application Support/AgentUndo` | `~/Library/Application Support/AgentUndo/agentundo.sqlite3` |
| Windows | `%APPDATA%\AgentUndo` | `%APPDATA%\AgentUndo\agentundo.sqlite3` |
| Linux | `$XDG_DATA_HOME/agentundo`, else `~/.local/share/agentundo` | `<data directory>/agentundo.sqlite3` |

- Snapshot content (content-addressed blobs) lives in the `snapshots/`
  subdirectory of the data directory. Snapshot content is a copy of user source
  code, so the data directory and the blob directory are created owner-only
  (`0700`).
- Set `AGENTUNDO_DATA_DIR` (absolute path) to use a different directory, for
  example to keep test data away from real data:

  ```bash
  AGENTUNDO_DATA_DIR="$TMPDIR/agentundo-dev" npm --prefix ui run desktop:dev
  ```

  The CLI exposes the same override as `--data-dir <PATH>`.
- Inspect the schema and the applied migrations:

  ```bash
  sqlite3 "$HOME/Library/Application Support/AgentUndo/agentundo.sqlite3" \
    "SELECT version, name FROM schema_migrations ORDER BY version;"
  sqlite3 "$HOME/Library/Application Support/AgentUndo/agentundo.sqlite3" ".tables"
  ```

- Resetting local state (development only): quit the app, then move the whole
  data directory away. Copying only the `.sqlite3` file without its `-wal`
  sidecar can lose the most recent transactions.

### Recovery and watcher behaviour

- Undo/redo is exact-match: if a file changed outside AgentUndo the plan reports
  a conflict instead of overwriting. When a manual test looks "stuck", check the
  plan result rather than the UI.
- The recovery engine verifies each file with a compare-and-swap on its content
  hash and rolls the whole batch back if one file fails, so a half-applied batch
  is expected to be impossible — a partially written file points at a bug, not a
  retry.

## 9. Running tests

All five gates below are the ones CI enforces
(`.github/workflows/ci.yml`) and the ones `CONTRIBUTING.md` requires before a
pull request.

```bash
# Formatting
cargo fmt --all --check

# Lints (warnings are errors)
cargo clippy --workspace --all-targets -- -D warnings

# Rust tests (workspace-wide, all crates)
cargo test --workspace

# TypeScript type check (no emit)
npm --prefix ui run typecheck

# Frontend unit tests (Vitest, single run)
npm --prefix ui test
```

Useful variations:

```bash
# One crate
cargo test -p agentundo-recovery
cargo test -p agentundo-storage
cargo test -p agentundo-integrations

# One test by name, with output (the filter matches test names, not files)
cargo test -p agentundo-diff generate
cargo test -p agentundo-storage snapshots_remain -- --nocapture

# Frontend watch mode
npm --prefix ui run test:watch

# Apply formatting instead of only checking it
cargo fmt --all
```

Notes:

- **Stack size.** CI sets `RUST_MIN_STACK=8388608` for the Rust job because the
  provider registry tests overflow the default main-thread stack. If a local
  `cargo test --workspace` aborts with a stack overflow, run it the same way:

  ```bash
  RUST_MIN_STACK=8388608 cargo test --workspace
  ```

- **Hermetic by default.** Tests that need a real environment are `#[ignore]`d so
  `cargo test --workspace` stays hermetic:
  `crates/ai/tests/real_ollama.rs` (needs a local Ollama service),
  `crates/integrations/tests/real_environment.rs` (reads the real user home and
  real tool databases), and the diagnostic harnesses in
  `crates/storage/tests/benchmark.rs` and `crates/storage/tests/query_plan.rs`.
  Run them explicitly:

  ```bash
  cargo test -p agentundo-ai --test real_ollama -- --ignored
  cargo test -p agentundo-integrations --test real_environment -- --ignored
  cargo test -p agentundo-storage --test benchmark -- --ignored
  ```

  The ignored integration tests additionally read `AGENTUNDO_REAL_HOME`,
  `AGENTUNDO_REAL_PROJECT_ROOT`, `AGENTUNDO_REAL_CODEX_ROOT`,
  `AGENTUNDO_REAL_CLAUDE_ROOT`, `AGENTUNDO_REAL_OLLAMA_URL` and
  `AGENTUNDO_REAL_OLLAMA_MODEL` when set.

- **Frontend test environment.** Vitest runs with `environment: jsdom`,
  `setupFiles: ['./src/test/setup.ts']` and matches
  `src/**/*.test.{ts,tsx}` (`ui/vite.config.ts`). Component tests use Testing
  Library; new UI behaviour belongs in a `*.test.ts(x)` file next to the code.

- **CI matrix.** The Rust and UI jobs both run on `ubuntu-latest` and
  `macos-latest`. Windows is compile-verified only, not runtime-verified; see
  `WIN-2` in [docs/technical-debt.md](technical-debt.md).

## 10. Release build and packaging

```bash
npm --prefix ui run desktop:build
```

This runs `cd .. && tauri build`, which:

1. runs `build.beforeBuildCommand` (`npm run build`) in `ui/` — `tsc --noEmit`
   followed by `vite build` into `ui/dist`;
2. compiles the workspace in release mode with the CLI-enabled
   `custom-protocol` feature, so the frontend assets from
   `build.frontendDist` (`../ui/dist`) are embedded in the binary instead of
   loaded from a dev server;
3. bundles the application according to `bundle.targets = "all"`.

Output on macOS:

```
target/release/bundle/macos/AgentUndo.app
target/release/bundle/dmg/AgentUndo_<version>_<arch>.dmg
```

On Windows the bundler writes `target/release/bundle/msi/` and
`target/release/bundle/nsis/`; on Linux, `deb/`, `rpm/` and `appimage/`.

Additional notes:

- Vite emits no source maps in production on purpose (`sourcemap: false`), so a
  released bundle does not expose the source tree.
- The production CSP in `src-tauri/tauri.conf.json` is restrictive
  (`default-src 'self'`, no remote `script-src`). Do not relax it to make a
  feature work; route the data through IPC instead.
- No code-signing or notarisation configuration exists in the repository. Local
  builds are unsigned; distribution signing is a release task, not a developer
  setup step.
- Bundling is not covered by CI. `cargo build` and the test gates are; a packaged
  build is validated manually per release (see
  [docs/release-readiness.md](release-readiness.md)).

## 11. Developing a new agent adapter

Adapters live in `crates/integrations`. Each one is independent: enabling or
disabling it never affects another adapter, and adding a tool must not require a
change in `crates/core` or in the storage schema.

### The contract

Every adapter implements `ToolAdapter` (`crates/integrations/src/lib.rs`):

```rust
pub trait ToolAdapter: Send + Sync {
    fn key(&self) -> &'static str;
    fn descriptor(&self) -> ToolDescriptor;
    fn detect(&self, home: &Path) -> ToolDetection;
    fn poll(
        &self,
        context: &PollContext<'_>,
        cursor: &mut PollCursor,
    ) -> Result<Vec<AdapterEvent>, AdapterError>;
}
```

Rules the existing adapters follow and a new one must follow:

1. **Read-only.** Only documented local state of the tool is read. Nothing is
   written to the tool, no plugin is installed, no file content is transmitted.
   SQLite databases are opened through `open_read_only` (which sets
   `SQLITE_OPEN_READ_ONLY`, so a live WAL writer is never blocked).
2. **Honest capabilities.** A capability appears in the descriptor only when the
   adapter can read that fact from the tool's own record. An unsupported
   capability is absent, never "best effort". Router, provider, model and agent
   stay separate fields; an unknown fact stays `None`.
3. **Failure is local.** A missing tool, unreadable database or malformed record
   becomes `AdapterError` for that adapter only; other adapters keep running.
4. **Cursor-owned progress.** Incremental positions are kept in the caller-owned
   `PollCursor` (`counters`, `marks`, `offsets`), never persisted in the tool's
   files. Re-reading the same record must not produce a duplicate event.
5. **No side effects on `detect`.** Detection only stats documented paths and
   never executes the tool binary.

### Steps

1. **Add the module.** Create `crates/integrations/src/<tool>.rs` with the project
   file header, a unit struct (for example `pub struct MyToolAdapter;`) and its
   `impl ToolAdapter`. Use `crate::descriptor(...)` with a
   `const CAPABILITIES: CapabilityPairs` to build the descriptor, so every
   capability states its mechanism explicitly.

2. **Add a stable key.** Declare `pub const MY_TOOL_KEY: &str = "my-tool";` in
   `crates/integrations/src/lib.rs` next to `OPENCODE_KEY`, `CODEX_KEY`,
   `CLAUDE_CODE_KEY`, `CURSOR_KEY` and `ANTIGRAVITY_KEY`, and register the module
   with `pub mod <tool>;`.

3. **Add path discovery.** Put the documented data locations in
   `crates/integrations/src/discovery.rs` and a `detect_<tool>(home: &Path) ->
   ToolDetection` helper beside `detect_opencode`, `detect_codex`,
   `detect_claude_code`, `detect_cursor` and `detect_antigravity`. Path helpers
   take `home` as a parameter — it is never read from the environment inside the
   adapter, so tests cannot accidentally touch the real home directory.

4. **Translate records into events.** `poll` returns neutral `AdapterEvent`
   values from `agentundo_core::integration`; it never invents identity facts.
   Deduplicate with a stable key so a redelivered record is submitted once.

5. **Register the adapter.** Append it to `bundled_adapters()` in
   `crates/integrations/src/poller.rs`. That function is the single registration
   point used by the desktop runtime.

6. **Add setup guidance (different owner).** The desktop shell maps a tool key to
   user-facing setup steps in `setup_steps()` in
   `src-tauri/src/integration_runtime.rs`. Add an arm there; that file belongs to
   the desktop owner.

7. **No database migration.** Adapter state is stored through the existing
   integration tables (`integration_events`, `adapter_status`, `adapter_cursors`
   and the identity tables created by migrations 009–012). A new adapter needs no
   schema change.

8. **No frontend change.** The integration screen renders whatever
   `integration_status` returns: tool key, display name, installation state,
   capabilities and last error all come from the descriptor. A new bundled
   adapter appears without touching `ui/`.

9. **Test it.** Cover the translation with fixtures in a `#[cfg(test)]` module in
   the adapter file (the existing adapters do this), keep the suite hermetic, and
   use `#[ignore]`-gated tests for anything that needs a real installation, the
   way `crates/integrations/tests/real_environment.rs` does.

```bash
cargo test -p agentundo-integrations
cargo clippy -p agentundo-integrations --all-targets -- -D warnings
cargo fmt --all --check
```

### Checklist

- [ ] Only documented, read-only sources; SQLite opened read-only.
- [ ] Every claimed capability is actually readable; the rest is absent.
- [ ] Unknown agent/model/provider/router stays `None`.
- [ ] Re-polling produces no duplicate events.
- [ ] Errors are returned, never swallowed, and affect only this adapter.
- [ ] Header comment, English source and docs, `cargo fmt` and clippy clean.
- [ ] Registered in `bundled_adapters()`; setup steps added to the shell.
- [ ] Unit tests cover the record translation and the unavailable/format-error
      paths.

## 12. Coding standards

The authoritative text is [AGENTS.md](../AGENTS.md); the points that affect every
commit:

- **English everywhere in the artifact.** Source code, identifiers, inline
  comments, rustdoc/JSDoc, technical documentation and commit messages are
  English. Communication with the maintainer may be Turkish or English.
- **File headers.** Every new source file starts with the project header in the
  comment syntax of its language:

  ```rust
  // Copyright (c) 2026 Ahmet Kiremitci.
  // Licensed under the Apache License, Version 2.0.
  //
  // File: example.rs
  // Author: Ahmet Kiremitci
  // Description: One line describing the file
  ```

  Markdown and JSON use the HTML comment and `//` forms respectively; generated
  files and formats without comments are exempt. Third-party license notices are
  preserved.
- **Comments explain decisions, not syntax.** Document algorithms, ordering
  constraints, security decisions and why a trade-off was made; do not narrate
  the code. Public items carry documentation, including the error cases.
- **Formatting.** `.editorconfig` sets UTF-8, LF, spaces, 4-space indent and a
  final newline (2 spaces for Markdown, YAML, JSON); Rust follows `rustfmt`
  defaults. `cargo fmt --all --check` is a gate.
- **Lints.** `cargo clippy --workspace --all-targets -- -D warnings` is a gate:
  unused imports, needless clones and similar warnings fail the build.
- **Safety.** `unsafe` is forbidden in `core`, `storage`, `cli` and `ai`, and
  allowed in `recovery` only inside the anchored filesystem modules. Do not add
  `unsafe` to work around a borrow or an API.
- **Errors.** Library errors are `thiserror` enums with context; no panics on
  user input, no `unwrap()` outside tests and provably valid constants.
- **Persistence.** Never edit an applied migration. Add a numbered migration,
  register it in `MIGRATIONS`, and test the upgrade path.
- **Recovery safety.** No silent overwrite, no automatic application of
  AI-generated code, no destructive Git operations, conflicts stop and ask. These
  are product invariants, not preferences.
- **Tests.** New behaviour ships with tests. SQLite tests use `tempfile` data
  directories — never the real user data directory.

## 13. Contribution rules

From [CONTRIBUTING.md](../CONTRIBUTING.md) and the CI configuration:

1. **Open an issue** before large work, so the approach can be discussed before
   code exists.
2. **Work on a feature branch**, never directly on `main`:
   `git switch -c feat/short-description`.
3. **One logical change per pull request.** Mixed PRs are rejected on scope
   hygiene alone.
4. **Pass the quality gates locally** before opening a PR — the five commands in
   [section 9](#9-running-tests), plus `cargo build`:

   ```bash
   cargo build
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   npm --prefix ui run typecheck
   npm --prefix ui test
   ```

5. **Commit messages** follow [Conventional Commits](https://www.conventionalcommits.org/)
   in English, with a module scope where useful:
   - `feat(core): add content-addressed snapshot storage`
   - `fix(storage): prevent incomplete snapshot restoration`
   - `feat(desktop): add tray pause menu`
   - `docs: document the development workflow`
6. **Respect module ownership** (AGENTS.md, section 3): `crates/core`,
   `crates/storage`, `crates/diff` and `crates/cli` are the Rust core owner;
   `src-tauri` and `ui` are the desktop owner; `crates/recovery` and `crates/ai`
   are their own owners; only the orchestrator edits the root manifests,
   `AGENTS.md` and `opencode.jsonc`. Do not edit another owner's files in the
   same change.
7. **Review.** Every pull request is reviewed for ownership boundaries, standards
   compliance, tests and security implications before merging.
8. **Security.** Do not report vulnerabilities in public issues; follow
   [SECURITY.md](../SECURITY.md).
9. **Licensing.** Contributions are licensed under the Apache License 2.0.

## Further reading

| Document | Why read it |
| --- | --- |
| [README.md](../README.md) | Feature map, status and quick start |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | Workflow, commit style, review |
| [AGENTS.md](../AGENTS.md) | Ownership, standards, coordination workflow |
| [SECURITY.md](../SECURITY.md) | Security principles and reporting |
| [docs/integration-architecture.md](integration-architecture.md) | Capability model, event model, adapter contract |
| [docs/recovery-hierarchy.md](recovery-hierarchy.md) | Tool → agent → model → segment → change set, scopes |
| [docs/live-monitoring.md](live-monitoring.md) | Live event model and honest counters |
| [docs/ai-review.md](ai-review.md) · [docs/code-improvement.md](code-improvement.md) | Review and improvement pipelines |
| [docs/technical-debt.md](technical-debt.md) | Known debt, Windows gaps, accepted risks |
| [docs/release-readiness.md](release-readiness.md) | Current release decision and evidence |
