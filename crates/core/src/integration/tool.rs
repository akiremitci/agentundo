// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: tool.rs
// Author: Ahmet Kiremitci
// Description: Tool identity and capability descriptors for integration adapters

//! Tool identity and capability claims.
//!
//! AgentUndo tracks any AI development tool, so the core only knows a tool by
//! its stable [`ToolKey`]. Nothing in this module names a concrete product:
//! adapter crates register their own descriptor, and the core never branches on
//! a tool.
//!
//! ## Capability honesty
//!
//! A descriptor lists the capabilities the adapter can actually report and, for
//! each one, the mechanism it uses to learn it. A capability that is absent is
//! unsupported; there is no "unknown" or "probably" entry. This keeps the
//! product from promising data it cannot obtain: a tool that exposes no token
//! usage simply does not claim [`AdapterCapability::TokenUsage`], and its
//! statistics stay empty instead of being estimated.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use crate::error::{CoreError, CoreResult};

/// Maximum accepted key length for a tool or instance key.
const MAX_KEY_LENGTH: usize = 96;

/// Stable, machine-readable identity of a development tool.
///
/// The key is a lowercase slug such as `opencode`, `claude-code` or `cursor`. It
/// is what an adapter, a stored record and a filter all agree on. Display names
/// are localized presentation and are never used for matching.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ToolKey(String);

impl ToolKey {
    /// Key of the built-in filesystem watcher.
    pub const WATCHER: &'static str = "watcher";
    /// Key of changes the user made without a development tool.
    pub const MANUAL: &'static str = "manual";

    /// Validates and creates a tool key.
    ///
    /// A key starts with an ASCII letter or digit, continues with ASCII letters,
    /// digits, `-` or `_`, and is at most [`MAX_KEY_LENGTH`] characters. The
    /// strict form keeps a key usable as a settings key and as a filter value.
    pub fn new(value: impl AsRef<str>) -> CoreResult<Self> {
        let value = value.as_ref();
        let valid = !value.is_empty()
            && value.len() <= MAX_KEY_LENGTH
            && value
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphanumeric())
            && value.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '-' || character == '_'
            });
        if !valid {
            return Err(CoreError::invalid_input(format!(
                "invalid tool key '{value}': use 1..={MAX_KEY_LENGTH} ASCII letters, digits, '-' or '_'"
            )));
        }
        Ok(Self(value.to_owned()))
    }

    /// Returns the key as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for ToolKey {
    type Err = CoreError;

    fn from_str(value: &str) -> CoreResult<Self> {
        Self::new(value)
    }
}

/// Identity of one running or installed instance of a tool inside a project.
///
/// A tool can watch a project from several processes (two editor windows, a
/// terminal agent and an IDE agent). The instance key is the adapter's own
/// stable identifier for that process or workspace, so two instances of the
/// same tool never merge into one identity. It is deliberately opaque to the
/// core: the meaning is owned by the adapter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ToolInstanceKey(String);

impl ToolInstanceKey {
    /// Validates and creates an instance key.
    pub fn new(value: impl AsRef<str>) -> CoreResult<Self> {
        let value = value.as_ref().trim();
        if value.is_empty() {
            return Err(CoreError::invalid_input(
                "tool instance key must not be empty",
            ));
        }
        if value.chars().count() > 256 {
            return Err(CoreError::invalid_input(
                "tool instance key must be at most 256 characters",
            ));
        }
        if value.chars().any(|character| character.is_control()) {
            return Err(CoreError::invalid_input(
                "tool instance key must not contain control characters",
            ));
        }
        Ok(Self(value.to_owned()))
    }

    /// Returns the key as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolInstanceKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A fact an adapter may be able to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AdapterCapability {
    /// The tool is installed and its workspace is known.
    ToolDetection,
    /// The name and role of the acting agent.
    AgentDetection,
    /// Sub-agents and their parent relationship.
    SubagentDetection,
    /// The model in use for a piece of work.
    ModelDetection,
    /// The real provider behind the model.
    ProviderDetection,
    /// The API router the request went through, when any.
    RouterDetection,
    /// Session and run boundaries.
    SessionDetection,
    /// The task or ticket a session works on.
    TaskDetection,
    /// Which files an operation changed.
    FileChanges,
    /// Model changes inside a session.
    ModelChanges,
    /// Agent changes inside a session.
    AgentChanges,
    /// Whether the agent is running, waiting, testing or finished.
    RunState,
    /// Token accounting reported by the tool.
    TokenUsage,
    /// Events pushed while the work happens, instead of read afterwards.
    RealtimeEvents,
}

