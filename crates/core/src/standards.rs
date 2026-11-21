// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: standards.rs
// Author: Ahmet Kiremitci
// Description: Standards domain types

//! Standards domain types shared across crates.

pub mod profile;

use serde::{Deserialize, Serialize};

/// Severity of one rule and of the findings it produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// A rule the project should fix; it breaks the shipped standard.
    Error,
    /// A rule worth fixing, but not a hard violation.
    Warning,
}

impl Severity {
    /// Stable lowercase name used by the IPC contract.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// Stable identifier of one rule of the default profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleId {
    /// A supported file does not start with the required header block.
    FileHeader,
    /// The `File:` header field does not name the file that carries it.
    FileHeaderName,
    /// The project root has no `LICENSE` file.
    LicenseFile,
    /// The project root has no `README.md`.
    ReadmeFile,
}

impl RuleId {
    /// Stable rule id used by the IPC contract and shown on the screen.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FileHeader => "AU-HDR-001",
            Self::FileHeaderName => "AU-HDR-002",
            Self::LicenseFile => "AU-REPO-001",
            Self::ReadmeFile => "AU-REPO-002",
        }
    }

    /// Severity shipped with the default profile.
    pub fn severity(self) -> Severity {
        match self {
            Self::FileHeader | Self::LicenseFile => Severity::Error,
            Self::FileHeaderName | Self::ReadmeFile => Severity::Warning,
        }
    }
}

pub use profile::{
    default_profile, neutral_profile, CloneProfileError, Profile, ProfileId, ProfileIdError,
    ProfileName, ProfileNameError, ProfileRegistry, RemoveProfileError, Rule, RuleCategory,
};
