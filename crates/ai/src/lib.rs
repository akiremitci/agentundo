// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Standards compliance module of AgentUndo

//! Standards compliance checks for AgentUndo.
//!
//! The module is deliberately deterministic and offline: it reads project files
//! and reports deviations from the shipped default profile. No model, provider
//! or network call is made, so the core product keeps working without any AI
//! configuration.
//!
//! The profile is data, not behaviour: [`standards::DEFAULT_PROFILE`] is the
//! AgentUndo default, and the scan takes the profile's rules into account
//! through stable [`standards::RuleId`] values. Adding a second profile later
//! means adding rules and a profile identifier, not rewriting the scan.

#![forbid(unsafe_code)]

pub mod consent;
pub mod execution;
pub mod improvement;
pub mod provider;
pub mod quota;
pub mod review;
pub mod security;
pub mod standards;
