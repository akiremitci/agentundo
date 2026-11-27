// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: AI provider abstraction: trait, registry, errors, and common DTOs

//! AI provider abstraction layer.
//!
//! This module defines the contract between AgentUndo and AI providers (Ollama,
//! local models, verified free APIs). It is deliberately minimal and contains no
//! provider-specific logic. Concrete providers are registered at runtime through
//! [`ProviderRegistry`].
//!
//! Design goals:
//! - Provider-agnostic: the core only knows [`AiProvider`] trait objects.
//! - Cancellation-first: every async operation accepts a [`CancellationToken`].
//! - Privacy-aware: [`ProviderCapabilities::is_local`] signals local-only
//!   execution; callers must treat it as a hint, not a guarantee (P3-7B verifies).
//! - Observability: token usage separates *measured* (provider-reported) from
//!   *estimated* (client-side) so quotas can be enforced conservatively.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

/// Stable identifier for a provider kind.
///
/// Unlike a static string, this type owns its value so dynamically configured
/// providers (user-added Ollama endpoints, free API keys) can have unique IDs
/// like "ollama:http://localhost:11434" or "openrouter-free:my-key".
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProviderId(String);

impl ProviderId {
    /// Creates a new provider ID. The string must not be empty.
    pub fn new(id: impl Into<String>) -> Result<Self, ProviderIdError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(ProviderIdError::Empty);
        }
        Ok(Self(id))
    }

    /// Returns the underlying string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl AsRef<str> for ProviderId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Errors that can occur when constructing a [`ProviderId`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProviderIdError {
    #[error("provider id cannot be empty")]
    Empty,
}

/// Information about a model offered by a provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    /// Provider-specific model identifier (e.g., "llama3.1:8b").
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Model size in bytes, if known.
    pub size_bytes: Option<u64>,
    /// Context window in tokens.
    pub context_window: usize,
    /// Whether the model supports tool/function calling.
    pub supports_tools: bool,
    /// Whether the model is free to use (no payment required).
    pub is_free: bool,
    /// Whether the "free" status has been verified by AgentUndo maintainers.
    ///
    /// Only models with `verified_free = true` may be used. Unverified models
    /// are treated as unavailable. This prevents accidental fallback to paid tiers.
    pub verified_free: bool,
}

/// Capabilities and constraints of a provider.
///
/// This structure is a *contract*: callers must not assume `is_local` alone
/// guarantees privacy. P3-7B (Ollama) will verify that the configured endpoint
/// resolves to a local address and document the limitation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    /// Whether the provider supports streaming responses.
    pub supports_streaming: bool,
    /// Whether the provider supports JSON mode / structured output.
    pub supports_json_mode: bool,
    /// Maximum context window in tokens.
    pub max_context_tokens: usize,
    /// Maximum output tokens per request.
    pub max_output_tokens: usize,
    /// Hint: provider runs locally (data does not leave the machine).
    ///
    /// **Not a guarantee.** Callers must verify the endpoint (P3-7B). This flag
    /// exists so the UI can surface a "local" badge; the backend treats it as
    /// advisory only.
    pub is_local: bool,
    /// Whether the provider requires an API key.
    pub requires_api_key: bool,
    /// Whether the provider only offers a free tier (no paid plans).
    pub free_tier_only: bool,
}

impl Default for ProviderCapabilities {
    fn default() -> Self {
        Self {
            supports_streaming: false,
            supports_json_mode: false,
            max_context_tokens: 4096,
            max_output_tokens: 1024,
            is_local: false,
            requires_api_key: false,
            free_tier_only: false,
        }
    }
}

/// A single chat message in a completion request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Role of the message author.
    pub role: ChatRole,
    /// Text content of the message.
    pub content: String,
}

impl ChatMessage {
    /// Creates a new chat message.
    pub fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

/// Role of a chat message author.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

/// Request sent to a provider for a completion.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompletionRequest {
    /// Model identifier (must be one of [`ModelInfo::id`] from the provider).
    pub model: String,
    /// Conversation history.
    pub messages: Vec<ChatMessage>,
    /// Sampling temperature (0.0 = deterministic).
    pub temperature: Option<f32>,
    /// Maximum tokens to generate.
    pub max_tokens: Option<usize>,
    /// Request JSON-mode / structured output.
    pub json_mode: bool,
    /// Request streaming response.
    pub stream: bool,
}