impl AdapterCapability {
    /// Every capability, in a stable order.
    pub const ALL: [Self; 14] = [
        Self::ToolDetection,
        Self::AgentDetection,
        Self::SubagentDetection,
        Self::ModelDetection,
        Self::ProviderDetection,
        Self::RouterDetection,
        Self::SessionDetection,
        Self::TaskDetection,
        Self::FileChanges,
        Self::ModelChanges,
        Self::AgentChanges,
        Self::RunState,
        Self::TokenUsage,
        Self::RealtimeEvents,
    ];

    /// Stable wire and documentation spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ToolDetection => "tool-detection",
            Self::AgentDetection => "agent-detection",
            Self::SubagentDetection => "subagent-detection",
            Self::ModelDetection => "model-detection",
            Self::ProviderDetection => "provider-detection",
            Self::RouterDetection => "router-detection",
            Self::SessionDetection => "session-detection",
            Self::TaskDetection => "task-detection",
            Self::FileChanges => "file-changes",
            Self::ModelChanges => "model-changes",
            Self::AgentChanges => "agent-changes",
            Self::RunState => "run-state",
            Self::TokenUsage => "token-usage",
            Self::RealtimeEvents => "realtime-events",
        }
    }
}

impl AdapterCapability {
    /// Parses the stable spelling.
    pub fn parse(value: &str) -> CoreResult<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|capability| capability.as_str() == value)
            .ok_or_else(|| CoreError::invalid_input(format!("unknown adapter capability: {value}")))
    }
}

impl fmt::Display for AdapterCapability {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// How an adapter learns one fact.
///
/// The mechanism is part of the claim because the same fact read from an
/// official event stream and guessed from a process list have very different
/// reliability. Only documented, supported mechanisms belong here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IntegrationMechanism {
    /// An official hook the tool invokes.
    NativeHook,
    /// An official plugin or extension API.
    Plugin,
    /// An official event stream or callback.
    EventStream,
    /// A documented local API or socket.
    LocalApi,
    /// A log file the tool writes.
    LogFile,
    /// A state or configuration file the tool writes.
    StateFile,
    /// Observing the workspace filesystem.
    FileWatch,
    /// The user states the identity explicitly.
    DeclaredByUser,
}

impl IntegrationMechanism {
    /// Stable wire and documentation spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NativeHook => "native-hook",
            Self::Plugin => "plugin",
            Self::EventStream => "event-stream",
            Self::LocalApi => "local-api",
            Self::LogFile => "log-file",
            Self::StateFile => "state-file",
            Self::FileWatch => "file-watch",
            Self::DeclaredByUser => "declared-by-user",
        }
    }
}

impl IntegrationMechanism {
    /// Parses the stable spelling.
    pub fn parse(value: &str) -> CoreResult<Self> {
        match value {
            "native-hook" => Ok(Self::NativeHook),
            "plugin" => Ok(Self::Plugin),
            "event-stream" => Ok(Self::EventStream),
            "local-api" => Ok(Self::LocalApi),
            "log-file" => Ok(Self::LogFile),
            "state-file" => Ok(Self::StateFile),
            "file-watch" => Ok(Self::FileWatch),
            "declared-by-user" => Ok(Self::DeclaredByUser),
            other => Err(CoreError::invalid_input(format!(
                "unknown integration mechanism: {other}"
            ))),
        }
    }
}

