// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: openai.rs
// Author: Ahmet Kiremitci
// Description: OpenAI-compatible and OpenRouter chat completion provider

//! Provider for endpoints that speak the OpenAI chat completion API.
//!
//! The same adapter serves a self-hosted OpenAI-compatible server and
//! OpenRouter; the only difference is the default endpoint the user configures
//! and the optional attribution headers. The API key is supplied by the caller
//! from the operating system keychain and kept only for the lifetime of the
//! client. It is never written to the database, an error message or a log.

use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::provider::{
    AiProvider, ChatRole, CompletionRequest, CompletionResponse, FinishReason, ModelInfo,
    ProviderCapabilities, ProviderError, ProviderId, TokenUsage,
};

/// Default timeout of one HTTP request.
/// Default timeout used by callers that do not override it.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

/// Maximum length of a provider error message kept for diagnostics.
const MAX_ERROR_DETAIL: usize = 300;

/// Which OpenAI-compatible dialect the endpoint speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenAiKind {
    /// A generic OpenAI-compatible server.
    Compatible,
    /// OpenRouter's hosted gateway.
    OpenRouter,
}

impl OpenAiKind {
    /// Parses the stored provider kind.
    pub fn from_stored(value: &str) -> Option<Self> {
        match value {
            "openai-compatible" => Some(Self::Compatible),
            "openrouter" => Some(Self::OpenRouter),
            _ => None,
        }
    }
}

/// OpenAI-compatible provider.
#[derive(Debug, Clone)]
pub struct OpenAiCompatibleProvider {
    client: Client,
    base_url: Url,
    kind: OpenAiKind,
    id: ProviderId,
    name: String,
    default_model: String,
    api_key: Option<String>,
    context_window: usize,
}

impl OpenAiCompatibleProvider {
    /// Creates a provider from a stored endpoint.
    ///
    /// `api_key` is `None` for a local server; the client then sends no
    /// authorization header.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kind: OpenAiKind,
        base_url: &str,
        provider_id: &str,
        name: &str,
        default_model: &str,
        api_key: Option<String>,
        context_window: usize,
        timeout: Duration,
    ) -> Result<Self, ProviderError> {
        let base_url = Url::parse(base_url)
            .map_err(|error| ProviderError::Other(format!("invalid provider URL: {error}")))?;
        if base_url.scheme() != "http" && base_url.scheme() != "https" {
            return Err(ProviderError::Other(
                "a provider URL must use http or https".to_string(),
            ));
        }
        let client = Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .map_err(|error| ProviderError::Other(format!("cannot create HTTP client: {error}")))?;
        Ok(Self {
            client,
            base_url,
            kind,
            id: ProviderId::new(provider_id)
                .map_err(|error| ProviderError::Other(error.to_string()))?,
            name: name.to_string(),
            default_model: default_model.to_string(),
            api_key,
            context_window: context_window.clamp(1024, 2_000_000),
        })
    }

    fn endpoint(&self, path: &str) -> Result<Url, ProviderError> {
        let base = self.base_url.as_str().trim_end_matches('/');
        Url::parse(&format!("{base}{path}"))
            .map_err(|error| ProviderError::Other(format!("invalid provider endpoint: {error}")))
    }

    fn request(&self, method: reqwest::Method, url: Url) -> reqwest::RequestBuilder {
        let mut builder = self.client.request(method, url);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        if self.kind == OpenAiKind::OpenRouter {
            builder = builder
                .header("HTTP-Referer", "https://agentundo.local")
                .header("X-Title", "AgentUndo");
        }
        builder
    }

    fn error_from_status(&self, status: reqwest::StatusCode, body: &str) -> ProviderError {
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            // The body of an authentication error can echo the request. It is
            // deliberately not propagated into a persisted error message.
            return ProviderError::AuthFailed(format!(
                "the provider rejected the API key (HTTP {})",
                status.as_u16()
            ));
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return ProviderError::RateLimited {
                retry_after_secs: 5,
            };
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            return ProviderError::ModelNotAvailable(self.default_model.clone());
        }
        let detail: String = body.chars().take(MAX_ERROR_DETAIL).collect();
        ProviderError::Other(format!("HTTP {}: {detail}", status.as_u16()))
    }
}

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<WireMessage<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<usize>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat>,
}

