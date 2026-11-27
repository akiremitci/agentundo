// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: context.rs
// Author: Ahmet Kiremitci
// Description: Bounded context builder for code improvement requests

//! Context of one code improvement request.
//!
//! The improvement model needs the current content of the files it may change,
//! not only a diff: a proposal is anchored to the exact bytes the user
//! previewed. The builder therefore sends the selected files, bounded by a byte
//! limit and a token budget, and reports every omission. It never sends the
//! whole project.

use serde::{Deserialize, Serialize};

use crate::review::context::{estimate_tokens, is_binary, language_for_path, ReviewAttribution};

/// Largest file the improvement context will include.
pub const MAX_FILE_BYTES: usize = 512 * 1024;

/// Bounds of one improvement request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementLimits {
    /// Maximum number of files in one request.
    pub max_files: usize,
    /// Estimated prompt token budget of one batch.
    pub max_tokens_per_batch: usize,
}

impl Default for ImprovementLimits {
    fn default() -> Self {
        Self {
            max_files: 40,
            max_tokens_per_batch: 12_000,
        }
    }
}

/// One review finding handed to the improvement model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementFinding {
    /// Finding identifier.
    pub id: i64,
    /// Severity label.
    pub severity: String,
    /// Category label.
    pub category: String,
    /// Short title.
    pub title: String,
    /// Full description.
    pub description: String,
    /// Referenced path.
    pub path: Option<String>,
    /// Referenced line range.
    pub line_start: Option<i64>,
    /// End of the referenced line range.
    pub line_end: Option<i64>,
    /// Model suggestion, if any.
    pub suggested_fix: Option<String>,
}

/// One file prepared for improvement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementFileInput {
    /// Project-relative portable path.
    pub path: String,
    /// Detected language label.
    pub language: String,
    /// Content hash the proposal must be anchored to.
    pub base_hash: String,
    /// Exact current content.
    pub content: String,
    /// Number of lines in the content.
    pub line_count: usize,
    /// Attribution of the last recorded change, when known.
    pub attribution: ReviewAttribution,
    /// Findings that point at this file.
    pub findings: Vec<ImprovementFinding>,
}

/// A file or hunk the builder had to leave out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OmittedContext {
    /// Path the omission belongs to.
    pub path: String,
    /// Human readable reason.
    pub reason: String,
}

/// One token-bounded batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementBatch {
    /// Zero-based index.
    pub index: usize,
    /// Files sent in this batch.
    pub files: Vec<ImprovementFileInput>,
    /// Conservative token estimate of this batch.
    pub estimated_tokens: usize,
}

/// Result of preparing an improvement request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImprovementContext {
    /// Non-empty batches.
    pub batches: Vec<ImprovementBatch>,
    /// Context that will not be sent.
    pub omitted: Vec<OmittedContext>,
    /// Conservative total token estimate.
    pub estimated_tokens: usize,
}

impl ImprovementContext {
    /// Every file that will be sent, in batch order.
    pub fn files(&self) -> Vec<&ImprovementFileInput> {
        self.batches
            .iter()
            .flat_map(|batch| batch.files.iter())
            .collect()
    }
}

/// Builds one improvement file from the exact current content.
///
/// Binary, empty and oversized content is refused with a reason instead of
/// being sent and then producing an unapplicable proposal.
pub fn build_improvement_file(
    path: &str,
    base_hash: &str,
    bytes: &[u8],
    attribution: ReviewAttribution,
    findings: Vec<ImprovementFinding>,
) -> Result<ImprovementFileInput, String> {
    if bytes.is_empty() {
        return Err("the file is empty".to_string());
    }
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!(
            "the file is larger than the {MAX_FILE_BYTES} byte improvement limit"
        ));
    }
    if is_binary(bytes) {
        return Err("binary content cannot be improved".to_string());
    }
    let content = String::from_utf8(bytes.to_vec())
        .map_err(|_| "the file is not valid UTF-8 and cannot be improved".to_string())?;
    let line_count = content.lines().count();
    Ok(ImprovementFileInput {
        path: path.to_string(),
        language: language_for_path(path),
        base_hash: base_hash.to_string(),
        content,
        line_count,
        attribution,
        findings,
    })
}

