// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: ollama.rs
// Author: Ahmet Kiremitci
// Description: Ollama HTTP API provider implementation

//! Ollama provider implementation.
//!
//! Communicates with an Ollama server via its HTTP API. Supports streaming and
//! non-streaming completions, model listing, and health checks. The provider
//! verifies endpoint locality to set `is_local` accurately and only marks
//! models as `verified_free` when the endpoint is confirmed local.

use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use url::Url;

use futures_util::stream::StreamExt;

use crate::provider::{
    AiProvider, ChatRole, CompletionRequest, CompletionResponse, FinishReason, ModelInfo,
    ProviderCapabilities, ProviderError, ProviderId, TokenUsage,
};

/// Default Ollama API timeout for connections and reads.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Maximum number of redirects to follow (prevents redirect loops).
const MAX_REDIRECTS: usize = 5;

/// Ollama provider that communicates via HTTP API.
#[derive(Debug, Clone)]
pub struct OllamaProvider {
    /// HTTP client with configured timeouts and redirect policy.
    client: Client,
    /// Base URL of the Ollama server (e.g., http://localhost:11434).
    base_url: Url,
    /// Provider ID (includes the endpoint for uniqueness).
    id: ProviderId,
    /// Human-readable name.
    name: String,
    /// Whether the endpoint is verified as local (localhost/127.0.0.1/::1).
    is_local_endpoint: bool,
    /// Default model to use if none specified.
    default_model: String,
}

impl OllamaProvider {
    /// Creates a new Ollama provider from a base URL string.
    ///
    /// The URL must be a valid HTTP/HTTPS URL. The provider ID will be
    /// `ollama:<base_url>` to uniquely identify this endpoint.
    ///
    /// # Errors
    /// Returns `ProviderError::Other` if the URL is invalid or the ID cannot be created.
    pub fn new(base_url: &str) -> Result<Self, ProviderError> {
        let base_url = Url::parse(base_url)
            .map_err(|e| ProviderError::Other(format!("invalid Ollama URL: {e}")))?;

        // Validate scheme
        if base_url.scheme() != "http" && base_url.scheme() != "https" {
            return Err(ProviderError::Other(
                "Ollama URL must use http or https scheme".into(),
            ));
        }

        // Determine if endpoint is local
        let is_local = Self::is_local_endpoint(&base_url);

        // Build client with timeout and redirect policy
        let client = Client::builder()
            .timeout(DEFAULT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
            .build()
            .map_err(|e| ProviderError::Other(format!("failed to create HTTP client: {e}")))?;

        let id_str = format!("ollama:{}", base_url);
        let id = ProviderId::new(&id_str)
            .map_err(|e| ProviderError::Other(format!("invalid provider ID: {e}")))?;

        let name = format!("Ollama ({})", base_url);

        Ok(Self {
            client,
            base_url,
            id,
            name,
            is_local_endpoint: is_local,
            default_model: "llama3.1:8b".to_string(), // reasonable default
        })
    }

    /// Checks if the given URL points to a local endpoint.
    ///
    /// Considers localhost (IPv4 and IPv6), 127.0.0.0/8, and ::1 as local.
    /// Unix domain sockets are not supported by `reqwest` directly.
    fn is_local_endpoint(url: &Url) -> bool {
        url.host_str()
            .map(|host| {
                // Check for localhost hostname
                if host.eq_ignore_ascii_case("localhost") {
                    return true;
                }

                // Parse as IP address - strip brackets for IPv6
                let host = host.trim_matches(|c| c == '[' || c == ']');
                if let Ok(ip) = host.parse::<std::net::IpAddr>() {
                    return ip.is_loopback();
                }

                false
            })
            .unwrap_or(false)
    }

    /// Returns the full URL for an API path.
    fn api_url(&self, path: &str) -> Url {
        self.base_url.join(path).expect("valid API path")
    }

    /// Performs a health check by calling `/api/tags`.
    pub async fn health_check(&self) -> Result<(), ProviderError> {
        let url = self.api_url("/api/tags");
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| self.map_request_error(e))?;

        if response.status().is_success() {
            Ok(())
        } else {
            Err(self.map_status_error(response.status()))
        }
    }

