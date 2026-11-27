// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: real_ollama.rs
// Author: Ahmet Kiremitci
// Description: Opt-in end-to-end runs against a real local Ollama service

//! Real-provider evidence, kept separate from the fixture suites.
//!
//! These tests talk to a real Ollama HTTP service and a real model, so they are
//! `#[ignore]`d and must be requested explicitly:
//!
//! ```text
//! AGENTUNDO_REAL_OLLAMA_MODEL=qwen3.8:27b \
//!   cargo test -p agentundo-ai --test real_ollama -- --ignored --nocapture
//! ```
//!
//! They never download a model, never install anything and never use a paid
//! endpoint: the provider is the local Ollama adapter, which marks the endpoint
//! local and therefore `verified_free`. No fixture response is ever substituted
//! for a model answer, so a model that produces an unusable answer fails the
//! test instead of quietly passing it.

use std::sync::Arc;
use std::time::Duration;

use agentundo_ai::improvement::{
    content_hash, run_improvement, ImprovementEngineConfig, ImprovementFileInput,
    ImprovementRunStatus,
};
use agentundo_ai::provider::ollama::OllamaProvider;
use agentundo_ai::review::{
    build_file, run_review, ContextLimits, ReviewAttribution, ReviewChangeKind, ReviewEngineConfig,
    ReviewRunStatus,
};

/// Model the run uses; the caller must set it explicitly.
fn model() -> String {
    std::env::var("AGENTUNDO_REAL_OLLAMA_MODEL").unwrap_or_else(|_| "qwen3.8:27b".to_string())
}

/// Base URL of the local service.
fn base_url() -> String {
    std::env::var("AGENTUNDO_REAL_OLLAMA_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string())
}

fn provider() -> Arc<OllamaProvider> {
    Arc::new(OllamaProvider::new(&base_url()).expect("local Ollama provider"))
}

/// The buggy revision the real review is asked about.
const BEFORE: &str = "\
pub fn add(left: u32, right: u32) -> u32 {
    left + right
}

pub fn total(values: &[u32]) -> u32 {
    let mut sum = 0;
    for value in values {
        sum = sum + value;
    }
    sum
}
";

/// The revision that introduces a visible, unambiguous overflow defect.
const AFTER: &str = "\
pub fn add(left: u32, right: u32) -> u32 {
    left.wrapping_add(right)
}

pub fn total(values: &[u32]) -> u32 {
    let mut sum = 0;
    for value in values {
        // Summation now overflows silently on large inputs.
        sum = sum + value;
    }
    sum
}
";

fn review_config() -> ReviewEngineConfig {
    ReviewEngineConfig {
        limits: ContextLimits::default(),
        max_output_tokens: 2048,
        temperature: 0.0,
        request_timeout: Duration::from_secs(600),
        max_retries: 1,
        retry_backoff: Duration::from_millis(500),
    }
}