impl fmt::Display for IntegrationMechanism {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One capability together with the mechanism that provides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CapabilitySupport {
    /// The reported fact.
    pub capability: AdapterCapability,
    /// How the adapter learns it.
    pub mechanism: IntegrationMechanism,
}

impl CapabilitySupport {
    /// Creates a support claim.
    pub const fn new(capability: AdapterCapability, mechanism: IntegrationMechanism) -> Self {
        Self {
            capability,
            mechanism,
        }
    }
}

/// Set of capabilities an adapter claims.
///
/// The set is normalized on construction: each capability appears at most once
/// and iteration follows [`AdapterCapability::ALL`], so two adapters that claim
/// the same facts produce the same ordered list. Asking for an unsupported
/// capability simply returns `false`; there is no way to mark one as "unknown".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapabilitySet {
    supports: Vec<CapabilitySupport>,
}

impl CapabilitySet {
    /// Creates an empty set: nothing is supported.
    pub fn none() -> Self {
        Self::default()
    }

    /// Builds a set, rejecting a capability that is claimed twice.
    ///
    /// A duplicate is an adapter bug: one fact cannot be provided by two
    /// mechanisms, and silently keeping one would misreport how the data is
    /// obtained.
    pub fn new(supports: impl IntoIterator<Item = CapabilitySupport>) -> CoreResult<Self> {
        let mut ordered = Vec::new();
        for support in supports {
            if ordered
                .iter()
                .any(|existing: &CapabilitySupport| existing.capability == support.capability)
            {
                return Err(CoreError::invalid_input(format!(
                    "capability '{}' is claimed more than once",
                    support.capability
                )));
            }
            ordered.push(support);
        }
        ordered.sort_by_key(|support| {
            AdapterCapability::ALL
                .iter()
                .position(|capability| *capability == support.capability)
        });
        Ok(Self { supports: ordered })
    }

    /// Reports whether the capability is supported.
    pub fn supports(&self, capability: AdapterCapability) -> bool {
        self.supports
            .iter()
            .any(|support| support.capability == capability)
    }

    /// Returns the mechanism that provides a capability, when it is supported.
    pub fn mechanism(&self, capability: AdapterCapability) -> Option<IntegrationMechanism> {
        self.supports
            .iter()
            .find(|support| support.capability == capability)
            .map(|support| support.mechanism)
    }

    /// Every claim, in stable order.
    pub fn supports_list(&self) -> &[CapabilitySupport] {
        &self.supports
    }

    /// Number of claimed capabilities.
    pub fn len(&self) -> usize {
        self.supports.len()
    }

    /// `true` when the adapter claims no capability.
    pub fn is_empty(&self) -> bool {
        self.supports.is_empty()
    }

    /// Names of the supported capabilities, for diagnostics and documentation.
    pub fn names(&self) -> BTreeSet<&'static str> {
        self.supports
            .iter()
            .map(|support| support.capability.as_str())
            .collect()
    }
}

/// What an adapter can do and how it learns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolDescriptor {
    key: ToolKey,
    display_name: String,
    capabilities: CapabilitySet,
}

impl ToolDescriptor {
    /// Creates a descriptor.
    ///
    /// The display name is presentation only and is stored verbatim after
    /// trimming; it is never used to match tools.
    pub fn new(
        key: ToolKey,
        display_name: impl AsRef<str>,
        capabilities: CapabilitySet,
    ) -> CoreResult<Self> {
        let display_name = display_name.as_ref().trim();
        if display_name.is_empty() {
            return Err(CoreError::invalid_input(
                "tool display name must not be empty",
            ));
        }
        if display_name.chars().count() > 128 {
            return Err(CoreError::invalid_input(
                "tool display name must be at most 128 characters",
            ));
        }
        if display_name.chars().any(|character| character.is_control()) {
            return Err(CoreError::invalid_input(
                "tool display name must not contain control characters",
            ));
        }
        Ok(Self {
            key,
            display_name: display_name.to_owned(),
            capabilities,
        })
    }

    /// Stable tool key.
    pub fn key(&self) -> &ToolKey {
        &self.key
    }