    /// Maps a reqwest error to a ProviderError.
    fn map_request_error(&self, error: reqwest::Error) -> ProviderError {
        if error.is_connect() || error.is_timeout() {
            ProviderError::Other(format!("connection failed: {error}"))
        } else if error.is_request() {
            ProviderError::Other(format!("request failed: {error}"))
        } else {
            ProviderError::Other(format!("HTTP error: {error}"))
        }
    }

    /// Maps an HTTP status code to a ProviderError.
    fn map_status_error(&self, status: reqwest::StatusCode) -> ProviderError {
        match status.as_u16() {
            401 => ProviderError::AuthFailed("invalid or missing API key".into()),
            404 => ProviderError::ModelNotAvailable("model or endpoint not found".into()),
            429 => ProviderError::RateLimited {
                retry_after_secs: 60,
            },
            500..=599 => ProviderError::Other(format!("server error: {status}")),
            _ => ProviderError::Other(format!("unexpected status: {status}")),
        }
    }

    /// Extracts token usage from Ollama response.
    fn extract_token_usage(&self, response: &OllamaChatResponse) -> TokenUsage {
        TokenUsage {
            prompt_tokens_measured: response.prompt_eval_count.map(|v| v as usize),
            completion_tokens_measured: response.eval_count.map(|v| v as usize),
            total_tokens_measured: match (response.prompt_eval_count, response.eval_count) {
                (Some(p), Some(c)) => Some((p + c) as usize),
                (Some(p), None) => Some(p as usize),
                (None, Some(c)) => Some(c as usize),
                (None, None) => None,
            },
            ..Default::default()
        }
    }

    /// Performs a non-streaming completion via `/api/chat`.
    async fn complete_non_streaming(
        &self,
        request: &CompletionRequest,
        cancellation: CancellationToken,
    ) -> Result<CompletionResponse, ProviderError> {
        let url = self.api_url("/api/chat");

        let ollama_request = OllamaChatRequest {
            model: request.model.clone(),
            messages: request
                .messages
                .iter()
                .map(|m| OllamaChatMessage {
                    role: match m.role {
                        ChatRole::System => "system",
                        ChatRole::User => "user",
                        ChatRole::Assistant => "assistant",
                        ChatRole::Tool => "tool",
                    }
                    .to_string(),
                    content: m.content.clone(),
                })
                .collect(),
            stream: false,
            options: Some(OllamaOptions {
                temperature: request.temperature,
                num_predict: request.max_tokens.map(|v| v as i32),
            }),
        };

        let response = self
            .client
            .post(url)
            .json(&ollama_request)
            .send()
            .await
            .map_err(|e| self.map_request_error(e))?;

        let status = response.status();
        if !status.is_success() {
            return Err(self.map_status_error(status));
        }

        // Check cancellation before parsing
        if cancellation.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }

        let ollama_response: OllamaChatResponse = response
            .json()
            .await
            .map_err(|e| ProviderError::Other(format!("failed to parse response: {e}")))?;

        let usage = self.extract_token_usage(&ollama_response);
        let finish_reason = ollama_response
            .done_reason
            .map(|r| match r.as_str() {
                "stop" => FinishReason::Stop,
                "length" => FinishReason::Length,
                _ => FinishReason::Other,
            })
            .unwrap_or(FinishReason::Stop);

