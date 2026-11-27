// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: engine.rs
// Author: Ahmet Kiremitci
// Description: Asynchronous, cancellable and retrying review execution

//! Executes a prepared review against one provider.
//!
//! The engine is the only place that calls a model for a review. It:
//! - checks cancellation before every call and while waiting,
//! - applies a per-call timeout,
//! - retries only transient failures with a bounded backoff,
//! - keeps successful batch results when a later batch fails,
//! - never switches to another model or falls back to a paid provider.
//!
//! Every finding is validated by [`crate::review::response`] before it leaves
//! the engine; the model's text is never executed.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::provider::{AiProvider, CompletionRequest, ProviderError};

use crate::review::context::{plan_batches, ContextLimits, ReviewFileInput};
use crate::review::prompt::{build_messages, ReviewPromptInput};
use crate::review::response::{parse_answer, ParseOutcome, ReviewFinding};

/// Configuration of one review run.
#[derive(Debug, Clone)]
pub struct ReviewEngineConfig {
    /// Context and batching limits.
    pub limits: ContextLimits,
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

impl Default for ReviewEngineConfig {
    fn default() -> Self {
        Self {
            limits: ContextLimits::default(),
            max_output_tokens: 4096,
            temperature: 0.0,
            request_timeout: Duration::from_secs(180),
            max_retries: 2,
            retry_backoff: Duration::from_millis(500),
        }
    }
}

/// Terminal state of a review run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewRunStatus {
    /// Every batch was answered.
    Completed,
    /// The run stopped because the user cancelled it.
    Cancelled,
    /// The run stopped because of an unrecoverable provider error.
    Failed,
}

/// Progress of a running review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewProgress {
    /// Batch that is starting, zero-based.
    pub batch_index: usize,
    /// Total number of batches.
    pub batch_total: usize,
    /// Findings accepted so far.
    pub findings: usize,
    /// `batch`, `retry` or `finished`.
    pub stage: String,
}

/// Result of a review run.
#[derive(Debug, Clone)]
pub struct ReviewOutcome {
    /// Terminal status.
    pub status: ReviewRunStatus,
    /// Validated findings.
    pub findings: Vec<ReviewFinding>,
    /// Returned batches and their warnings.
    pub warnings: Vec<String>,
    /// Conservative input token accounting.
    pub tokens_input: u64,
    /// Conservative output token accounting.
    pub tokens_output: u64,
    /// Model reported by the provider.
    pub actual_model: Option<String>,
    /// True when some batches failed but others produced findings.
    pub partial: bool,
    /// Human readable errors of failed batches.
    pub errors: Vec<String>,
    /// Batches attempted.
    pub batches_attempted: usize,
    /// Batches that produced a usable answer.
    pub batches_completed: usize,
}

