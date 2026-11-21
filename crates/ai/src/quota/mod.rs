// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: Quota module - token usage limits and reservations

//! Quota management for AI provider token usage.
//!
//! Tracks daily and monthly token consumption per provider/project with
//! atomic reservation to handle concurrent operations safely.

pub mod manager;

pub use manager::{
    PeriodUsage, QuotaError, QuotaLimits, QuotaManager, QuotaPeriod, QuotaReservation, QuotaUsage,
};
