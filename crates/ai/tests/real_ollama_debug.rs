// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: real_ollama_debug.rs
// Author: Ahmet Kiremitci
// Description: Diagnostic harness printing the raw local-model answer

//! Prints the raw answer of the local model for the improvement prompt.
//!
//! This is a diagnostic tool, not an assertion suite: it exists so that a
//! "no proposal accepted" result can be attributed to the model or to the
//! parser instead of being guessed. Run it explicitly:
//!
//! ```text
//! AGENTUNDO_REAL_OLLAMA_MODEL=qwen3.8:27b cargo test -p agentundo-ai \
//!   --test real_ollama_debug -- --ignored --nocapture
//! ```

use std::sync::Arc;
use std::time::Duration;

use agentundo_ai::improvement::{
    build_improvement_file, content_hash, plan_batches, prompt::build_messages,
    prompt::ImprovementPromptInput, ImprovementFileInput, ImprovementLimits,
};
use agentundo_ai::provider::{ollama::OllamaProvider, AiProvider, CompletionRequest};
use agentundo_ai::review::ReviewAttribution;

const CONTENT: &str = "\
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

#[tokio::test]
#[ignore = "diagnostic only; requires a running local Ollama service"]
async fn print_the_raw_improvement_answer() {
    let model =
        std::env::var("AGENTUNDO_REAL_OLLAMA_MODEL").unwrap_or_else(|_| "qwen3.8:27b".into());
    let base_url = std::env::var("AGENTUNDO_REAL_OLLAMA_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:11434".into());

    let file = ImprovementFileInput {
        path: "src/math.rs".into(),
        language: "rust".into(),
        base_hash: content_hash(CONTENT),
        content: CONTENT.into(),
        line_count: CONTENT.lines().count(),
        attribution: ReviewAttribution::default(),
        findings: Vec::new(),
    };
    let _ = build_improvement_file;

    let context = plan_batches(vec![file], &ImprovementLimits::default());
    let batch = context.batches.first().expect("one batch").clone();
    let categories = vec!["bug_fix".to_string()];
    let messages = build_messages(
        &batch,
        &ImprovementPromptInput {
            project_name: "agentundo-real-e2e",
            categories: &categories,
            custom_instruction: Some(
                "Fix the silent overflow in total() without changing the public API.",
            ),
            profile_name: None,
            standards_excerpt: None,
        },
    );

    // Print the exact prompt so the parser failure can be attributed.
    for message in &messages {
        println!("=== {:?} ===\n{}", message.role, message.content);
    }

    let provider = Arc::new(OllamaProvider::new(&base_url).expect("provider"));
    let response = provider
        .complete(
            CompletionRequest {
                model: model.clone(),
                messages,
                temperature: Some(0.0),
                max_tokens: Some(3072),
                json_mode: true,
                stream: false,
            },
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect("completion");
    println!("=== RAW ANSWER ===\n{}", response.content);
    println!("=== DONE reason={:?} ===", response.finish_reason);
}

// Keeps the timeout import used when the harness is edited during diagnosis.
#[allow(dead_code)]
const _TIMEOUT: Duration = Duration::from_secs(600);