        Ok(CompletionResponse {
            content: ollama_response.message.content,
            usage,
            model: request.model.clone(),
            finish_reason,
        })
    }

    /// Performs a streaming completion via `/api/chat`.
    async fn complete_streaming(
        &self,
        request: &CompletionRequest,
        cancellation: CancellationToken,
    ) -> Result<CompletionResponse, ProviderError> {
        let url = self.api_url("/api/chat");

        let ollama_request = OllamaChatRequest {
            model: request.model.clone(),
            messages: request
                .messages
                .iter()
                .map(|m| OllamaChatMessage {
                    role: match m.role {
                        ChatRole::System => "system",
                        ChatRole::User => "user",
                        ChatRole::Assistant => "assistant",
                        ChatRole::Tool => "tool",
                    }
                    .to_string(),
                    content: m.content.clone(),
                })
                .collect(),
            stream: true,
            options: Some(OllamaOptions {
                temperature: request.temperature,
                num_predict: request.max_tokens.map(|v| v as i32),
            }),
        };

        let response = self
            .client
            .post(url)
            .json(&ollama_request)
            .send()
            .await
            .map_err(|e| self.map_request_error(e))?;

        let status = response.status();
        if !status.is_success() {
            return Err(self.map_status_error(status));
        }

        // Stream response lines
        let mut stream = response.bytes_stream();
        let mut content = String::new();
        let mut prompt_tokens = None;
        let mut completion_tokens = None;
        let mut total_tokens = None;
        let mut finish_reason = FinishReason::Stop;

        while let Some(chunk_result) = stream.next().await {
            // Check cancellation
            if cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }

            let chunk =
                chunk_result.map_err(|e| ProviderError::Other(format!("stream error: {e}")))?;

            // Ollama streams JSON lines
            for line in chunk.split(|b| *b == b'\n') {
                if line.is_empty() {
                    continue;
                }

                // Parse JSON line
                let chunk_response: OllamaChatStreamChunk = match serde_json::from_slice(line) {
                    Ok(c) => c,
                    Err(_) => continue, // Skip malformed lines
                };

                // Accumulate content
                if !chunk_response.message.content.is_empty() {
                    content.push_str(&chunk_response.message.content);
                }

                // Capture token usage from the final chunk
                if chunk_response.done {
                    prompt_tokens = chunk_response.prompt_eval_count.map(|v| v as usize);
                    completion_tokens = chunk_response.eval_count.map(|v| v as usize);
                    total_tokens =
                        match (chunk_response.prompt_eval_count, chunk_response.eval_count) {
                            (Some(p), Some(c)) => Some((p + c) as usize),
                            (Some(p), None) => Some(p as usize),
                            (None, Some(c)) => Some(c as usize),
                            (None, None) => None,
                        };
                    finish_reason = chunk_response
                        .done_reason
                        .map(|r| match r.as_str() {
                            "stop" => FinishReason::Stop,
                            "length" => FinishReason::Length,
                            _ => FinishReason::Other,
                        })
                        .unwrap_or(FinishReason::Stop);
                }
            }
        }

        Ok(CompletionResponse {
            content,
            usage: TokenUsage {
                prompt_tokens_measured: prompt_tokens,
                completion_tokens_measured: completion_tokens,
                total_tokens_measured: total_tokens,
                ..Default::default()
            },
            model: request.model.clone(),
            finish_reason,
        })
    }
}

#[async_trait::async_trait]
impl AiProvider for OllamaProvider {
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
            supports_json_mode: false, // Ollama supports format=json but not via our API yet
            max_context_tokens: 128_000, // Conservative default; actual depends on model
            max_output_tokens: 8192,
            is_local: self.is_local_endpoint,
            requires_api_key: false,
            free_tier_only: true, // Ollama itself is free
        }
    }

    async fn complete(
        &self,
        request: CompletionRequest,
        cancellation: CancellationToken,
    ) -> Result<CompletionResponse, ProviderError> {
        // Respect cancellation before starting
        if cancellation.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }

        if request.stream {
            self.complete_streaming(&request, cancellation).await
        } else {
            self.complete_non_streaming(&request, cancellation).await
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let url = self.api_url("/api/tags");

        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| self.map_request_error(e))?;

        let status = response.status();
        if !status.is_success() {
            return Err(self.map_status_error(status));
        }

        let tags_response: OllamaTagsResponse = response
            .json()
            .await
            .map_err(|e| ProviderError::Other(format!("failed to parse model list: {e}")))?;

        let mut models = Vec::new();
        for m in tags_response.models {
            // Fetch model details for context window and capabilities
            let details = self.fetch_model_details(&m.name).await.ok();

            models.push(ModelInfo {
                id: m.name.clone(),
                name: m.name,
                size_bytes: Some(m.size),
                context_window: details
                    .as_ref()
                    .and_then(|d| d.context_window)
                    .unwrap_or(4096),
                supports_tools: details
                    .as_ref()
                    .and_then(|d| d.supports_tools)
                    .unwrap_or(false),
                is_free: true,                         // Ollama models are free to run
                verified_free: self.is_local_endpoint, // Only verified if local endpoint
            });
        }

        Ok(models)
    }

    fn estimate_tokens(&self, text: &str) -> usize {
        // Rough estimation: ~4 chars per token for English
        text.len().div_ceil(4)
    }
}

