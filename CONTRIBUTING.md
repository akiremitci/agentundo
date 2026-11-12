<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: CONTRIBUTING.md
  Author: Ahmet Kiremitci
  Description: Contribution guidelines for AgentUndo
-->

# Contributing to AgentUndo

Thank you for your interest in contributing.

## Ground rules

- Read [AGENTS.md](AGENTS.md) first: it defines the repository layout, module
  ownership, coding standards, and the coordination workflow.
- All source code, comments, technical documentation, and Git commit messages
  are written in English. Communication with the maintainers may be in
  Turkish or English.
- Every new source file carries a header with the author and the Apache 2.0
  license notice (see AGENTS.md, section "Source file headers").
- Contributions are licensed under the Apache License 2.0.

## Workflow

1. Open an issue describing the change before starting large work.
2. Create a feature branch; never work directly on `main`.
3. Keep changes scoped: one logical change per pull request.
4. Make sure `cargo build`, `cargo test`, `cargo fmt --check`,
   `cargo clippy`, and the frontend build/tests pass.
5. Open a pull request with a clear description and the motivation for the
   change.

## Commit messages

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/)
in English, for example:

- `feat(core): add content-addressed snapshot storage`
- `fix(storage): prevent incomplete snapshot restoration`
- `docs: document project architecture`

## Code review

All pull requests are reviewed before merging. Reviewers check module
ownership boundaries, standards compliance, tests, and security implications.

## Security

Please do not report security vulnerabilities through public issues. See
[SECURITY.md](SECURITY.md).