impl CompletionRequest {
    /// Creates a new request with required fields only.
    pub fn new(model: impl Into<String>, messages: Vec<ChatMessage>) -> Self {
        Self {
            model: model.into(),
            messages,
            temperature: None,
            max_tokens: None,
            json_mode: false,
            stream: false,
        }
    }
}

/// Token usage reported by a provider or estimated locally.
///
/// The distinction between *measured* (provider-reported) and *estimated*
/// (client-side) is critical for quota enforcement: we always account the
/// higher of the two, and unknown values are represented as `None` (not zero)
/// so that "unknown" is never treated as "free".
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Tokens in the prompt (measured by provider).
    pub prompt_tokens_measured: Option<usize>,
    /// Tokens in the completion (measured by provider).
    pub completion_tokens_measured: Option<usize>,
    /// Total tokens (measured by provider).
    pub total_tokens_measured: Option<usize>,
    /// Estimated prompt tokens (client-side, e.g., tiktoken).
    pub prompt_tokens_estimated: Option<usize>,
    /// Estimated completion tokens (client-side).
    pub completion_tokens_estimated: Option<usize>,
    /// Estimated total tokens (client-side).
    pub total_tokens_estimated: Option<usize>,
}

impl TokenUsage {
    /// Returns the conservative (max) total tokens for quota accounting.
    ///
    /// Prefers measured values; falls back to estimates; treats `None` as
    /// "unknown" and returns `None` if both are unknown.
    pub fn conservative_total(&self) -> Option<usize> {
        match (self.total_tokens_measured, self.total_tokens_estimated) {
            (Some(m), Some(e)) => Some(m.max(e)),
            (Some(m), None) => Some(m),
            (None, Some(e)) => Some(e),
            (None, None) => None,
        }
    }

    /// Returns the conservative prompt tokens.
    pub fn conservative_prompt(&self) -> Option<usize> {
        match (self.prompt_tokens_measured, self.prompt_tokens_estimated) {
            (Some(m), Some(e)) => Some(m.max(e)),
            (Some(m), None) => Some(m),
            (None, Some(e)) => Some(e),
            (None, None) => None,
        }
    }

    /// Returns the conservative completion tokens.
    pub fn conservative_completion(&self) -> Option<usize> {
        match (
            self.completion_tokens_measured,
            self.completion_tokens_estimated,
        ) {
            (Some(m), Some(e)) => Some(m.max(e)),
            (Some(m), None) => Some(m),
            (None, Some(e)) => Some(e),
            (None, None) => None,
        }
    }
}

/// Response from a provider completion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionResponse {
    /// Generated text content.
    pub content: String,
    /// Token usage (measured and/or estimated).
    pub usage: TokenUsage,
    /// Model that generated the response.
    pub model: String,
    /// Why the generation stopped.
    pub finish_reason: FinishReason,
}

/// Reason a completion finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Stop,
    Length,
    ContentFilter,
    ToolCalls,
    Cancelled,
    Other,
}

/// Errors returned by providers or the registry.
#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("provider not found: {0}")]
    NotFound(ProviderId),
    #[error("model not available: {0}")]
    ModelNotAvailable(String),
    #[error("authentication failed: {0}")]
    AuthFailed(String),
    #[error("rate limited: retry after {retry_after_secs}s")]
    RateLimited { retry_after_secs: u64 },
    #[error("quota exceeded: {0}")]
    QuotaExceeded(String),
    #[error("user consent required: {0}")]
    ConsentRequired(String),
    #[error("operation cancelled")]
    Cancelled,
    #[error("provider error: {0}")]
    Other(String),
}

/// The core trait that all AI providers must implement.
///
/// Implementations must be thread-safe (`Send + Sync`) and cancellation-aware.
/// The `CancellationToken` is a `tokio_util::sync::CancellationToken` which
/// supports multiple concurrent waiters, persistent cancellation state, and
/// idempotent cancellation.
#[async_trait]
pub trait AiProvider: Send + Sync {
    /// Unique provider identifier.
    fn id(&self) -> ProviderId;

    /// Human-readable provider name.
    fn name(&self) -> &str;

    /// Default model identifier for this provider.
    fn default_model(&self) -> &str;

    /// Capabilities and constraints.
    fn capabilities(&self) -> ProviderCapabilities;

    /// Performs a completion request.
    ///
    /// The implementation must respect the cancellation token: if the token is
    /// cancelled before or during the request, it should return
    /// `ProviderError::Cancelled` promptly. The token supports multiple waiters
    /// and remains cancelled forever (idempotent).
    async fn complete(
        &self,
        request: CompletionRequest,
        cancellation: CancellationToken,
    ) -> Result<CompletionResponse, ProviderError>;

