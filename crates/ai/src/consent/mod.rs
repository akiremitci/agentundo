// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: Consent module - user approval for AI data transfers

//! Consent management for external AI data transfers.
//!
//! Tracks user consent for sending code/data to AI providers. Consent is
//! scoped by project, provider, model, purpose, and data scope.

pub mod manager;

pub use manager::{
    ConsentDecision, ConsentError, ConsentManager, ConsentPurpose, ConsentRecord, DataScope,
};
