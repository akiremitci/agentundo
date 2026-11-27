// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: engine.rs
// Author: Ahmet Kiremitci
// Description: Asynchronous, cancellable and retrying improvement execution

//! Executes a prepared improvement request against one provider.
//!
//! The engine is the only place that calls a model for an improvement. It:
//! - checks cancellation before every call and while waiting,
//! - applies a per-call timeout,
//! - retries only transient failures with a bounded backoff,
//! - keeps the proposals of successful batches when a later batch fails,
//! - never switches to another model or falls back to a paid provider.
//!
//! Every proposal is validated by [`crate::improvement::response`] before it
//! leaves the engine; the model's text is never executed.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::provider::{AiProvider, CompletionRequest, ProviderError};

use crate::improvement::context::{
    plan_batches, ImprovementContext, ImprovementFileInput, ImprovementLimits,
};
use crate::improvement::prompt::{build_messages, ImprovementPromptInput};
use crate::improvement::response::{parse_answer, ParseOutcome, ProposalDraft};

/// Configuration of one improvement run.
#[derive(Debug, Clone)]
pub struct ImprovementEngineConfig {
    /// Context and batching limits.
    pub limits: ImprovementLimits,
    /// Maximum output tokens requested per call.
    pub max_output_tokens: usize,
    /// Sampling temperature.
    pub temperature: f32,
    /// Timeout of a single provider call.
    pub request_timeout: Duration,
    /// Number of retries after the first attempt.
    pub max_retries: u32,
    /// Base delay of the retry backoff.
    pub retry_backoff: Duration,
}

impl Default for ImprovementEngineConfig {
    fn default() -> Self {
        Self {
            limits: ImprovementLimits::default(),
            max_output_tokens: 4096,
            temperature: 0.0,
            request_timeout: Duration::from_secs(180),
            max_retries: 2,
            retry_backoff: Duration::from_millis(500),
        }
    }
}

/// Terminal state of an improvement run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImprovementRunStatus {
    /// Every batch was answered.
    Completed,
    /// The run stopped because the user cancelled it.
    Cancelled,
    /// The run stopped because of an unrecoverable provider error.
    Failed,
}

/// Progress of a running improvement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementProgress {
    /// Batch that is starting, zero-based.
    pub batch_index: usize,
    /// Total number of batches.
    pub batch_total: usize,
    /// Proposals accepted so far.
    pub proposals: usize,
    /// `batch`, `retry` or `finished`.
    pub stage: String,
}

/// Result of an improvement run.
#[derive(Debug, Clone)]
pub struct ImprovementOutcome {
    /// Terminal status.
    pub status: ImprovementRunStatus,
    /// Validated proposals.
    pub proposals: Vec<ProposalDraft>,
    /// Returned batches and their warnings.
    pub warnings: Vec<String>,
    /// Conservative input token accounting.
    pub tokens_input: u64,
    /// Conservative output token accounting.
    pub tokens_output: u64,
    /// Model reported by the provider.
    pub actual_model: Option<String>,
    /// True when some batches failed but others produced proposals.
    pub partial: bool,
    /// Human readable errors of failed batches.
    pub errors: Vec<String>,
    /// Batches attempted.
    pub batches_attempted: usize,
    /// Batches that produced a usable answer.
    pub batches_completed: usize,
    /// Prepared context, including every omission, for the history record.
    pub context: ImprovementContext,
}

impl ImprovementOutcome {
    fn new(context: ImprovementContext) -> Self {
        Self {
            status: ImprovementRunStatus::Completed,
            proposals: Vec::new(),
            warnings: context
                .omitted
                .iter()
                .map(|omitted| format!("{}: {}", omitted.path, omitted.reason))
                .collect(),
            tokens_input: 0,
            tokens_output: 0,
            actual_model: None,
            partial: false,
            errors: Vec::new(),
            batches_attempted: 0,
            batches_completed: 0,
            context,
        }
    }
}

fn is_transient(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::RateLimited { .. } | ProviderError::Other(_)
    )
}

fn describe(error: &ProviderError) -> String {
    match error {
        ProviderError::RateLimited { retry_after_secs } => {
            format!("the provider rate limited the improvement; retry after {retry_after_secs}s")
        }
        ProviderError::AuthFailed(message) => format!("provider authentication failed: {message}"),
        ProviderError::ModelNotAvailable(model) => {
            format!("the selected model is not available: {model}")
        }
        ProviderError::QuotaExceeded(message) => format!("provider quota exceeded: {message}"),
        ProviderError::ConsentRequired(message) => {
            format!("consent is required before this call: {message}")
        }
        ProviderError::Cancelled => "the provider call was cancelled".to_string(),
        ProviderError::NotFound(id) => format!("provider not found: {id}"),
        ProviderError::Other(message) => format!("provider error: {message}"),
    }
}

