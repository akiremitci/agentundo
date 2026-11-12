<!--
  Copyright (c) 2026 Ahmet Kiremitci.
  Licensed under the Apache License, Version 2.0.

  File: CHANGELOG.md
  Author: Ahmet Kiremitci
  Description: Changelog following Keep a Changelog format
-->

# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Project-scoped OpenCode agent infrastructure and development standards.
- Repository foundation: license, README, contributing and security policies.
- Cargo workspace with core domain contracts, SQLite storage foundation
  (migrations, project registration, content-addressed snapshot store), and
  the clap-based CLI skeleton.
- Tauri 2 desktop shell with IPC commands and a React + TypeScript frontend
  skeleton (design tokens, light/dark themes, en/tr i18n, nine-section
  navigation).

## [0.1.0-alpha] - Unreleased

Initial alpha milestone. Not yet released.

[Unreleased]: https://github.com/ahmetkiremitci/agentundo/compare/v0.1.0-alpha...HEAD
[0.1.0-alpha]: https://github.com/ahmetkiremitci/agentundo/releases/tag/v0.1.0-alpha