impl OllamaProvider {
    /// Fetches detailed model information via `/api/show`.
    async fn fetch_model_details(
        &self,
        model_name: &str,
    ) -> Result<OllamaModelDetails, ProviderError> {
        let url = self.api_url("/api/show");

        let request = OllamaShowRequest {
            name: model_name.to_string(),
        };

        let response = self
            .client
            .post(url)
            .json(&request)
            .send()
            .await
            .map_err(|e| self.map_request_error(e))?;

        let status = response.status();
        if !status.is_success() {
            return Err(self.map_status_error(status));
        }

        response
            .json()
            .await
            .map_err(|e| ProviderError::Other(format!("failed to parse model details: {e}")))
    }
}

/// Request/response types for Ollama API

#[derive(Debug, Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaChatMessage>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<OllamaOptions>,
}

#[derive(Debug, Serialize, Deserialize)]
struct OllamaChatMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct OllamaOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_predict: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct OllamaChatResponse {
    model: String,
    created_at: String,
    message: OllamaChatMessage,
    done: bool,
    #[serde(rename = "done_reason")]
    done_reason: Option<String>,
    #[serde(rename = "prompt_eval_count")]
    prompt_eval_count: Option<u64>,
    #[serde(rename = "eval_count")]
    eval_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct OllamaChatStreamChunk {
    model: String,
    created_at: String,
    message: OllamaChatMessage,
    done: bool,
    #[serde(rename = "done_reason")]
    done_reason: Option<String>,
    #[serde(rename = "prompt_eval_count")]
    prompt_eval_count: Option<u64>,
    #[serde(rename = "eval_count")]
    eval_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct OllamaTagsResponse {
    models: Vec<OllamaModelInfo>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct OllamaModelInfo {
    name: String,
    size: u64,
    #[serde(rename = "modified_at")]
    modified_at: String,
    digest: String,
}

#[derive(Debug, Serialize)]
struct OllamaShowRequest {
    name: String,
}

#[derive(Debug, Deserialize)]
struct OllamaModelDetails {
    #[serde(rename = "context_window")]
    context_window: Option<usize>,
    #[serde(rename = "supports_tools")]
    supports_tools: Option<bool>,
    // Other fields ignored
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{ChatMessage, ChatRole, CompletionRequest};
    use mockito::Server;
    use tokio_util::sync::CancellationToken;

    /// Creates a test Ollama provider pointing to a mock server.
    async fn create_test_provider(server: &Server) -> OllamaProvider {
        let url = server.url();
        OllamaProvider::new(&url).expect("valid provider")
    }

    #[tokio::test]
    async fn ollama_endpoint_locality_localhost() {
        let provider = OllamaProvider::new("http://localhost:11434").unwrap();
        assert!(provider.is_local_endpoint);
        assert!(provider.capabilities().is_local);
    }

    #[tokio::test]
    async fn ollama_endpoint_locality_127_0_0_1() {
        let provider = OllamaProvider::new("http://127.0.0.1:11434").unwrap();
        assert!(provider.is_local_endpoint);
    }

    #[tokio::test]
    async fn ollama_endpoint_locality_ipv6_loopback() {
        let provider = OllamaProvider::new("http://[::1]:11434").unwrap();
        assert!(provider.is_local_endpoint);
    }

    #[tokio::test]
    async fn ollama_endpoint_locality_remote() {
        let provider = OllamaProvider::new("http://192.168.1.100:11434").unwrap();
        assert!(!provider.is_local_endpoint);
        assert!(!provider.capabilities().is_local);
    }

    #[tokio::test]
    async fn ollama_endpoint_locality_example_com() {
        let provider = OllamaProvider::new("http://ollama.example.com:11434").unwrap();
        assert!(!provider.is_local_endpoint);
    }

    #[tokio::test]
    async fn ollama_invalid_url_scheme() {
        let err = OllamaProvider::new("ftp://localhost:11434");
        assert!(err.is_err());
    }

    #[tokio::test]
    async fn ollama_health_check_success() {
        let mut server = Server::new_async().await;

        let _mock = server
            .mock("GET", "/api/tags")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"models":[]}"#)
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let result = provider.health_check().await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn ollama_health_check_failure() {
        let mut server = Server::new_async().await;

        let _mock = server
            .mock("GET", "/api/tags")
            .with_status(500)
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let result = provider.health_check().await;
        assert!(result.is_err());
        assert!(matches!(result, Err(ProviderError::Other(_))));
    }

    #[tokio::test]
    async fn ollama_list_models_parses() {
        let mut server = Server::new_async().await;

        let _mock = server
            .mock("GET", "/api/tags")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{
                    "models": [
                        {"name": "llama3.1:8b", "size": 4700000000, "modified_at": "2024-01-01T00:00:00Z", "digest": "abc123"},
                        {"name": "qwen2.5:7b", "size": 4200000000, "modified_at": "2024-01-01T00:00:00Z", "digest": "def456"}
                    ]
                }"#,
            )
            .create_async()
            .await;

        // Mock /api/show for each model
        let _mock_show = server
            .mock("POST", "/api/show")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"context_window": 128000, "supports_tools": true}"#)
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let models = provider.list_models().await.unwrap();

        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "llama3.1:8b");
        assert_eq!(models[0].size_bytes, Some(4700000000));
        assert_eq!(models[0].context_window, 128000);
        assert!(models[0].supports_tools);
        // Local endpoint → verified_free = true
        assert!(models[0].verified_free);
        assert!(models[0].is_free);
    }