/// Renders one file for the prompt with its exact line numbers.
pub fn render_file(file: &ImprovementFileInput) -> String {
    let mut rendered = String::new();
    rendered.push_str(&format!(
        "path: {}\nlanguage: {}\nbase hash: {}\n",
        file.path, file.language, file.base_hash
    ));
    if let Some(tool) = &file.attribution.tool {
        rendered.push_str(&format!("last recorded tool: {tool}\n"));
    }
    if let Some(model) = &file.attribution.model {
        rendered.push_str(&format!("last recorded model: {model}\n"));
    }
    rendered.push_str("content (1-based line numbers):\n");
    for (index, line) in file.content.lines().enumerate() {
        rendered.push_str(&format!("{:>6}: {line}\n", index + 1));
    }
    rendered
}

/// Approximate prompt tokens of one file.
pub fn file_tokens(file: &ImprovementFileInput) -> usize {
    let mut total = estimate_tokens(&render_file(file));
    for finding in &file.findings {
        total += estimate_tokens(&finding.title) + estimate_tokens(&finding.description);
    }
    total
}

/// Splits files into token-bounded batches and records every omission.
pub fn plan_batches(
    files: Vec<ImprovementFileInput>,
    limits: &ImprovementLimits,
) -> ImprovementContext {
    let mut omitted = Vec::new();
    let mut batches: Vec<ImprovementBatch> = Vec::new();
    let mut current: Vec<ImprovementFileInput> = Vec::new();
    let mut current_tokens = 0usize;
    let mut total_tokens = 0usize;

    for (position, file) in files.into_iter().enumerate() {
        if position >= limits.max_files {
            omitted.push(OmittedContext {
                path: file.path,
                reason: format!(
                    "an improvement request covers at most {} files; this file was not sent",
                    limits.max_files
                ),
            });
            continue;
        }
        let tokens = file_tokens(&file);
        if tokens > limits.max_tokens_per_batch {
            omitted.push(OmittedContext {
                path: file.path,
                reason: format!(
                    "the file needs about {tokens} tokens, more than the {} token batch budget",
                    limits.max_tokens_per_batch
                ),
            });
            continue;
        }
        if !current.is_empty() && current_tokens + tokens > limits.max_tokens_per_batch {
            total_tokens += current_tokens;
            batches.push(ImprovementBatch {
                index: batches.len(),
                files: std::mem::take(&mut current),
                estimated_tokens: current_tokens,
            });
            current_tokens = 0;
        }
        current.push(file);
        current_tokens += tokens;
    }

    if !current.is_empty() {
        total_tokens += current_tokens;
        batches.push(ImprovementBatch {
            index: batches.len(),
            files: current,
            estimated_tokens: current_tokens,
        });
    }

    ImprovementContext {
        batches,
        omitted,
        estimated_tokens: total_tokens,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, content: &str) -> ImprovementFileInput {
        build_improvement_file(
            path,
            "base",
            content.as_bytes(),
            ReviewAttribution::default(),
            Vec::new(),
        )
        .expect("valid file")
    }

    #[test]
    fn binary_and_oversized_content_are_refused() {
        assert!(build_improvement_file(
            "a.rs",
            "base",
            &[0u8, 159, 146, 150],
            ReviewAttribution::default(),
            Vec::new(),
        )
        .is_err());
        let big = vec![b'a'; MAX_FILE_BYTES + 1];
        assert!(build_improvement_file(
            "a.rs",
            "base",
            &big,
            ReviewAttribution::default(),
            Vec::new(),
        )
        .is_err());
    }

    #[test]
    fn batching_respects_the_file_and_token_limits() {
        let files = vec![file("a.rs", "fn a() {}\n"), file("b.rs", "fn b() {}\n")];
        let context = plan_batches(
            files,
            &ImprovementLimits {
                max_files: 1,
                max_tokens_per_batch: 12_000,
            },
        );
        assert_eq!(context.batches.len(), 1);
        assert_eq!(context.omitted.len(), 1);
        assert_eq!(context.omitted[0].path, "b.rs");
    }

    #[test]
    fn rendering_keeps_exact_line_numbers() {
        let rendered = render_file(&file("a.rs", "one\ntwo\n"));
        assert!(rendered.contains("     1: one"));
        assert!(rendered.contains("     2: two"));
    }
}
