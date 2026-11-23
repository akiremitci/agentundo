<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: README.md
  Author: Ahmet Kiremitci
  Description: Project overview and quick start for AgentUndo
-->

# AgentUndo

**AI Agent Recovery, Review & Improvement**

_The Independent Safety Layer for AI Coding Agents_

AgentUndo is a standalone, open-source desktop application that records the
changes AI coding agents make in your projects, reviews them, detects
anomalies, checks compliance with project standards, suggests improvements,
and lets you roll changes back safely.

It works independently of OpenCode, Codex, Claude Code, and future AI coding
agents. It is not tied to a single AI provider, editor, operating system, or
Git.

## Features

| Module | Description | Status |
| --- | --- | --- |
| Recovery Engine | Before/after snapshots, session/file/hunk-level undo, redo, conflict detection | Available |
| Standards Compliance | Deterministic audits of project files against configurable profiles | Available |
| Dashboard, Projects, Activity, Settings | Desktop screens over the read-only IPC surface | Available |
| AI Providers | Provider core, local Ollama, consent, quota and keychain | Available |
| AI Review | Independent review of AI-generated changes with risk ratings | Planned |
| Code Improvement | Concrete improvement suggestions with optional suggested diffs | Planned |

AI usage is optional: the recovery and standards features are deterministic and
work without any AI model configured.

## Technology

- **Core Engine:** Rust
- **Desktop Application:** Tauri 2
- **Frontend:** React + TypeScript
- **Metadata Database:** SQLite
- **Snapshot Storage:** Content-addressed storage
- **CLI:** Rust / clap

## Building

```bash
# Install frontend dependencies
npm --prefix ui ci

# Development shell (starts the UI dev server and the desktop window)
npm --prefix ui run desktop:dev

# Release bundle: produces .app and .dmg under target/release/bundle/
npm --prefix ui run desktop:build
```

## Testing

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

npm --prefix ui run typecheck
npm --prefix ui test
```

## Platforms

macOS (Apple Silicon and Intel), Windows, Linux.

Windows builds are compile-verified but **runtime-unverified**: the recovery
test suite has not been executed on a Windows host. See
[docs/technical-debt.md](docs/technical-debt.md) (`WIN-2`) before relying on a
Windows build.

## Status

Early development — version `0.1.0-alpha`. See [CHANGELOG.md](CHANGELOG.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).

## License

Licensed under the [Apache License 2.0](LICENSE).

Copyright (c) 2026 Ahmet Kiremitci.
