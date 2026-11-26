// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: identity.rs
// Author: Ahmet Kiremitci
// Description: Agent, model and attribution value types shared by adapters

//! Who did the work, with which model, and how AgentUndo knows it.
//!
//! Three identities are deliberately separate because they are routinely
//! conflated by tools and by humans:
//!
//! - the **agent** (a role such as `rust-engineer`, possibly a sub-agent of
//!   another agent),
//! - the **router** an API request went through (for example a local gateway),
//! - the **provider** that actually runs the model, and the **model** itself.
//!
//! A router is never stored as a provider or as a model. Keeping the three
//! fields apart is what lets a user ask "show me everything that ran through
//! this router" without corrupting the model statistics.
//!
//! ## Unknown is a value, not a guess
//!
//! Every field is optional. An absent field means "not reported"; readers show
//! it as unknown. Nothing here derives an agent from a model, a model from an
//! agent, or either from timing: a wrong attribution is worse than a missing
//! one, because it would scope an undo to another agent's work.

use std::fmt;

use crate::error::{CoreError, CoreResult};

/// Maximum accepted length of a name, provider, model or router.
const MAX_LABEL_LENGTH: usize = 200;

fn validate_label(value: &str, what: &str) -> CoreResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(CoreError::invalid_input(format!(
            "{what} must not be empty"
        )));
    }
    if trimmed.chars().count() > MAX_LABEL_LENGTH {
        return Err(CoreError::invalid_input(format!(
            "{what} must be at most {MAX_LABEL_LENGTH} characters"
        )));
    }
    if trimmed.chars().any(|character| character.is_control()) {
        return Err(CoreError::invalid_input(format!(
            "{what} must not contain control characters"
        )));
    }
    Ok(trimmed.to_owned())
}

/// Role of an agent inside its tool.
///
/// `Unknown` is a real value: some tools expose an agent name but not its role.
/// Recording `Unknown` is honest; inventing `Main` for it would be a guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AgentKind {
    /// An agent that spawns and coordinates sub-agents.
    Orchestrator,
    /// The single agent of a single-agent tool.
    Main,
    /// An agent started by another agent.
    Subagent,
    /// The name is known but its role was not reported.
    Unknown,
}

impl AgentKind {
    /// Stable storage spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Orchestrator => "orchestrator",
            Self::Main => "main",
            Self::Subagent => "subagent",
            Self::Unknown => "unknown",
        }
    }

    /// Parses the storage spelling.
    pub fn parse(value: &str) -> CoreResult<Self> {
        match value {
            "orchestrator" => Ok(Self::Orchestrator),
            "main" => Ok(Self::Main),
            "subagent" => Ok(Self::Subagent),
            "unknown" => Ok(Self::Unknown),
            other => Err(CoreError::invalid_input(format!(
                "unknown agent kind: {other}"
            ))),
        }
    }
}

impl fmt::Display for AgentKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Identity of an agent as reported by an adapter.
///
/// The parent is another agent's name inside the same tool instance: a
/// sub-agent belongs to the instance that spawned it, not to a global registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentIdentity {
    name: String,
    kind: AgentKind,
    parent: Option<String>,
}

impl AgentIdentity {
    /// Creates an agent identity.
    pub fn new(name: impl AsRef<str>, kind: AgentKind) -> CoreResult<Self> {
        Ok(Self {
            name: validate_label(name.as_ref(), "agent name")?,
            kind,
            parent: None,
        })
    }

    /// Links the agent to the agent that spawned it.
    ///
    /// A self-reference is rejected: an agent cannot be its own parent, and such
    /// a row would make a session tree walk meaningless.
    pub fn with_parent(mut self, parent: impl AsRef<str>) -> CoreResult<Self> {
        let parent = validate_label(parent.as_ref(), "parent agent name")?;
        if parent == self.name {
            return Err(CoreError::invalid_input(
                "an agent cannot be its own parent",
            ));
        }
        self.parent = Some(parent);
        Ok(self)
    }

    /// Agent name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Reported role.
    pub fn kind(&self) -> AgentKind {
        self.kind
    }

    /// Parent agent name, when reported.
    pub fn parent(&self) -> Option<&str> {
        self.parent.as_deref()
    }
}

/// Router, provider and model of one piece of work, kept apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelContext {
    router: Option<String>,
    provider: Option<String>,
    model: Option<String>,
}

impl ModelContext {
    /// Creates an empty context: nothing is known.
    pub fn unknown() -> Self {
        Self::default()
    }

    /// Sets the API router the request went through.
    pub fn with_router(mut self, router: impl AsRef<str>) -> CoreResult<Self> {
        self.router = Some(validate_label(router.as_ref(), "router")?);
        Ok(self)
    }

    /// Sets the real provider behind the model.
    pub fn with_provider(mut self, provider: impl AsRef<str>) -> CoreResult<Self> {
        self.provider = Some(validate_label(provider.as_ref(), "provider")?);
        Ok(self)
    }

    /// Sets the model identifier.
    pub fn with_model(mut self, model: impl AsRef<str>) -> CoreResult<Self> {
        self.model = Some(validate_label(model.as_ref(), "model")?);
        Ok(self)
    }

    /// API router, when known.
    pub fn router(&self) -> Option<&str> {
        self.router.as_deref()
    }

    /// Real provider, when known.
    pub fn provider(&self) -> Option<&str> {
        self.provider.as_deref()
    }

    /// Model identifier, when known.
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// `true` when no part of the context is known.
    pub fn is_unknown(&self) -> bool {
        self.router.is_none() && self.provider.is_none() && self.model.is_none()
    }
}

