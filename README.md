<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: README.md
  Author: Ahmet Kiremitci
  Description: Project overview, feature status and quick links for AgentUndo
-->

![AgentUndo](docs/assets/logo.png)

# AgentUndo

**AI Agent Recovery, Review & Improvement**

_The Independent Safety Layer for AI Coding Agents_

AgentUndo is a local-first desktop application that records every change an AI
coding agent makes inside your project, shows you exactly what changed, and lets
you undo it safely. It stays independent of the agent, the model and the editor,
so a session that switched tools halfway through can still be reviewed and rolled
back as one story.

## The problem

AI coding agents are fast and confident, and occasionally wrong. A broad refactor,
an accidental deletion, a change made in the wrong file, or a run that quietly
kept going after you walked away is hard to reconstruct afterwards. Git helps when
the agent committed cleanly — and helps much less when it edited forty files
across three tools and never committed at all.

AgentUndo records what actually happened on disk before and after each operation,
keeps that history locally, and restores it deterministically when you ask.

## Why AgentUndo

- **Independent of any single agent or provider.** OpenCode, Codex, Claude Code
  and future tools are recorded through one neutral event model.
- **Local-first.** History, snapshots and settings live on your machine. No
  account, no cloud service.
- **Deterministic recovery, no AI required.** Recording, previewing and undoing
  changes never calls a model. AI features are optional and consent-gated.
- **Fail-closed by design.** A conflicting or drifted file is reported and
  skipped instead of being overwritten.

## Key features

| Module | Description | Status |
| --- | --- | --- |
| Recovery Engine | Before/after snapshots, session/agent/task/hunk-level undo and redo, dry-run preview, conflict detection | Available |
| Standards Compliance | Deterministic, offline audits of project files against configurable profiles | Available |
| Dashboard, Projects, Activity, Settings | Desktop screens over a read-only IPC surface | Available |
| AI Providers | Provider core, local Ollama, consent, quota and OS keychain credentials | Available |
| Live Monitoring | Real-time agent, model, session and change tracking with hand-over into recovery | Available |
| AI Review | Independent review of already recorded changes, structured findings, no automatic apply | Available (alpha) |
| Code Improvement | Scoped proposals applied only after an exact diff preview and explicit confirmation | Available (alpha) |

Recovery and standards work with no model configured. AI usage is optional
throughout; a paid provider is never enabled without your explicit approval.

## Supported agents and platforms

**Agents.** OpenCode is verified end to end: its local session data is read
read-only and its changes are recorded, previewed and undone on a real project.
Codex, Claude Code, Cursor and Antigravity adapters exist, but only the OpenCode
path has been validated as a complete workflow.

**Platforms.** Every published package is built and tested by the release
workflow; only macOS on Apple Silicon has been executed end to end.

| Platform | Packages | Verification |
| --- | --- | --- |
| macOS on Apple Silicon (arm64) | DMG | Runtime-verified (the only runtime-verified configuration) |
| macOS on Intel (x64) | DMG | Build + tests verified in CI, runtime-unverified |
| Linux x64 | DEB, AppImage | Build + tests verified in CI, runtime-unverified |
| Linux ARM64 | DEB, AppImage | Build + tests verified in CI, runtime-unverified |
| Windows x64 / ARM64 | — | Not published: the desktop test suite does not yet pass on Windows, so a patch release is required |

The Windows build compiles, but several desktop recovery/improvement tests fail
on Windows, so no Windows package is published. On Linux the AppImage was also
launched headlessly under Xvfb and stayed alive, so the launch smoke passed
there; the GUI was not exercised interactively and the recovery engine was not
run through it. On macOS Intel the DMG was built and tested but not launched.
See [docs/technical-debt.md](docs/technical-debt.md).

## Screenshots

![Dashboard in dark theme](docs/assets/screenshots/dashboard-dark.png)

_The dashboard: projects, recent activity and recovery readiness at a glance._

![Recovery tree](docs/assets/screenshots/recovery-tree.png)

_The tracking tree: tool, agent, model, execution segment and change set._

![Diff view](docs/assets/screenshots/recovery-diff.png)

_The diff view: the exact lines a plan would restore, before anything is written._

## Install and use

- [Installation guide](docs/install.md) — first run, permissions, uninstall.
- [Usage guide](docs/usage.md) — projects, monitoring, recovery and review screens.
- All packages: [github.com/akiremitci/agentundo/releases](https://github.com/akiremitci/agentundo/releases)

Direct downloads for `0.1.0-alpha` (each has a matching `.sha256` asset):

| Platform | Package |
| --- | --- |
| macOS Apple Silicon | [AgentUndo_0.1.0-alpha_aarch64.dmg](https://github.com/akiremitci/agentundo/releases/download/v0.1.0-alpha/AgentUndo_0.1.0-alpha_aarch64.dmg) |
| macOS Intel | [AgentUndo_0.1.0-alpha_macos_x86_64.dmg](https://github.com/akiremitci/agentundo/releases/download/v0.1.0-alpha/AgentUndo_0.1.0-alpha_macos_x86_64.dmg) |
| Linux x64 | [.deb](https://github.com/akiremitci/agentundo/releases/download/v0.1.0-alpha/AgentUndo_0.1.0-alpha_linux_x86_64.deb) · [.AppImage](https://github.com/akiremitci/agentundo/releases/download/v0.1.0-alpha/AgentUndo_0.1.0-alpha_linux_x86_64.AppImage) |
| Linux ARM64 | [.deb](https://github.com/akiremitci/agentundo/releases/download/v0.1.0-alpha/AgentUndo_0.1.0-alpha_linux_aarch64.deb) · [.AppImage](https://github.com/akiremitci/agentundo/releases/download/v0.1.0-alpha/AgentUndo_0.1.0-alpha_linux_aarch64.AppImage) |

The application is currently at `0.1.0-alpha`. See [CHANGELOG.md](CHANGELOG.md)
for the exact state of each feature.

## Privacy and local-first principle

- No telemetry. AgentUndo sends nothing about you or your project anywhere.
- No automatic source code uploads. Code leaves the machine only when you start a
  review or improvement run yourself, after a preview that names the exact data
  that would be sent.
- API keys are stored in the operating system credential store, never in plain
  text in the database.
- History and snapshots are stored in a local SQLite database and a local
  content-addressed snapshot directory.
- Git is never rewritten and your uncommitted work is never silently replaced.

The full policy is in [SECURITY.md](SECURITY.md).

## Building from source

```bash
npm --prefix ui ci          # frontend dependencies
npm --prefix ui run desktop:dev    # development window
npm --prefix ui run desktop:build  # release bundle under target/release/bundle/
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and the project standards in
[AGENTS.md](AGENTS.md).

## License

Licensed under the [Apache License 2.0](LICENSE).

Copyright (c) 2026 Ahmet Kiremitci.
