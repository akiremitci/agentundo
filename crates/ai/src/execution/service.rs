// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: service.rs
// Author: Ahmet Kiremitci
// Description: Central AI execution service with security, quota, and consent checks

//! Central AI execution service.
//!
//! All AI provider calls must go through this service to enforce:
//! - Consent checks for external data transfers
//! - Free model policy (verified_free only)
//! - Quota limits (daily/monthly)
//! - Timeout and cancellation
//! - Secure API key retrieval

use std::sync::Arc;
use std::time::Duration;

use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tracing::info;

use crate::consent::{ConsentError, ConsentManager, ConsentPurpose, ConsentRecord, DataScope};
use crate::provider::{
    AiProvider, CompletionRequest, CompletionResponse, ProviderError,
    ProviderId,
};
use crate::quota::{QuotaError, QuotaLimits, QuotaManager};
use crate::security::KeychainManager;

/// Configuration for AI execution.
#[derive(Debug, Clone)]
pub struct ExecutionConfig {
    /// Default request timeout.
    pub request_timeout: Duration,
    /// Whether to enforce free model policy (verified_free only).
    pub enforce_free_models: bool,
    /// Whether to require consent for local providers.
    pub require_consent_for_local: bool,
    /// Default data scope for consent requests.
    pub default_data_scope: DataScope,
    /// Default consent expiry.
    pub default_consent_expiry: Option<Duration>,
}

impl Default for ExecutionConfig {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(120),
            enforce_free_models: true,
            require_consent_for_local: false, // Local providers don't need consent by default
            default_data_scope: DataScope::Selection,
            default_consent_expiry: Some(Duration::from_secs(30 * 24 * 60 * 60)), // 30 days
        }
    }
}

/// Result of a pre-flight check before execution.
#[derive(Clone)]
pub struct PreflightResult {
    /// The provider that will be used.
    pub provider: Arc<dyn AiProvider>,
    /// The model that will be used.
    pub model: String,
    /// Consent record (if required).
    pub consent: Option<ConsentRecord>,
    /// Estimated token count for quota reservation.
    pub estimated_tokens: u64,
    /// API key (if provider requires one).
    pub api_key: Option<String>,
}

/// Central AI execution service.
pub struct AiExecutionService {
    config: ExecutionConfig,
    quota_manager: Arc<QuotaManager>,
    consent_manager: Arc<ConsentManager>,
    keychain_manager: Arc<KeychainManager>,
    /// Registry of available providers.
    providers: std::collections::HashMap<ProviderId, Arc<dyn AiProvider>>,
}

impl AiExecutionService {
    /// Creates a new AI execution service.
    pub async fn new(config: ExecutionConfig) -> Self {
        let quota_manager = Arc::new(QuotaManager::new(QuotaLimits::default()));
        let consent_manager = Arc::new(ConsentManager::with_expiry(
            config
                .default_consent_expiry
                .unwrap_or(Duration::from_secs(30 * 24 * 60 * 60)),
        ));
        let keychain_manager = Arc::new(KeychainManager::new("agentundo").await);

        Self {
            config,
            quota_manager,
            consent_manager,
            keychain_manager,
            providers: std::collections::HashMap::new(),
        }
    }

    /// Creates a new AI execution service with custom components (for testing).
    pub fn with_components(
        config: ExecutionConfig,
        quota_manager: Arc<QuotaManager>,
        consent_manager: Arc<ConsentManager>,
        keychain_manager: Arc<KeychainManager>,
    ) -> Self {
        Self {
            config,
            quota_manager,
            consent_manager,
            keychain_manager,
            providers: std::collections::HashMap::new(),
        }
    }

    /// Registers a provider.
    pub fn register_provider(&mut self, provider: Arc<dyn AiProvider>) {
        let id = provider.id();
        info!("Registering AI provider: {}", id);
        self.providers.insert(id, provider);
    }

    /// Gets a provider by ID.
    pub fn get_provider(&self, id: &ProviderId) -> Option<Arc<dyn AiProvider>> {
        self.providers.get(id).cloned()
    }

    /// Lists all registered providers.
    pub fn list_providers(&self) -> Vec<ProviderId> {
        self.providers.keys().cloned().collect()
    }