    /// Lists available models.
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError>;

    /// Estimates token count for a text (client-side, e.g., tiktoken).
    ///
    /// Used for quota pre-flight checks. Returns 0 if estimation is not
    /// supported.
    fn estimate_tokens(&self, text: &str) -> usize;
}

/// Registry of available AI providers.
///
/// Providers are registered at application startup and can be added/removed
/// dynamically (e.g., user configures a new Ollama endpoint). The registry
/// enforces:
/// - Unique IDs: registering a second provider with the same ID returns an
///   error (use `replace` if intentional).
/// - Deterministic listing: `list()` returns providers in registration order.
pub struct ProviderRegistry {
    providers: HashMap<ProviderId, Arc<dyn AiProvider>>,
    order: Vec<ProviderId>,
}

impl ProviderRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self {
            providers: HashMap::new(),
            order: Vec::new(),
        }
    }

    /// Registers a provider.
    ///
    /// Returns an error if a provider with the same ID already exists.
    /// Use `replace` to overwrite intentionally.
    pub fn register(&mut self, provider: Arc<dyn AiProvider>) -> Result<(), ProviderRegistryError> {
        let id = provider.id();
        if self.providers.contains_key(&id) {
            return Err(ProviderRegistryError::DuplicateId(id));
        }
        self.order.push(id.clone());
        self.providers.insert(id, provider);
        Ok(())
    }

    /// Replaces an existing provider with the same ID, or registers if new.
    pub fn replace(&mut self, provider: Arc<dyn AiProvider>) {
        let id = provider.id();
        if !self.providers.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.providers.insert(id, provider);
    }

    /// Removes a provider by ID.
    pub fn remove(&mut self, id: &ProviderId) -> bool {
        if self.providers.remove(id).is_some() {
            self.order.retain(|i| i != id);
            true
        } else {
            false
        }
    }

    /// Gets a provider by ID.
    pub fn get(&self, id: &ProviderId) -> Option<Arc<dyn AiProvider>> {
        self.providers.get(id).cloned()
    }

    /// Lists all registered provider IDs in registration order.
    pub fn list(&self) -> Vec<ProviderId> {
        self.order.clone()
    }

    /// Returns the number of registered providers.
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    /// Returns true if no providers are registered.
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }
}

impl fmt::Debug for ProviderRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderRegistry")
            .field("count", &self.providers.len())
            .field("ids", &self.order)
            .finish()
    }
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Errors from [`ProviderRegistry`] operations.
#[derive(Debug, Error)]
pub enum ProviderRegistryError {
    #[error("provider with id {0} already registered")]
    DuplicateId(ProviderId),
}

/// Ollama HTTP API provider implementation.
pub mod ollama;

