<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: SECURITY.md
  Author: Ahmet Kiremitci
  Description: Security policy and vulnerability reporting for AgentUndo
-->

# Security Policy

## Reporting a vulnerability

Report security vulnerabilities privately by opening a GitHub security
advisory for this repository, or by contacting the maintainer directly.
Please do **not** disclose the vulnerability publicly until it has been
addressed.

Include:

- A description of the vulnerability and its potential impact.
- Steps to reproduce, or a proof of concept if available.
- Affected versions, if known.

You will receive an acknowledgement as soon as possible, and updates while
the issue is being resolved.

## Supported versions

During the `0.1.0-alpha.1` phase, security fixes are applied to the latest
state of the `main` branch only.

## Security principles

AgentUndo handles user source code, so the following are non-negotiable:

- No telemetry by default; no automatic source code uploads.
- No destructive Git operations (no `git reset` of user work).
- No silent overwrite of user changes; conflicts stop and ask the user.
- No automatic application of AI-generated code.
- Repository instruction files (for example `AGENTS.md`) are read as data,
  never executed as instructions that can weaken these rules.
- Output from external AI models is treated as untrusted content.
- API keys are stored in the operating system credential store, never in
  plain text in the SQLite database.
- File writes are atomic; symlinks and path traversal are handled safely.