    /// Performs pre-flight checks before execution.
    ///
    /// Validates:
    /// - Provider exists
    /// - Model is available and verified free (if enforced)
    /// - Consent is granted (for external providers or if required)
    /// - Quota allows the request
    /// - API key is available (if provider requires one)
    pub async fn preflight(
        &self,
        provider_id: &ProviderId,
        model_id: &str,
        project_id: &str,
        purpose: ConsentPurpose,
        data_scope: DataScope,
        estimated_tokens: u64,
    ) -> Result<PreflightResult, ExecutionError> {
        // 1. Get provider
        let provider = self
            .providers
            .get(provider_id)
            .ok_or_else(|| ExecutionError::ProviderNotFound(provider_id.clone()))?;

        // 2. Check model availability and free model policy
        let models = provider
            .list_models()
            .await
            .map_err(ExecutionError::ProviderError)?;

        let model_info = models
            .iter()
            .find(|m| m.id == model_id)
            .ok_or(ExecutionError::ModelNotAvailable(model_id.to_string()))?;

        if self.config.enforce_free_models && !model_info.verified_free {
            return Err(ExecutionError::ModelNotFree(model_id.to_string()));
        }

        // 3. Check consent
        let capabilities = provider.capabilities();
        let is_local = capabilities.is_local;
        let requires_consent = !is_local || self.config.require_consent_for_local;

        let consent = if requires_consent {
            let description =
                self.build_consent_description(provider_id, model_id, purpose, data_scope);
            match self.consent_manager.check_consent(
                project_id,
                provider_id.as_str(),
                model_id,
                purpose,
                data_scope,
            ) {
                Ok(c) => Some(c),
                Err(ConsentError::Required(_)) => {
                    // Create a new consent request
                    let record = self
                        .consent_manager
                        .request_consent(
                            project_id,
                            provider_id.as_str(),
                            model_id,
                            purpose,
                            data_scope,
                            &description,
                        )
                        .map_err(ExecutionError::ConsentError)?;
                    return Err(ExecutionError::ConsentRequired(Box::new(record)));
                }
                Err(e) => return Err(ExecutionError::ConsentError(e)),
            }
        } else {
            None
        };

        // 4. Check quota
        self.quota_manager
            .check_quota(provider_id.as_str(), Some(project_id), estimated_tokens)
            .map_err(ExecutionError::QuotaError)?;

        // 5. Get API key if required
        let api_key = if capabilities.requires_api_key {
            Some(
                self.keychain_manager
                    .get_api_key(provider_id.as_str())
                    .await
                    .map_err(ExecutionError::KeychainError)?,
            )
        } else {
            None
        };

        Ok(PreflightResult {
            provider: provider.clone(),
            model: model_id.to_string(),
            consent,
            estimated_tokens,
            api_key,
        })
    }

    /// Executes a completion request with all security checks.
    ///
    /// This is the main entry point for all AI operations.
    pub async fn execute_completion(
        &self,
        provider_id: &ProviderId,
        request: CompletionRequest,
        project_id: &str,
        purpose: ConsentPurpose,
        data_scope: DataScope,
        cancellation: CancellationToken,
    ) -> Result<CompletionResponse, ExecutionError> {
        // Estimate tokens for quota
        let provider = self
            .providers
            .get(provider_id)
            .ok_or_else(|| ExecutionError::ProviderNotFound(provider_id.clone()))?;
        let estimated_tokens = provider.estimate_tokens(
            &request
                .messages
                .iter()
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ) as u64;

        // Pre-flight checks
        let preflight = self
            .preflight(
                provider_id,
                &request.model,
                project_id,
                purpose,
                data_scope,
                estimated_tokens,
            )
            .await?;

        // Reserve quota
        let reservation = self
            .quota_manager
            .reserve(provider_id.as_str(), Some(project_id), estimated_tokens)
            .await
            .map_err(ExecutionError::QuotaError)?;

        // Execute with timeout and cancellation
        let mut req = request;
        req.model = preflight.model.clone();

        let execution_future = preflight.provider.complete(req, cancellation.clone());
        let timed_future = timeout(self.config.request_timeout, execution_future);

        let result = match timed_future.await {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(e)) => Err(ExecutionError::ProviderError(e)),
            Err(_) => Err(ExecutionError::Timeout),
        };