/// OpenAI-compatible and OpenRouter chat completion provider.
pub mod openai;
pub use openai::{OpenAiCompatibleProvider, OpenAiKind, DEFAULT_REQUEST_TIMEOUT};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    // Minimal test provider for registry tests - manually implements AiProvider
    // without async_trait macro to avoid stack overflow in tests
    struct TestProvider {
        id: ProviderId,
        name: &'static str,
        model: &'static str,
    }

    impl TestProvider {
        fn new(id: &str) -> Self {
            Self {
                id: ProviderId::new(id).unwrap(),
                name: "Test Provider",
                model: "test-model",
            }
        }
    }

    #[async_trait]
    impl AiProvider for TestProvider {
        fn id(&self) -> ProviderId {
            self.id.clone()
        }

        fn name(&self) -> &str {
            self.name
        }

        fn default_model(&self) -> &str {
            self.model
        }

        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities::default()
        }

        async fn complete(
            &self,
            _request: CompletionRequest,
            _cancellation: CancellationToken,
        ) -> Result<CompletionResponse, ProviderError> {
            Ok(CompletionResponse {
                content: "test".into(),
                usage: TokenUsage::default(),
                model: self.model.into(),
                finish_reason: FinishReason::Stop,
            })
        }

        async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
            Ok(vec![])
        }

        fn estimate_tokens(&self, _text: &str) -> usize {
            0
        }
    }

    #[test]
    fn provider_id_new_valid() {
        let id = ProviderId::new("ollama:local").unwrap();
        assert_eq!(id.as_str(), "ollama:local");
    }

    #[test]
    fn provider_id_new_empty_fails() {
        assert_eq!(ProviderId::new(""), Err(ProviderIdError::Empty));
        assert_eq!(ProviderId::new("   "), Err(ProviderIdError::Empty));
    }

    #[test]
    fn provider_registry_register_and_get() {
        let mut registry = ProviderRegistry::new();
        let provider = Arc::new(TestProvider::new("test:1"));
        registry.register(provider.clone()).unwrap();

        let got = registry.get(&ProviderId::new("test:1").unwrap()).unwrap();
        assert_eq!(got.id().as_str(), "test:1");
        assert_eq!(got.name(), "Test Provider");
    }

    #[test]
    fn provider_registry_duplicate_id_fails() {
        let mut registry = ProviderRegistry::new();
        registry
            .register(Arc::new(TestProvider::new("test:1")))
            .unwrap();
        let err = registry.register(Arc::new(TestProvider::new("test:1")));
        assert!(err.is_err());
        match err {
            Err(ProviderRegistryError::DuplicateId(e)) => assert_eq!(e.as_str(), "test:1"),
            _ => panic!("expected DuplicateId"),
        }
    }

    #[test]
    fn provider_registry_replace() {
        let mut registry = ProviderRegistry::new();
        registry
            .register(Arc::new(TestProvider::new("test:1")))
            .unwrap();
        registry.replace(Arc::new(TestProvider::new("test:1")));
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn provider_registry_remove() {
        let mut registry = ProviderRegistry::new();
        let id = ProviderId::new("test:1").unwrap();
        registry
            .register(Arc::new(TestProvider::new("test:1")))
            .unwrap();
        assert!(registry.remove(&id));
        assert!(!registry.remove(&id));
        assert!(registry.get(&id).is_none());
    }

    #[test]
    fn provider_registry_list_order() {
        let mut registry = ProviderRegistry::new();
        registry.register(Arc::new(TestProvider::new("a"))).unwrap();
        registry.register(Arc::new(TestProvider::new("b"))).unwrap();
        registry.register(Arc::new(TestProvider::new("c"))).unwrap();
        let list = registry.list();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].as_str(), "a");
        assert_eq!(list[1].as_str(), "b");
        assert_eq!(list[2].as_str(), "c");
    }

    #[test]
    fn token_usage_conservative_total_measured_preferred() {
        let usage = TokenUsage {
            total_tokens_measured: Some(100),
            total_tokens_estimated: Some(150),
            ..Default::default()
        };
        assert_eq!(usage.conservative_total(), Some(150));
    }

    #[test]
    fn token_usage_conservative_total_measured_only() {
        let usage = TokenUsage {
            total_tokens_measured: Some(100),
            ..Default::default()
        };
        assert_eq!(usage.conservative_total(), Some(100));
    }

    #[test]
    fn token_usage_conservative_total_estimated_only() {
        let usage = TokenUsage {
            total_tokens_estimated: Some(150),
            ..Default::default()
        };
        assert_eq!(usage.conservative_total(), Some(150));
    }

    #[test]
    fn token_usage_conservative_total_none() {
        let usage = TokenUsage::default();
        assert_eq!(usage.conservative_total(), None);
    }

    #[tokio::test]
    async fn cancellation_token_multiple_waiters() {
        let token = CancellationToken::new();
        let token2 = token.clone();
        let token3 = token.clone();

        let wait1 = token.cancelled();
        let wait2 = token2.cancelled();
        let wait3 = token3.cancelled();

        assert!(!token.is_cancelled());

        token.cancel();

        wait1.await;
        wait2.await;
        wait3.await;

        assert!(token.is_cancelled());
    }

    #[tokio::test]
    async fn cancellation_token_idempotent() {
        let token = CancellationToken::new();
        token.cancel();
        token.cancel();
        assert!(token.is_cancelled());
    }

    #[tokio::test]
    async fn cancellation_token_new_waiters_after_cancel() {
        let token = CancellationToken::new();
        token.cancel();

        let wait = token.cancelled();
        wait.await;
        assert!(token.is_cancelled());
    }

    #[tokio::test]
    async fn cancellation_token_clone_shares_state() {
        let token = CancellationToken::new();
        let token2 = token.clone();

        assert!(!token.is_cancelled());
        assert!(!token2.is_cancelled());

        token.cancel();

        assert!(token.is_cancelled());
        assert!(token2.is_cancelled());
    }
}
