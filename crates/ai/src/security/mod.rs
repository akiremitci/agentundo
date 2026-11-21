// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: Security module - secret storage and keychain management

//! Security infrastructure for AgentUndo AI providers.
//!
//! Provides secure secret storage using system keychains with a memory fallback
//! for testing. API keys and other credentials are never written to SQLite or
//! logged in plaintext.

pub mod keychain;

pub use keychain::{
    KeychainError, KeychainManager, MemorySecretStore, SecretStore, SystemKeychain,
};