/// How reliable a recorded attribution is.
///
/// The order matters: a higher confidence may enrich a lower one, never the
/// other way round. `Reported` comes from an integration that observed the work
/// as it happened; `Declared` comes from a user statement; `Observed` is a
/// filesystem observation with no identity; `Unknown` is no attribution at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AttributionConfidence {
    /// An integration reported the work while it happened.
    Reported,
    /// The user or a command line stated the identity explicitly.
    Declared,
    /// The change was observed without any identity.
    Observed,
    /// No attribution is recorded.
    Unknown,
}

impl AttributionConfidence {
    /// Stable storage spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reported => "reported",
            Self::Declared => "declared",
            Self::Observed => "observed",
            Self::Unknown => "unknown",
        }
    }

    /// Parses the storage spelling.
    pub fn parse(value: &str) -> CoreResult<Self> {
        match value {
            "reported" => Ok(Self::Reported),
            "declared" => Ok(Self::Declared),
            "observed" => Ok(Self::Observed),
            "unknown" => Ok(Self::Unknown),
            other => Err(CoreError::invalid_input(format!(
                "unknown attribution confidence: {other}"
            ))),
        }
    }

    /// Numeric rank used to decide whether an attribution may replace another.
    pub const fn rank(self) -> u8 {
        match self {
            Self::Reported => 3,
            Self::Declared => 2,
            Self::Observed => 1,
            Self::Unknown => 0,
        }
    }
}

impl fmt::Display for AttributionConfidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Where an attribution came from and how much it can be trusted.
///
/// `source` is a stable identifier of the reporting path, for example
/// `opencode.plugin` or `watcher.observation`. It is shown to the user so a
/// surprising attribution can be traced back to the mechanism that produced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribution {
    source: String,
    confidence: AttributionConfidence,
}

impl Attribution {
    /// Creates an attribution.
    pub fn new(source: impl AsRef<str>, confidence: AttributionConfidence) -> CoreResult<Self> {
        let source = source.as_ref().trim();
        if source.is_empty() {
            return Err(CoreError::invalid_input(
                "attribution source must not be empty",
            ));
        }
        if source.chars().count() > 96 {
            return Err(CoreError::invalid_input(
                "attribution source must be at most 96 characters",
            ));
        }
        let valid = source.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | ':')
        });
        if !valid {
            return Err(CoreError::invalid_input(format!(
                "invalid attribution source '{source}': use ASCII letters, digits, '-', '_', '.' or ':'"
            )));
        }
        Ok(Self {
            source: source.to_owned(),
            confidence,
        })
    }

    /// Reporting path identifier.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Reliability of the attribution.
    pub fn confidence(&self) -> AttributionConfidence {
        self.confidence
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_identities_are_validated_and_keep_their_role() {
        let agent = AgentIdentity::new(" rust-engineer ", AgentKind::Subagent)
            .expect("valid")
            .with_parent("orchestrator")
            .expect("valid parent");
        assert_eq!(agent.name(), "rust-engineer");
        assert_eq!(agent.kind(), AgentKind::Subagent);
        assert_eq!(agent.parent(), Some("orchestrator"));

        assert!(AgentIdentity::new("   ", AgentKind::Main).is_err());
        assert!(AgentIdentity::new("bad\nname", AgentKind::Main).is_err());
        assert!(AgentIdentity::new("a", AgentKind::Main)
            .unwrap()
            .with_parent("a")
            .is_err());
    }

    #[test]
    fn agent_kinds_round_trip() {
        for kind in [
            AgentKind::Orchestrator,
            AgentKind::Main,
            AgentKind::Subagent,
            AgentKind::Unknown,
        ] {
            assert_eq!(AgentKind::parse(kind.as_str()).unwrap(), kind);
        }
        assert!(AgentKind::parse("boss").is_err());
    }

    #[test]
    fn a_router_provider_and_model_stay_separate() {
        let context = ModelContext::unknown()
            .with_router("jackal")
            .expect("router")
            .with_provider("deepseek")
            .expect("provider")
            .with_model("deepseek-v4.1")
            .expect("model");

        // The router is never promoted to provider or model.
        assert_eq!(context.router(), Some("jackal"));
        assert_eq!(context.provider(), Some("deepseek"));
        assert_eq!(context.model(), Some("deepseek-v4.1"));
        assert!(!context.is_unknown());
        assert!(ModelContext::unknown().is_unknown());
    }

    #[test]
    fn attribution_confidence_is_ordered() {
        assert!(AttributionConfidence::Reported.rank() > AttributionConfidence::Declared.rank());
        assert!(AttributionConfidence::Declared.rank() > AttributionConfidence::Observed.rank());
        assert!(AttributionConfidence::Observed.rank() > AttributionConfidence::Unknown.rank());
        for confidence in [
            AttributionConfidence::Reported,
            AttributionConfidence::Declared,
            AttributionConfidence::Observed,
            AttributionConfidence::Unknown,
        ] {
            assert_eq!(
                AttributionConfidence::parse(confidence.as_str()).unwrap(),
                confidence
            );
        }
    }

    #[test]
    fn attribution_sources_are_validated() {
        let attribution =
            Attribution::new("opencode.plugin", AttributionConfidence::Reported).expect("valid");
        assert_eq!(attribution.source(), "opencode.plugin");
        assert_eq!(attribution.confidence(), AttributionConfidence::Reported);

        assert!(Attribution::new("", AttributionConfidence::Reported).is_err());
        assert!(Attribution::new("with space", AttributionConfidence::Reported).is_err());
    }
}
