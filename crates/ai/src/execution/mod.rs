// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: Execution module - central AI execution service

//! Central AI execution service with security, quota, and consent enforcement.

pub mod service;

pub use service::{AiExecutionService, ExecutionConfig, ExecutionError, PreflightResult};