impl ReviewOutcome {
    fn new(_batch_total: usize) -> Self {
        Self {
            status: ReviewRunStatus::Completed,
            findings: Vec::new(),
            warnings: Vec::new(),
            tokens_input: 0,
            tokens_output: 0,
            actual_model: None,
            partial: false,
            errors: Vec::new(),
            batches_attempted: 0,
            batches_completed: 0,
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
            format!("the provider rate limited the review; retry after {retry_after_secs}s")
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

fn merge_findings(target: &mut Vec<ReviewFinding>, outcome: ParseOutcome) {
    for finding in outcome.findings {
        if !target
            .iter()
            .any(|existing| existing.finding_key == finding.finding_key)
        {
            target.push(finding);
        }
    }
}

async fn wait_backoff(cancellation: &CancellationToken, delay: Duration) -> bool {
    tokio::select! {
        _ = cancellation.cancelled() => false,
        _ = tokio::time::sleep(delay) => true,
    }
}

/// Runs a review over prepared files.
///
/// `progress` is called before each batch and before each retry; it must not
/// block. The returned outcome always reflects what actually happened: a
/// cancelled run never reports a completed status, and a failed batch never
/// discards the findings of a successful one.
#[allow(clippy::too_many_arguments)]
pub async fn run_review<F>(
    provider: Arc<dyn AiProvider>,
    model: &str,
    files: Vec<ReviewFileInput>,
    categories: &[String],
    profile_name: Option<&str>,
    standards_excerpt: Option<&str>,
    project_name: &str,
    config: &ReviewEngineConfig,
    cancellation: CancellationToken,
    mut progress: F,
) -> ReviewOutcome
where
    F: FnMut(ReviewProgress),
{
    let context = plan_batches(files, &config.limits);
    let batch_total = context.batches.len();
    let mut outcome = ReviewOutcome::new(batch_total);
    outcome.warnings.extend(
        context
            .omitted
            .iter()
            .map(|omitted| format!("{}: {}", omitted.path, omitted.reason)),
    );
    // Estimation is reported separately from measured usage; the estimate is
    // only used when the provider reports no prompt tokens.
    let estimated_prompt: u64 = context.estimated_tokens as u64;

    if cancellation.is_cancelled() {
        outcome.status = ReviewRunStatus::Cancelled;
        outcome.warnings.push(
            "the review was cancelled before the first request; no call was made".to_string(),
        );
        progress(ReviewProgress {
            batch_index: 0,
            batch_total,
            findings: 0,
            stage: "finished".to_string(),
        });
        return outcome;
    }

    if batch_total == 0 {
        outcome.status = ReviewRunStatus::Completed;
        outcome.warnings.push(
            "no reviewable change was found in the selection; no request was made".to_string(),
        );
        progress(ReviewProgress {
            batch_index: 0,
            batch_total: 0,
            findings: 0,
            stage: "finished".to_string(),
        });
        return outcome;
    }

    let mut cancelled = false;
    let mut fatal = false;

    for batch in &context.batches {
        if cancellation.is_cancelled() {
            cancelled = true;
            break;
        }
        outcome.batches_attempted += 1;
        progress(ReviewProgress {
            batch_index: batch.index,
            batch_total,
            findings: outcome.findings.len(),
            stage: "batch".to_string(),
        });

        let messages = build_messages(
            batch,
            &ReviewPromptInput {
                project_name,
                categories,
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
                    merge_findings(&mut outcome.findings, parsed);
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
                    progress(ReviewProgress {
                        batch_index: batch.index,
                        batch_total,
                        findings: outcome.findings.len(),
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
                    progress(ReviewProgress {
                        batch_index: batch.index,
                        batch_total,
                        findings: outcome.findings.len(),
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
            // The batch exhausted its retries; keep going with the next one and
            // mark the run partial, because earlier answers are still valid.
            outcome.partial = true;
        }
    }

    outcome.status = if cancelled {
        ReviewRunStatus::Cancelled
    } else if fatal {
        ReviewRunStatus::Failed
    } else {
        ReviewRunStatus::Completed
    };
    if outcome.status == ReviewRunStatus::Completed
        && (outcome.batches_completed < batch_total || !outcome.errors.is_empty())
    {
        outcome.partial = true;
    }
    if outcome.status == ReviewRunStatus::Cancelled && outcome.tokens_input == 0 {
        outcome.tokens_input = 0;
    } else if outcome.status == ReviewRunStatus::Completed
        && outcome.tokens_input == 0
        && estimated_prompt > 0
    {
        // Only a completed run with no measured input falls back to the
        // estimate; a cancelled run must not claim usage it never made.
        outcome.tokens_input = estimated_prompt;
    }

    progress(ReviewProgress {
        batch_index: batch_total.saturating_sub(1),
        batch_total,
        findings: outcome.findings.len(),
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
    use crate::review::context::{build_file, ReviewAttribution, ReviewChangeKind};
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockProvider {
        id: ProviderId,
        answers: Vec<Result<String, ProviderError>>,
        calls: AtomicUsize,
        delay: Duration,
    }

    impl MockProvider {
        fn answering(answers: Vec<Result<String, ProviderError>>) -> Arc<Self> {
            Arc::new(Self {
                id: ProviderId::new("mock:provider").expect("id"),
                answers,
                calls: AtomicUsize::new(0),
                delay: Duration::ZERO,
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
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await;
            }
            match self.answers.get(index) {
                Some(Ok(content)) => Ok(CompletionResponse {
                    content: content.clone(),
                    usage: TokenUsage {
                        prompt_tokens_measured: Some(10),
                        completion_tokens_measured: Some(5),
                        total_tokens_measured: Some(15),
                        ..TokenUsage::default()
                    },
                    model: "mock-model".to_string(),
                    finish_reason: FinishReason::Stop,
                }),
                Some(Err(ProviderError::RateLimited { retry_after_secs })) => {
                    Err(ProviderError::RateLimited {
                        retry_after_secs: *retry_after_secs,
                    })
                }
                Some(Err(ProviderError::AuthFailed(message))) => {
                    Err(ProviderError::AuthFailed(message.clone()))
                }
                Some(Err(_)) => Err(ProviderError::Other("mock failure".to_string())),
                None => Ok(CompletionResponse {
                    content: "{\"findings\":[]}".to_string(),
                    usage: TokenUsage::default(),
                    model: "mock-model".to_string(),
                    finish_reason: FinishReason::Stop,
                }),
            }
        }
        async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
            Ok(vec![ModelInfo {
                id: "mock-model".to_string(),
                name: "Mock".to_string(),
                size_bytes: None,
                context_window: 8192,
                supports_tools: false,
                is_free: true,
                verified_free: true,
            }])
        }
        fn estimate_tokens(&self, text: &str) -> usize {
            text.chars().count().div_ceil(4)
        }
    }

    fn files() -> Vec<ReviewFileInput> {
        let mut first = build_file(
            1,
            "src/a.rs",
            ReviewChangeKind::Modified,
            ReviewAttribution::default(),
            0,
            Some(b"fn a() {\n    old();\n}\n"),
            Some(b"fn a() {\n    new();\n}\n"),
            3,
        )
        .expect("file");
        first.change_set_id = 1;
        vec![first]
    }

    fn config(max_retries: u32) -> ReviewEngineConfig {
        ReviewEngineConfig {
            limits: ContextLimits::default(),
            max_output_tokens: 1024,
            temperature: 0.0,
            request_timeout: Duration::from_millis(200),
            max_retries,
            retry_backoff: Duration::from_millis(1),
        }
    }

    fn answer(title: &str) -> String {
        format!(
            r#"{{"findings":[{{"severity":"high","category":"bugs","title":"{title}","description":"d","path":"src/a.rs","line":2}}]}}"#
        )
    }

    #[tokio::test]
    async fn a_successful_review_returns_validated_findings() {
        let provider = MockProvider::answering(vec![Ok(answer("One"))]);
        let outcome = run_review(
            provider.clone(),
            "mock-model",
            files(),
            &["bugs".to_string()],
            None,
            None,
            "demo",
            &config(0),
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ReviewRunStatus::Completed);
        assert_eq!(outcome.findings.len(), 1);
        assert_eq!(outcome.tokens_input, 10);
        assert_eq!(outcome.tokens_output, 5);
        assert_eq!(outcome.actual_model.as_deref(), Some("mock-model"));
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn a_cancelled_token_makes_no_call() {
        let provider = MockProvider::answering(vec![Ok(answer("One"))]);
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let outcome = run_review(
            provider.clone(),
            "mock-model",
            files(),
            &["bugs".to_string()],
            None,
            None,
            "demo",
            &config(0),
            cancellation,
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ReviewRunStatus::Cancelled);
        assert_eq!(provider.calls(), 0);
    }

    #[tokio::test]
    async fn a_rate_limited_call_is_retried_then_succeeds() {
        let provider = MockProvider::answering(vec![
            Err(ProviderError::RateLimited {
                retry_after_secs: 0,
            }),
            Ok(answer("After retry")),
        ]);
        let outcome = run_review(
            provider.clone(),
            "mock-model",
            files(),
            &["bugs".to_string()],
            None,
            None,
            "demo",
            &config(2),
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ReviewRunStatus::Completed);
        assert_eq!(outcome.findings.len(), 1);
        assert_eq!(provider.calls(), 2);
    }

    #[tokio::test]
    async fn an_authentication_failure_aborts_without_fallback() {
        let provider =
            MockProvider::answering(vec![Err(ProviderError::AuthFailed("bad key".to_string()))]);
        let outcome = run_review(
            provider.clone(),
            "mock-model",
            files(),
            &["bugs".to_string()],
            None,
            None,
            "demo",
            &config(3),
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ReviewRunStatus::Failed);
        assert_eq!(provider.calls(), 1);
        assert!(outcome.errors[0].contains("authentication"));
    }

    #[tokio::test]
    async fn a_timeout_is_retried_and_then_reported() {
        let provider = Arc::new(MockProvider {
            id: ProviderId::new("mock:provider").expect("id"),
            answers: vec![Ok(answer("late"))],
            calls: AtomicUsize::new(0),
            delay: Duration::from_millis(100),
        });
        let mut config = config(1);
        config.request_timeout = Duration::from_millis(10);
        let outcome = run_review(
            provider.clone(),
            "mock-model",
            files(),
            &["bugs".to_string()],
            None,
            None,
            "demo",
            &config,
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ReviewRunStatus::Completed);
        assert!(outcome.partial);
        assert_eq!(provider.calls(), 2);
        assert!(outcome.errors[0].contains("timed out"));
    }

    #[tokio::test]
    async fn a_malformed_answer_produces_a_warning_not_a_finding() {
        let provider = MockProvider::answering(vec![Ok("I think it is fine".to_string())]);
        let outcome = run_review(
            provider,
            "mock-model",
            files(),
            &["bugs".to_string()],
            None,
            None,
            "demo",
            &config(0),
            CancellationToken::new(),
            |_| {},
        )
        .await;
        assert_eq!(outcome.status, ReviewRunStatus::Completed);
        assert!(outcome.findings.is_empty());
        assert!(outcome
            .warnings
            .iter()
            .any(|warning| warning.contains("no JSON")));
    }

    #[tokio::test]
    async fn progress_reports_each_batch_and_the_finish() {
        let provider = MockProvider::answering(vec![Ok(answer("One"))]);
        let mut stages = Vec::new();
        let _ = run_review(
            provider,
            "mock-model",
            files(),
            &["bugs".to_string()],
            None,
            None,
            "demo",
            &config(0),
            CancellationToken::new(),
            |progress| stages.push(progress.stage),
        )
        .await;
        assert_eq!(stages, vec!["batch", "finished"]);
    }

    /// Estimated tokens of the single file used by the batching tests.
    fn probe_one_file_tokens() -> usize {
        crate::review::context::file_tokens(&files()[0])
    }

    /// Two files that cannot share one token-bounded batch.
    fn two_files() -> Vec<ReviewFileInput> {
        let mut files = files();
        let mut second = build_file(
            2,
            "src/b.rs",
            ReviewChangeKind::Modified,
            ReviewAttribution::default(),
            0,
            Some(b"fn b() {\n    old();\n}\n"),
            Some(b"fn b() {\n    new();\n}\n"),
            3,
        )
        .expect("file");
        second.change_set_id = 2;
        files.push(second);
        files
    }

    #[tokio::test]
    async fn a_failed_second_batch_keeps_the_first_batch_findings() {
        // The first batch answers, the second fails fatally on every attempt.
        // The run must be `partial`: the reviewed first batch is not thrown
        // away, and the failure is reported instead of being hidden.
        let provider = MockProvider::answering(vec![
            Ok(answer("From the first batch")),
            Err(ProviderError::Other("connection reset".to_string())),
        ]);
        let mut config = config(0);
        // A budget that fits one small file but not two forces one batch per
        // file without trimming either file's only hunk.
        config.limits.max_tokens_per_batch = probe_one_file_tokens() + 1;
        let outcome = run_review(
            provider.clone(),
            "mock-model",
            two_files(),
            &["bugs".to_string()],
            None,
            None,
            "demo",
            &config,
            CancellationToken::new(),
            |_| {},
        )
        .await;

        assert_eq!(outcome.batches_attempted, 2, "both batches were attempted");
        assert_eq!(
            outcome.batches_completed, 1,
            "only the first batch answered"
        );
        assert!(outcome.partial, "a partly answered review is partial");
        assert_eq!(outcome.status, ReviewRunStatus::Completed);
        assert_eq!(
            outcome.findings.len(),
            1,
            "the first batch's finding is retained"
        );
        assert_eq!(outcome.findings[0].title, "From the first batch");
        assert!(
            outcome
                .errors
                .iter()
                .any(|error| error.contains("mock failure")),
            "the failed batch is reported: {:?}",
            outcome.errors
        );
        assert_eq!(provider.calls(), 2);
    }
}
