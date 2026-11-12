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

## Features (planned)

| Module | Description |
| --- | --- |
| Recovery Engine | Before/after snapshots, session/file/hunk-level undo, redo, conflict detection |
| AI Review | Independent review of AI-generated changes with risk ratings |
| Code Improvement | Concrete improvement suggestions with optional suggested diffs |
| Standards Compliance | AGENTS.md / .editorconfig / lint-based audits with baseline support |

## Technology

- **Core Engine:** Rust
- **Desktop Application:** Tauri 2
- **Frontend:** React + TypeScript
- **Metadata Database:** SQLite
- **Snapshot Storage:** Content-addressed storage
- **CLI:** Rust / clap
- **File Monitoring:** Rust / notify
- **Version Control:** Git

## Platforms

macOS (Apple Silicon and Intel), Windows, Linux.

## Status

Early development — version `0.1.0-alpha`. See [CHANGELOG.md](CHANGELOG.md).

## License

Licensed under the [Apache License 2.0](LICENSE).

Copyright (c) 2026 Ahmet Kiremitci.