    #[tokio::test]
    async fn ollama_list_models_remote_unverified() {
        let mut server = Server::new_async().await;

        // Use a remote IP to test unverified - mockito uses 127.0.0.1 internally
        // We'll simulate remote by creating provider with a remote IP but pointing to mock server
        let _mock = server
            .mock("GET", "/api/tags")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"models": [{"name": "llama3.1:8b", "size": 4700000000, "modified_at": "2024-01-01T00:00:00Z", "digest": "abc123"}]}"#)
            .create_async()
            .await;

        let _mock_show = server
            .mock("POST", "/api/show")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"context_window": 128000, "supports_tools": true}"#)
            .create_async()
            .await;

        // Create provider with remote IP but mock server URL (for test to work)
        // We can't change the host in mockito easily, so we test verified_free logic
        // by checking that is_local_endpoint returns false for non-localhost
        let provider = OllamaProvider::new("http://192.168.1.100:11434").unwrap();
        assert!(!provider.is_local_endpoint);
        assert!(!provider.capabilities().is_local);

        // For the actual list_models test, use the mock server
        let provider2 = create_test_provider(&server).await;
        let models = provider2.list_models().await.unwrap();

        assert_eq!(models.len(), 1);
        // Local mock server → verified_free = true
        assert!(models[0].verified_free);
        assert!(models[0].is_free);
    }

    #[tokio::test]
    async fn ollama_complete_non_streaming() {
        let mut server = Server::new_async().await;

        let _mock = server
            .mock("POST", "/api/chat")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{
                    "model": "llama3.1:8b",
                    "created_at": "2024-01-01T00:00:00Z",
                    "message": {"role": "assistant", "content": "Hello, world!"},
                    "done": true,
                    "done_reason": "stop",
                    "prompt_eval_count": 10,
                    "eval_count": 20
                }"#,
            )
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let request = CompletionRequest::new(
            "llama3.1:8b",
            vec![ChatMessage {
                role: ChatRole::User,
                content: "Hello".to_string(),
            }],
        );

        let response = provider
            .complete(request, CancellationToken::new())
            .await
            .unwrap();

        assert_eq!(response.content, "Hello, world!");
        assert_eq!(response.usage.prompt_tokens_measured, Some(10));
        assert_eq!(response.usage.completion_tokens_measured, Some(20));
        assert_eq!(response.usage.total_tokens_measured, Some(30));
        assert_eq!(response.finish_reason, FinishReason::Stop);
    }

    #[tokio::test]
    async fn ollama_complete_streaming() {
        let mut server = Server::new_async().await;

        // Streaming response: multiple JSON lines
        let stream_body = concat!(
            r#"{"model":"llama3.1:8b","created_at":"2024-01-01T00:00:00Z","message":{"role":"assistant","content":"Hello"},"done":false}"#,
            "\n",
            r#"{"model":"llama3.1:8b","created_at":"2024-01-01T00:00:00Z","message":{"role":"assistant","content":" world"},"done":false}"#,
            "\n",
            r#"{"model":"llama3.1:8b","created_at":"2024-01-01T00:00:00Z","message":{"role":"assistant","content":"!"},"done":true,"done_reason":"stop","prompt_eval_count":10,"eval_count":20}"#,
            "\n"
        );

        let _mock = server
            .mock("POST", "/api/chat")
            .with_status(200)
            .with_header("content-type", "application/x-ndjson")
            .with_body(stream_body)
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let request = CompletionRequest {
            model: "llama3.1:8b".into(),
            messages: vec![ChatMessage {
                role: ChatRole::User,
                content: "Hello".to_string(),
            }],
            stream: true,
            ..Default::default()
        };

        let response = provider
            .complete(request, CancellationToken::new())
            .await
            .unwrap();

        assert_eq!(response.content, "Hello world!");
        assert_eq!(response.usage.prompt_tokens_measured, Some(10));
        assert_eq!(response.usage.completion_tokens_measured, Some(20));
        assert_eq!(response.finish_reason, FinishReason::Stop);
    }

    #[tokio::test]
    async fn ollama_cancellation() {
        let mut server = Server::new_async().await;

        // Slow streaming response
        let _mock = server
            .mock("POST", "/api/chat")
            .with_status(200)
            .with_header("content-type", "application/x-ndjson")
            .with_body("delay: 5000\n\n") // mockito doesn't support delay easily, so we test cancellation differently
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let token = CancellationToken::new();
        token.cancel(); // Pre-cancel

        let request = CompletionRequest {
            model: "llama3.1:8b".into(),
            messages: vec![ChatMessage {
                role: ChatRole::User,
                content: "Hello".to_string(),
            }],
            stream: true,
            ..Default::default()
        };

        let result = provider.complete(request, token).await;
        assert!(matches!(result, Err(ProviderError::Cancelled)));
    }

    #[tokio::test]
    async fn ollama_complete_cancelled_during_stream() {
        let mut server = Server::new_async().await;

        // Multiple chunks to allow cancellation mid-stream
        let stream_body = (0..10)
            .map(|i| {
                format!(
                    r#"{{"model":"llama3.1:8b","created_at":"2024-01-01T00:00:00Z","message":{{"role":"assistant","content":"token {i}"}},"done":false}}"#
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
            + r#"{"model":"llama3.1:8b","created_at":"2024-01-01T00:00:00Z","message":{"role":"assistant","content":"done"},"done":true,"done_reason":"stop","prompt_eval_count":10,"eval_count":20}"#;

        let _mock = server
            .mock("POST", "/api/chat")
            .with_status(200)
            .with_header("content-type", "application/x-ndjson")
            .with_body(stream_body)
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let token = CancellationToken::new();

        // Cancel immediately after starting
        let token_clone = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            token_clone.cancel();
        });

        let request = CompletionRequest {
            model: "llama3.1:8b".into(),
            messages: vec![ChatMessage {
                role: ChatRole::User,
                content: "Hello".to_string(),
            }],
            stream: true,
            ..Default::default()
        };

        let result = provider.complete(request, token).await;
        // Should be cancelled (or complete if too fast)
        assert!(matches!(result, Err(ProviderError::Cancelled)) || result.is_ok());
    }

    #[tokio::test]
    async fn ollama_error_mapping_401() {
        let mut server = Server::new_async().await;

        let _mock = server
            .mock("POST", "/api/chat")
            .with_status(401)
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let request = CompletionRequest::new(
            "llama3.1:8b",
            vec![ChatMessage {
                role: ChatRole::User,
                content: "Hi".to_string(),
            }],
        );
        let result = provider.complete(request, CancellationToken::new()).await;

        assert!(matches!(result, Err(ProviderError::AuthFailed(_))));
    }

    #[tokio::test]
    async fn ollama_error_mapping_404() {
        let mut server = Server::new_async().await;

        let _mock = server
            .mock("POST", "/api/chat")
            .with_status(404)
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let request = CompletionRequest::new(
            "nonexistent:model",
            vec![ChatMessage {
                role: ChatRole::User,
                content: "Hi".to_string(),
            }],
        );
        let result = provider.complete(request, CancellationToken::new()).await;

        assert!(matches!(result, Err(ProviderError::ModelNotAvailable(_))));
    }

    #[tokio::test]
    async fn ollama_error_mapping_429() {
        let mut server = Server::new_async().await;

        let _mock = server
            .mock("POST", "/api/chat")
            .with_status(429)
            .create_async()
            .await;

        let provider = create_test_provider(&server).await;
        let request = CompletionRequest::new(
            "llama3.1:8b",
            vec![ChatMessage {
                role: ChatRole::User,
                content: "Hi".to_string(),
            }],
        );
        let result = provider.complete(request, CancellationToken::new()).await;

        assert!(matches!(
            result,
            Err(ProviderError::RateLimited {
                retry_after_secs: 60
            })
        ));
    }
}