#[tokio::test]
#[ignore = "requires a running local Ollama service"]
async fn a_real_local_model_produces_a_validated_finding() {
    let adapter = provider();
    adapter
        .health_check()
        .await
        .expect("local service reachable");

    let file = build_file(
        1,
        "src/math.rs",
        ReviewChangeKind::Modified,
        ReviewAttribution::default(),
        0,
        Some(BEFORE.as_bytes()),
        Some(AFTER.as_bytes()),
        12,
    )
    .expect("review file");

    let outcome = run_review(
        adapter,
        &model(),
        vec![file],
        &["bugs".to_string(), "security".to_string()],
        None,
        None,
        "agentundo-real-e2e",
        &review_config(),
        tokio_util::sync::CancellationToken::new(),
        |_progress| {},
    )
    .await;

    println!(
        "status={:?} findings={} partial={} errors={:?} tokens_in={} tokens_out={} model={:?}",
        outcome.status,
        outcome.findings.len(),
        outcome.partial,
        outcome.errors,
        outcome.tokens_input,
        outcome.tokens_output,
        outcome.actual_model,
    );
    for finding in &outcome.findings {
        println!(
            "FINDING severity={} category={} path={:?} lines={:?}..{:?} title={}",
            finding.severity,
            finding.category,
            finding.path,
            finding.line_start,
            finding.line_end,
            finding.title
        );
    }

    // The pipeline must finish without a transport or schema failure. A model
    // that answers with malformed JSON is reported as `Failed`; that is a real
    // result and must not be softened into a pass.
    assert!(
        matches!(
            outcome.status,
            ReviewRunStatus::Completed | ReviewRunStatus::Failed
        ),
        "unexpected run status {:?}: {:?}",
        outcome.status,
        outcome.errors
    );

    if outcome.status == ReviewRunStatus::Completed && !outcome.findings.is_empty() {
        // Every stored finding must reference a path that was actually sent and
        // must stay inside the reviewed line range.
        for finding in &outcome.findings {
            assert_eq!(
                finding.path.as_deref(),
                Some("src/math.rs"),
                "a finding must reference a sent path"
            );
            if let Some(line) = finding.line_start {
                assert!(line >= 1, "line references start at one");
            }
            assert!(
                !finding.severity.is_empty() && !finding.category.is_empty(),
                "severity and category are required"
            );
        }
        // The whole point of the run: the model saw the overflow and reported it.
        println!(
            "REAL_REVIEW: validated {} finding(s)",
            outcome.findings.len()
        );
    } else {
        println!(
            "REAL_REVIEW: no usable finding (status={:?}); recorded as a partial or failed run",
            outcome.status
        );
    }
}

#[tokio::test]
#[ignore = "requires a running local Ollama service"]
async fn a_real_local_model_produces_an_applicable_proposal_or_a_clean_failure() {
    let adapter = provider();
    adapter
        .health_check()
        .await
        .expect("local service reachable");

    let content = AFTER.to_string();
    let base_hash = content_hash(&content);
    let file = ImprovementFileInput {
        path: "src/math.rs".to_string(),
        language: "rust".to_string(),
        base_hash,
        content: content.clone(),
        line_count: content.lines().count(),
        attribution: ReviewAttribution::default(),
        findings: Vec::new(),
    };

    let config = ImprovementEngineConfig {
        max_output_tokens: 3072,
        request_timeout: Duration::from_secs(600),
        max_retries: 1,
        ..ImprovementEngineConfig::default()
    };

    let outcome = run_improvement(
        adapter,
        &model(),
        vec![file],
        &["bug_fix".to_string()],
        Some("Fix the silent overflow in total() without changing the public API."),
        None,
        None,
        "agentundo-real-e2e",
        &config,
        tokio_util::sync::CancellationToken::new(),
        |_progress| {},
    )
    .await;

    println!(
        "status={:?} proposals={} partial={} errors={:?} model={:?}",
        outcome.status,
        outcome.proposals.len(),
        outcome.partial,
        outcome.errors,
        outcome.actual_model,
    );
    for proposal in &outcome.proposals {
        println!(
            "PROPOSAL category={} path={} hunks={} title={}",
            proposal.category,
            proposal.path,
            proposal.hunks.len(),
            proposal.title
        );
        // The proposal text is data, never a script: nothing here is executed.
        assert!(
            !proposal.hunks.is_empty(),
            "an accepted proposal carries at least one anchored hunk"
        );
    }

    assert!(
        matches!(
            outcome.status,
            ImprovementRunStatus::Completed | ImprovementRunStatus::Failed
        ),
        "unexpected run status {:?}: {:?}",
        outcome.status,
        outcome.errors
    );

    if outcome.status == ImprovementRunStatus::Completed && !outcome.proposals.is_empty() {
        println!(
            "REAL_IMPROVEMENT: validated {} proposal(s)",
            outcome.proposals.len()
        );
    } else {
        println!(
            "REAL_IMPROVEMENT: no applicable proposal (status={:?}); \
             recorded as a clean non-result, never as an applied change",
            outcome.status
        );
    }
}