fn merge_proposals(target: &mut Vec<ProposalDraft>, outcome: ParseOutcome) {
    for proposal in outcome.proposals {
        if !target.iter().any(|existing| {
            existing.path == proposal.path && existing.proposed_hash == proposal.proposed_hash
        }) {
            target.push(proposal);
        }
    }
}

async fn wait_backoff(cancellation: &CancellationToken, delay: Duration) -> bool {
    tokio::select! {
        _ = cancellation.cancelled() => false,
        _ = tokio::time::sleep(delay) => true,
    }
}

/// Runs an improvement over prepared files.
///
/// `progress` is called before each batch and before each retry; it must not
/// block. The returned outcome always reflects what actually happened: a
/// cancelled run never reports a completed status, and a failed batch never
/// discards the proposals of a successful one.
#[allow(clippy::too_many_arguments)]
pub async fn run_improvement<F>(
    provider: Arc<dyn AiProvider>,
    model: &str,
    files: Vec<ImprovementFileInput>,
    categories: &[String],
    custom_instruction: Option<&str>,
    profile_name: Option<&str>,
    standards_excerpt: Option<&str>,
    project_name: &str,
    config: &ImprovementEngineConfig,
    cancellation: CancellationToken,
    mut progress: F,
) -> ImprovementOutcome
where
    F: FnMut(ImprovementProgress),
{
    let context = plan_batches(files, &config.limits);
    let batch_total = context.batches.len();
    let estimated_prompt: u64 = context.estimated_tokens as u64;
    let mut outcome = ImprovementOutcome::new(context);

    if cancellation.is_cancelled() {
        outcome.status = ImprovementRunStatus::Cancelled;
        outcome.warnings.push(
            "the improvement was cancelled before the first request; no call was made".to_string(),
        );
        progress(ImprovementProgress {
            batch_index: 0,
            batch_total,
            proposals: 0,
            stage: "finished".to_string(),
        });
        return outcome;
    }

    if batch_total == 0 {
        outcome.status = ImprovementRunStatus::Completed;
        outcome
            .warnings
            .push("no improvable file was found in the selection; no request was made".to_string());
        progress(ImprovementProgress {
            batch_index: 0,
            batch_total: 0,
            proposals: 0,
            stage: "finished".to_string(),
        });
        return outcome;
    }

    let mut cancelled = false;
    let mut fatal = false;

    for batch in &outcome.context.batches {
        if cancellation.is_cancelled() {
            cancelled = true;
            break;
        }
        outcome.batches_attempted += 1;
        progress(ImprovementProgress {
            batch_index: batch.index,
            batch_total,
            proposals: outcome.proposals.len(),
            stage: "batch".to_string(),
        });

        let messages = build_messages(
            batch,
            &ImprovementPromptInput {
                project_name,
                categories,
                custom_instruction,
                profile_name,
                standards_excerpt,
            },
        );
        let request = CompletionRequest {
            model: model.to_string(),
            messages,
            temperature: Some(config.temperature),
            max_tokens: Some(config.max_output_tokens),
            json_mode: true,
            stream: false,
        };

        let mut attempt = 0u32;
        let mut answered = false;
        loop {
            if cancellation.is_cancelled() {
                cancelled = true;
                break;
            }
            let call = tokio::select! {
                _ = cancellation.cancelled() => {
                    cancelled = true;
                    break;
                }
                result = timeout(
                    config.request_timeout,
                    provider.complete(request.clone(), cancellation.clone()),
                ) => result,
            };

            match call {
                Ok(Ok(response)) => {
                    answered = true;
                    if outcome.actual_model.is_none() {
                        outcome.actual_model = Some(response.model.clone());
                    }
                    let prompt_tokens = response
                        .usage
                        .conservative_prompt()
                        .map(|value| value as u64)
                        .unwrap_or(batch.estimated_tokens as u64);
                    let completion_tokens = response
                        .usage
                        .conservative_completion()
                        .map(|value| value as u64)
                        .unwrap_or_else(|| (response.content.chars().count().div_ceil(4)) as u64);
                    outcome.tokens_input = outcome.tokens_input.saturating_add(prompt_tokens);
                    outcome.tokens_output = outcome.tokens_output.saturating_add(completion_tokens);
                    let parsed = parse_answer(&response.content, &batch.files, &response.model);
                    outcome.warnings.extend(parsed.warnings.clone());
                    merge_proposals(&mut outcome.proposals, parsed);
                    outcome.batches_completed += 1;
                    break;
                }
                Ok(Err(ProviderError::Cancelled)) => {
                    cancelled = true;
                    break;
                }
                Ok(Err(error)) => {
                    if !is_transient(&error) {
                        outcome.errors.push(describe(&error));
                        fatal = true;
                        break;
                    }
                    if attempt >= config.max_retries {
                        outcome.errors.push(describe(&error));
                        break;
                    }
                    attempt += 1;
                    progress(ImprovementProgress {
                        batch_index: batch.index,
                        batch_total,
                        proposals: outcome.proposals.len(),
                        stage: "retry".to_string(),
                    });
                    let delay = match error {
                        ProviderError::RateLimited { retry_after_secs } => config
                            .retry_backoff
                            .max(Duration::from_secs(retry_after_secs)),
                        _ => config.retry_backoff * attempt,
                    };
                    if !wait_backoff(&cancellation, delay).await {
                        cancelled = true;
                        break;
                    }
                }
                Err(_) => {
                    let message = format!(
                        "batch {} timed out after {:?}",
                        batch.index, config.request_timeout
                    );
                    if attempt >= config.max_retries {
                        outcome.errors.push(message);
                        break;
                    }
                    attempt += 1;
                    progress(ImprovementProgress {
                        batch_index: batch.index,
                        batch_total,
                        proposals: outcome.proposals.len(),
                        stage: "retry".to_string(),
                    });
                    if !wait_backoff(&cancellation, config.retry_backoff * attempt).await {
                        cancelled = true;
                        break;
                    }
                }
            }
        }

        if fatal || cancelled {
            break;
        }
        if !answered && !outcome.errors.is_empty() {
            outcome.partial = true;
        }
    }

    outcome.status = if cancelled {
        ImprovementRunStatus::Cancelled
    } else if fatal {
        ImprovementRunStatus::Failed
    } else {
        ImprovementRunStatus::Completed
    };
    if outcome.status == ImprovementRunStatus::Completed
        && (outcome.batches_completed < batch_total || !outcome.errors.is_empty())
    {
        outcome.partial = true;
    }
    if outcome.status == ImprovementRunStatus::Completed
        && outcome.tokens_input == 0
        && estimated_prompt > 0
    {
        // Only a completed run with no measured input falls back to the
        // estimate; a cancelled run must not claim usage it never made.
        outcome.tokens_input = estimated_prompt;
    }

    progress(ImprovementProgress {
        batch_index: batch_total.saturating_sub(1),
        batch_total,
        proposals: outcome.proposals.len(),
        stage: "finished".to_string(),
    });
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{
        CompletionResponse, FinishReason, ModelInfo, ProviderCapabilities, ProviderId, TokenUsage,
    };
    use crate::review::context::ReviewAttribution;
    use agentundo_diff::TextHunk;
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockProvider {
        id: ProviderId,
        answers: Vec<Result<String, ProviderError>>,
        calls: AtomicUsize,
    }

    impl MockProvider {
        fn answering(answers: Vec<Result<String, ProviderError>>) -> Arc<Self> {
            Arc::new(Self {
                id: ProviderId::new("mock:provider").expect("id"),
                answers,
                calls: AtomicUsize::new(0),
            })
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl AiProvider for MockProvider {
        fn id(&self) -> ProviderId {
            self.id.clone()
        }
        fn name(&self) -> &str {
            "Mock"
        }
        fn default_model(&self) -> &str {
            "mock-model"
        }
        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities::default()
        }
        async fn complete(
            &self,
            _request: CompletionRequest,
            _cancellation: CancellationToken,
        ) -> Result<CompletionResponse, ProviderError> {
            let index = self.calls.fetch_add(1, Ordering::SeqCst);
            match self.answers.get(index) {
                Some(Ok(content)) => Ok(CompletionResponse {
                    content: content.clone(),
                    usage: TokenUsage {
                        prompt_tokens_measured: Some(100),
                        completion_tokens_measured: Some(50),
                        total_tokens_measured: Some(150),
                        ..TokenUsage::default()
                    },
                    model: "mock-model".to_string(),
                    finish_reason: FinishReason::Stop,
                }),
                Some(Err(error)) => Err(match error {
                    ProviderError::Other(message) => ProviderError::Other(message.clone()),
                    ProviderError::RateLimited { retry_after_secs } => ProviderError::RateLimited {
                        retry_after_secs: *retry_after_secs,
                    },
                    ProviderError::AuthFailed(message) => {
                        ProviderError::AuthFailed(message.clone())
                    }
                    other => ProviderError::Other(format!("{other:?}")),
                }),
                None => Err(ProviderError::Other("no more answers".to_string())),
            }
        }
        async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
            Ok(Vec::new())
        }

        fn estimate_tokens(&self, text: &str) -> usize {
            text.len().div_ceil(4)
        }
    }

    fn file(name: &str, content: &str) -> ImprovementFileInput {
        use crate::improvement::response::content_hash;
        crate::improvement::context::build_improvement_file(
            name,
            &content_hash(content),
            content.as_bytes(),
            ReviewAttribution::default(),
            Vec::new(),
        )
        .expect("file")
    }

    fn proposal_for(path: &str) -> String {
        let hunk = TextHunk {
            removed: vec!["    let value = 1;".to_string()],
            added: vec!["    let value = 2;".to_string()],
            context_before: vec!["fn read() {".to_string()],
            context_after: vec!["    value".to_string()],
        };
        serde_json::json!({
            "proposals": [{
                "path": path,
                "category": "quality",
                "title": "Clearer value",
                "explanation": "Names the constant",
                "riskLevel": "low",
                "hunks": [serde_json::to_value(&hunk).expect("hunk")],
            }]
        })
        .to_string()
    }

    fn config() -> ImprovementEngineConfig {
        ImprovementEngineConfig {
            retry_backoff: Duration::from_millis(1),
            ..ImprovementEngineConfig::default()
        }
    }

    const CONTENT: &str = "fn read() {\n    let value = 1;\n    value\n}\n";

    #[tokio::test]
    async fn a_valid_answer_becomes_one_proposal() {
        let provider = MockProvider::answering(vec![Ok(proposal_for("src/lib.rs"))]);
        let outcome = run_improvement(
            provider.clone(),
            "mock-model",
            vec![file("src/lib.rs", CONTENT)],
            &["quality".to_string()],
            None,
            None,
            None,
            "demo",
            &config(),
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ImprovementRunStatus::Completed);
        assert_eq!(outcome.proposals.len(), 1);
        assert!(!outcome.partial);
        assert_eq!(outcome.tokens_input, 100);
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn cancellation_before_the_first_call_makes_no_request() {
        let provider = MockProvider::answering(vec![Ok(proposal_for("src/lib.rs"))]);
        let token = CancellationToken::new();
        token.cancel();
        let outcome = run_improvement(
            provider.clone(),
            "mock-model",
            vec![file("src/lib.rs", CONTENT)],
            &["quality".to_string()],
            None,
            None,
            None,
            "demo",
            &config(),
            token,
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ImprovementRunStatus::Cancelled);
        assert_eq!(provider.calls(), 0);
        assert!(outcome.proposals.is_empty());
    }

    #[tokio::test]
    async fn a_transient_failure_is_retried_with_the_same_model() {
        let provider = MockProvider::answering(vec![
            Err(ProviderError::RateLimited {
                retry_after_secs: 0,
            }),
            Ok(proposal_for("src/lib.rs")),
        ]);
        let outcome = run_improvement(
            provider.clone(),
            "mock-model",
            vec![file("src/lib.rs", CONTENT)],
            &["quality".to_string()],
            None,
            None,
            None,
            "demo",
            &config(),
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ImprovementRunStatus::Completed);
        assert_eq!(outcome.proposals.len(), 1);
        assert_eq!(provider.calls(), 2);
    }

    #[tokio::test]
    async fn an_auth_failure_is_fatal_and_not_retried() {
        let provider =
            MockProvider::answering(vec![Err(ProviderError::AuthFailed("bad key".to_string()))]);
        let outcome = run_improvement(
            provider.clone(),
            "mock-model",
            vec![file("src/lib.rs", CONTENT)],
            &["quality".to_string()],
            None,
            None,
            None,
            "demo",
            &config(),
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ImprovementRunStatus::Failed);
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn a_failed_batch_keeps_the_earlier_proposals() {
        let provider = MockProvider::answering(vec![
            Ok(proposal_for("a.rs")),
            Err(ProviderError::Other("boom".to_string())),
            Err(ProviderError::Other("boom".to_string())),
            Err(ProviderError::Other("boom".to_string())),
        ]);
        let files = vec![file("a.rs", CONTENT), file("b.rs", CONTENT)];
        // A budget that fits exactly one file forces one batch per file, so the
        // second batch can fail after the first one produced a proposal.
        let single = crate::improvement::context::file_tokens(&files[0]);
        let outcome = run_improvement(
            provider,
            "mock-model",
            files,
            &["quality".to_string()],
            None,
            None,
            None,
            "demo",
            &ImprovementEngineConfig {
                limits: ImprovementLimits {
                    max_files: 2,
                    max_tokens_per_batch: single + 1,
                },
                retry_backoff: Duration::from_millis(1),
                ..ImprovementEngineConfig::default()
            },
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.context.batches.len(), 2);
        assert_eq!(outcome.status, ImprovementRunStatus::Completed);
        assert_eq!(outcome.proposals.len(), 1);
        assert!(outcome.partial);
        assert!(!outcome.errors.is_empty());
    }
}