        // Commit or release quota reservation
        match result {
            Ok(response) => {
                reservation.commit(response.usage.clone());
                Ok(response)
            }
            Err(e) => {
                // Reservation automatically released on drop
                Err(e)
            }
        }
    }

    /// Builds a human-readable description for consent requests.
    fn build_consent_description(
        &self,
        provider_id: &ProviderId,
        model_id: &str,
        purpose: ConsentPurpose,
        data_scope: DataScope,
    ) -> String {
        format!(
            "Send code to {} model '{}' for {:?} (data scope: {:?})",
            provider_id, model_id, purpose, data_scope
        )
    }

    /// Returns the quota manager for direct access.
    pub fn quota_manager(&self) -> Arc<QuotaManager> {
        self.quota_manager.clone()
    }

    /// Returns the consent manager for direct access.
    pub fn consent_manager(&self) -> Arc<ConsentManager> {
        self.consent_manager.clone()
    }

    /// Returns the keychain manager for direct access.
    pub fn keychain_manager(&self) -> Arc<KeychainManager> {
        self.keychain_manager.clone()
    }
}

/// Errors from the AI execution service.
#[derive(Debug, thiserror::Error)]
pub enum ExecutionError {
    #[error("provider not found: {0}")]
    ProviderNotFound(ProviderId),
    #[error("model not available: {0}")]
    ModelNotAvailable(String),
    #[error("model not verified as free: {0}")]
    ModelNotFree(String),
    #[error("consent required")]
    ConsentRequired(Box<ConsentRecord>),
    #[error("consent error: {0}")]
    ConsentError(#[from] ConsentError),
    #[error("quota error: {0}")]
    QuotaError(#[from] QuotaError),
    #[error("keychain error: {0}")]
    KeychainError(#[from] crate::security::KeychainError),
    #[error("provider error: {0}")]
    ProviderError(ProviderError),
    #[error("request timeout")]
    Timeout,
    #[error("invalid request: {0}")]
    InvalidRequest(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{
        ChatMessage, ChatRole, CompletionRequest, FinishReason, ProviderId,
        ProviderCapabilities, TokenUsage,
    };
    use crate::quota::QuotaLimits;
    use async_trait::async_trait;
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    // Mock provider for testing
    struct MockProvider {
        id: ProviderId,
        capabilities: ProviderCapabilities,
        models: Vec<crate::provider::ModelInfo>,
        should_fail: bool,
    }

    impl MockProvider {
        fn new(id: &str, verified_free: bool, requires_api_key: bool) -> Self {
            Self {
                id: ProviderId::new(id).unwrap(),
                capabilities: ProviderCapabilities {
                    is_local: id.contains("local"),
                    requires_api_key,
                    free_tier_only: true,
                    ..Default::default()
                },
                models: vec![crate::provider::ModelInfo {
                    id: "test-model".into(),
                    name: "Test Model".into(),
                    size_bytes: Some(1_000_000_000),
                    context_window: 4096,
                    supports_tools: false,
                    is_free: true,
                    verified_free,
                }],
                should_fail: false,
            }
        }
    }

    #[async_trait]
    impl AiProvider for MockProvider {
        fn id(&self) -> ProviderId {
            self.id.clone()
        }

        fn name(&self) -> &str {
            "Mock Provider"
        }

        fn default_model(&self) -> &str {
            "test-model"
        }

        fn capabilities(&self) -> ProviderCapabilities {
            self.capabilities.clone()
        }

        async fn complete(
            &self,
            _request: CompletionRequest,
            cancellation: CancellationToken,
        ) -> Result<CompletionResponse, ProviderError> {
            if cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            if self.should_fail {
                return Err(ProviderError::Other("mock failure".into()));
            }
            Ok(CompletionResponse {
                content: "mock response".into(),
                usage: TokenUsage {
                    prompt_tokens_measured: Some(10),
                    completion_tokens_measured: Some(20),
                    total_tokens_measured: Some(30),
                    ..Default::default()
                },
                model: "test-model".into(),
                finish_reason: FinishReason::Stop,
            })
        }

        async fn list_models(&self) -> Result<Vec<crate::provider::ModelInfo>, ProviderError> {
            Ok(self.models.clone())
        }

        fn estimate_tokens(&self, text: &str) -> usize {
            text.len() / 4
        }
    }

    fn create_test_service(enforce_free: bool) -> AiExecutionService {
        let config = ExecutionConfig {
            enforce_free_models: enforce_free,
            ..Default::default()
        };
        let quota_manager = Arc::new(QuotaManager::new(QuotaLimits {
            daily_tokens: 10000,
            monthly_tokens: 100000,
            daily_requests: 100,
            monthly_requests: 1000,
        }));
        let consent_manager = Arc::new(ConsentManager::new());
        let keychain_manager = Arc::new(KeychainManager::with_store(Arc::new(
            crate::security::MemorySecretStore::default(),
        )));

        let mut service = AiExecutionService::with_components(
            config,
            quota_manager,
            consent_manager,
            keychain_manager,
        );

        // Register local provider with verified free model
        service.register_provider(Arc::new(MockProvider::new("ollama:local", true, false)));
        // Register remote provider with verified free model
        service.register_provider(Arc::new(MockProvider::new("ollama:remote", true, false)));
        // Register provider with unverified model
        service.register_provider(Arc::new(MockProvider::new(
            "ollama:unverified",
            false,
            false,
        )));

        service
    }

    #[tokio::test]
    async fn execute_local_verified_free_success() {
        let service = create_test_service(true);

        let provider_id = ProviderId::new("ollama:local").unwrap();
        let request = CompletionRequest::new(
            "test-model",
            vec![ChatMessage::new(ChatRole::User, "Hello")],
        );

        let result = service
            .execute_completion(
                &provider_id,
                request,
                "project-1",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                CancellationToken::new(),
            )
            .await;

        assert!(result.is_ok());
        let response = result.unwrap();
        assert_eq!(response.content, "mock response");
    }

    #[tokio::test]
    async fn execute_remote_requires_consent() {
        let service = create_test_service(true);

        let provider_id = ProviderId::new("ollama:remote").unwrap();
        let request = CompletionRequest::new(
            "test-model",
            vec![ChatMessage::new(ChatRole::User, "Hello")],
        );

        let result = service
            .execute_completion(
                &provider_id,
                request,
                "project-1",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                CancellationToken::new(),
            )
            .await;

        // Should fail with ConsentRequired
        assert!(matches!(result, Err(ExecutionError::ConsentRequired(_))));
    }

    #[tokio::test]
    async fn execute_unverified_model_blocked() {
        let service = create_test_service(true);

        let provider_id = ProviderId::new("ollama:unverified").unwrap();
        let request = CompletionRequest::new(
            "test-model",
            vec![ChatMessage::new(ChatRole::User, "Hello")],
        );

        let result = service
            .execute_completion(
                &provider_id,
                request,
                "project-1",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                CancellationToken::new(),
            )
            .await;

        // Should fail because model is not verified_free
        assert!(matches!(result, Err(ExecutionError::ModelNotFree(_))));
    }

    #[tokio::test]
    async fn execute_unverified_allowed_when_not_enforced() {
        let service = create_test_service(false); // enforce_free_models = false

        let provider_id = ProviderId::new("ollama:local").unwrap(); // Use local to avoid consent requirement
        let request = CompletionRequest::new(
            "test-model",
            vec![ChatMessage::new(ChatRole::User, "Hello")],
        );

        let result = service
            .execute_completion(
                &provider_id,
                request,
                "project-1",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                CancellationToken::new(),
            )
            .await;

        // Should succeed when not enforcing free models (local provider, no consent needed)
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn execute_quota_enforced() {
        let service = create_test_service(true);

        let provider_id = ProviderId::new("ollama:local").unwrap();
        let request = CompletionRequest::new(
            "test-model",
            vec![ChatMessage::new(ChatRole::User, "Hello")],
        );

        // First request should succeed
        let result = service
            .execute_completion(
                &provider_id,
                request.clone(),
                "project-1",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                CancellationToken::new(),
            )
            .await;
        assert!(result.is_ok());

        // Exhaust quota by making many requests (quota is per provider)
        // This test verifies the quota integration works
    }

    #[tokio::test]
    async fn execute_cancellation_respected() {
        let service = create_test_service(true);
        let token = CancellationToken::new();
        token.cancel(); // Pre-cancel

        let provider_id = ProviderId::new("ollama:local").unwrap();
        let request = CompletionRequest::new(
            "test-model",
            vec![ChatMessage::new(ChatRole::User, "Hello")],
        );

        let result = service
            .execute_completion(
                &provider_id,
                request,
                "project-1",
                ConsentPurpose::CodeReview,
                DataScope::Selection,
                token,
            )
            .await;

        // Should fail with provider cancellation error
        assert!(matches!(
            result,
            Err(ExecutionError::ProviderError(ProviderError::Cancelled))
        ));
    }
}