    /// Human readable tool name.
    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    /// Claimed capabilities.
    pub fn capabilities(&self) -> &CapabilitySet {
        &self.capabilities
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_keys_accept_slugs_and_reject_other_forms() {
        for valid in ["opencode", "claude-code", "cursor_2", "a"] {
            assert!(ToolKey::new(valid).is_ok(), "{valid} should be valid");
        }
        for invalid in [
            "",
            "-leading",
            "with space",
            "Ümlaut",
            "a/b",
            "x".repeat(200).as_str(),
        ] {
            assert!(
                ToolKey::new(invalid).is_err(),
                "{invalid} should be rejected"
            );
        }
        assert_eq!(ToolKey::new("opencode").unwrap().as_str(), "opencode");
        assert_eq!(ToolKey::WATCHER, "watcher");
        assert_eq!(ToolKey::MANUAL, "manual");
    }

    #[test]
    fn instance_keys_are_trimmed_and_bounded() {
        assert_eq!(
            ToolInstanceKey::new("  workspace-1  ").unwrap().as_str(),
            "workspace-1"
        );
        assert!(ToolInstanceKey::new("   ").is_err());
        assert!(ToolInstanceKey::new("bad\nkey").is_err());
    }

    #[test]
    fn a_capability_cannot_be_claimed_twice() {
        let duplicate = CapabilitySet::new([
            CapabilitySupport::new(AdapterCapability::FileChanges, IntegrationMechanism::Plugin),
            CapabilitySupport::new(
                AdapterCapability::FileChanges,
                IntegrationMechanism::LogFile,
            ),
        ]);
        assert!(duplicate.is_err());
    }

    #[test]
    fn a_capability_set_is_ordered_and_reports_mechanisms() {
        let set = CapabilitySet::new([
            CapabilitySupport::new(AdapterCapability::TokenUsage, IntegrationMechanism::LogFile),
            CapabilitySupport::new(
                AdapterCapability::ToolDetection,
                IntegrationMechanism::Plugin,
            ),
        ])
        .expect("valid set");

        assert_eq!(
            set.supports_list()
                .iter()
                .map(|support| support.capability)
                .collect::<Vec<_>>(),
            vec![
                AdapterCapability::ToolDetection,
                AdapterCapability::TokenUsage
            ]
        );
        assert!(set.supports(AdapterCapability::ToolDetection));
        assert!(!set.supports(AdapterCapability::RunState));
        assert_eq!(
            set.mechanism(AdapterCapability::TokenUsage),
            Some(IntegrationMechanism::LogFile)
        );
        assert_eq!(set.mechanism(AdapterCapability::RunState), None);
        assert_eq!(set.len(), 2);
        assert!(!set.is_empty());
        assert!(CapabilitySet::none().is_empty());
    }

    #[test]
    fn descriptors_validate_their_display_name() {
        let capabilities = CapabilitySet::none();
        assert!(
            ToolDescriptor::new(ToolKey::new("cursor").unwrap(), "  ", capabilities.clone())
                .is_err()
        );
        assert!(ToolDescriptor::new(
            ToolKey::new("cursor").unwrap(),
            "bad\nname",
            capabilities.clone()
        )
        .is_err());

        let descriptor =
            ToolDescriptor::new(ToolKey::new("cursor").unwrap(), " Cursor ", capabilities)
                .expect("valid descriptor");
        assert_eq!(descriptor.display_name(), "Cursor");
        assert_eq!(descriptor.key().as_str(), "cursor");
    }

    #[test]
    fn every_capability_has_a_unique_spelling() {
        let names: BTreeSet<&str> = AdapterCapability::ALL
            .iter()
            .map(|capability| capability.as_str())
            .collect();
        assert_eq!(names.len(), AdapterCapability::ALL.len());
    }

    #[test]
    fn capabilities_and_mechanisms_parse_their_stable_spelling() {
        for capability in AdapterCapability::ALL {
            assert_eq!(
                AdapterCapability::parse(capability.as_str()).expect("parses"),
                capability
            );
        }
        for mechanism in [
            IntegrationMechanism::NativeHook,
            IntegrationMechanism::Plugin,
            IntegrationMechanism::EventStream,
            IntegrationMechanism::LocalApi,
            IntegrationMechanism::LogFile,
            IntegrationMechanism::StateFile,
            IntegrationMechanism::FileWatch,
            IntegrationMechanism::DeclaredByUser,
        ] {
            assert_eq!(
                IntegrationMechanism::parse(mechanism.as_str()).expect("parses"),
                mechanism
            );
        }
        assert!(AdapterCapability::parse("mind-reading").is_err());
        assert!(IntegrationMechanism::parse("guesswork").is_err());
    }
}