#[derive(Debug, Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Debug, Serialize)]
struct WireMessage<'a> {
    role: &'static str,
    content: &'a str,
}

fn wire_role(role: ChatRole) -> &'static str {
    match role {
        ChatRole::System => "system",
        ChatRole::User => "user",
        ChatRole::Assistant => "assistant",
        ChatRole::Tool => "tool",
    }
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<WireUsage>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    #[serde(default)]
    message: Option<WireResponseMessage>,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireResponseMessage {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireUsage {
    #[serde(default)]
    prompt_tokens: Option<usize>,
    #[serde(default)]
    completion_tokens: Option<usize>,
    #[serde(default)]
    total_tokens: Option<usize>,
}

fn finish_reason(value: Option<&str>) -> FinishReason {
    match value {
        Some("stop") => FinishReason::Stop,
        Some("length") => FinishReason::Length,
        Some("content_filter") => FinishReason::ContentFilter,
        Some("tool_calls") => FinishReason::ToolCalls,
        Some(_) => FinishReason::Other,
        None => FinishReason::Stop,
    }
}

#[async_trait::async_trait]
impl AiProvider for OpenAiCompatibleProvider {
    fn id(&self) -> ProviderId {
        self.id.clone()
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn default_model(&self) -> &str {
        &self.default_model
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_streaming: true,
            supports_json_mode: true,
            max_context_tokens: self.context_window,
            max_output_tokens: 8192,
            is_local: self.kind == OpenAiKind::Compatible
                && matches!(
                    self.base_url.host_str(),
                    Some("localhost") | Some("127.0.0.1") | Some("::1")
                ),
            requires_api_key: self.api_key.is_some(),
            free_tier_only: false,
        }
    }

    async fn complete(
        &self,
        request: CompletionRequest,
        cancellation: CancellationToken,
    ) -> Result<CompletionResponse, ProviderError> {
        if cancellation.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        let url = self.endpoint("/chat/completions")?;
        let body = ChatRequest {
            model: &request.model,
            messages: request
                .messages
                .iter()
                .map(|message| WireMessage {
                    role: wire_role(message.role),
                    content: &message.content,
                })
                .collect(),
            temperature: request.temperature,
            max_tokens: request.max_tokens,
            stream: false,
            response_format: request.json_mode.then_some(ResponseFormat {
                kind: "json_object",
            }),
        };
        let send = self.request(reqwest::Method::POST, url).json(&body).send();
        let response = tokio::select! {
            _ = cancellation.cancelled() => return Err(ProviderError::Cancelled),
            result = send => result.map_err(|error| ProviderError::Other(error.to_string()))?,
        };
        let status = response.status();
        let text = tokio::select! {
            _ = cancellation.cancelled() => return Err(ProviderError::Cancelled),
            result = response.text() => result.map_err(|error| ProviderError::Other(error.to_string()))?,
        };
        if !status.is_success() {
            return Err(self.error_from_status(status, &text));
        }
        let parsed: ChatResponse = serde_json::from_str(&text)
            .map_err(|error| ProviderError::Other(format!("invalid provider response: {error}")))?;
        let choice = parsed
            .choices
            .into_iter()
            .next()
            .ok_or_else(|| ProviderError::Other("provider returned no choice".to_string()))?;
        let content = choice
            .message
            .and_then(|message| message.content)
            .ok_or_else(|| ProviderError::Other("provider returned no content".to_string()))?;
        let usage = parsed.usage.unwrap_or(WireUsage {
            prompt_tokens: None,
            completion_tokens: None,
            total_tokens: None,
        });
        Ok(CompletionResponse {
            content,
            usage: TokenUsage {
                prompt_tokens_measured: usage.prompt_tokens,
                completion_tokens_measured: usage.completion_tokens,
                total_tokens_measured: usage.total_tokens,
                ..TokenUsage::default()
            },
            model: parsed.model.unwrap_or_else(|| request.model.clone()),
            finish_reason: finish_reason(choice.finish_reason.as_deref()),
        })
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let url = self.endpoint("/models")?;
        let response = self
            .request(reqwest::Method::GET, url)
            .send()
            .await
            .map_err(|error| ProviderError::Other(error.to_string()))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|error| ProviderError::Other(error.to_string()))?;
        if !status.is_success() {
            return Err(self.error_from_status(status, &text));
        }
        #[derive(Deserialize)]
        struct ModelsResponse {
            #[serde(default)]
            data: Vec<ModelEntry>,
        }
        #[derive(Deserialize)]
        struct ModelEntry {
            id: String,
        }
        let parsed: ModelsResponse = serde_json::from_str(&text)
            .map_err(|error| ProviderError::Other(format!("invalid model list: {error}")))?;
        Ok(parsed
            .data
            .into_iter()
            .map(|entry| {
                let name = entry.id.clone();
                ModelInfo {
                    id: entry.id,
                    name,
                    size_bytes: None,
                    context_window: self.context_window,
                    supports_tools: false,
                    is_free: false,
                    verified_free: false,
                }
            })
            .collect())
    }

    fn estimate_tokens(&self, text: &str) -> usize {
        text.chars().count().div_ceil(4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ChatMessage;

    fn provider(base_url: &str, key: Option<String>) -> OpenAiCompatibleProvider {
        OpenAiCompatibleProvider::new(
            OpenAiKind::Compatible,
            base_url,
            "openai:test",
            "Test endpoint",
            "test-model",
            key,
            8192,
            Duration::from_secs(5),
        )
        .expect("provider")
    }

    fn request() -> CompletionRequest {
        CompletionRequest {
            model: "test-model".to_string(),
            messages: vec![ChatMessage::new(ChatRole::User, "hello")],
            temperature: Some(0.0),
            max_tokens: Some(64),
            json_mode: true,
            stream: false,
        }
    }

    #[tokio::test]
    async fn a_successful_completion_maps_content_and_usage() {
        let mut server = mockito::Server::new_async().await;
        let mock = server
            .mock("POST", "/chat/completions")
            .match_header("authorization", "Bearer secret-key")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{"model":"test-model-0613","choices":[{"message":{"content":"{\"findings\":[]}"},"finish_reason":"stop"}],"usage":{"prompt_tokens":12,"completion_tokens":3,"total_tokens":15}}"#,
            )
            .create_async()
            .await;
        let provider = provider(&server.url(), Some("secret-key".to_string()));
        let response = provider
            .complete(request(), CancellationToken::new())
            .await
            .expect("completion");
        mock.assert_async().await;
        assert_eq!(response.content, "{\"findings\":[]}");
        assert_eq!(response.model, "test-model-0613");
        assert_eq!(response.usage.prompt_tokens_measured, Some(12));
        assert_eq!(response.usage.conservative_total(), Some(15));
    }

    #[tokio::test]
    async fn a_rejected_key_does_not_echo_the_body() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("POST", "/chat/completions")
            .with_status(401)
            .with_body("your key secret-key is invalid")
            .create_async()
            .await;
        let provider = provider(&server.url(), Some("secret-key".to_string()));
        let error = provider
            .complete(request(), CancellationToken::new())
            .await
            .expect_err("auth failure");
        let message = error.to_string();
        assert!(matches!(error, ProviderError::AuthFailed(_)));
        assert!(!message.contains("secret-key"));
    }

    #[tokio::test]
    async fn a_rate_limit_is_reported_as_retryable() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("POST", "/chat/completions")
            .with_status(429)
            .create_async()
            .await;
        let provider = provider(&server.url(), None);
        let error = provider
            .complete(request(), CancellationToken::new())
            .await
            .expect_err("rate limited");
        assert!(matches!(error, ProviderError::RateLimited { .. }));
    }

    #[tokio::test]
    async fn a_cancelled_token_prevents_the_call() {
        let mut server = mockito::Server::new_async().await;
        let mock = server
            .mock("POST", "/chat/completions")
            .expect(0)
            .create_async()
            .await;
        let provider = provider(&server.url(), None);
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let error = provider
            .complete(request(), cancellation)
            .await
            .expect_err("cancelled");
        assert!(matches!(error, ProviderError::Cancelled));
        mock.assert_async().await;
    }

    #[tokio::test]
    async fn a_model_list_is_mapped() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("GET", "/models")
            .with_status(200)
            .with_body(r#"{"data":[{"id":"a"},{"id":"b"}]}"#)
            .create_async()
            .await;
        let provider = provider(&server.url(), None);
        let models = provider.list_models().await.expect("models");
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "a");
    }
}
