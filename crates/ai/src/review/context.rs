// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: context.rs
// Author: Ahmet Kiremitci
// Description: Review context builder: diffs, metadata, token budgeting and batching

//! Builds the bounded review context sent to a model.
//!
//! A review never sends the whole project. It receives the recorded snapshots
//! of the selected change sets, turns each pair into diff hunks, keeps the
//! surrounding context the diff already carries, and splits the result into
//! token-bounded batches. Anything dropped for size is reported as an omission
//! so the user can see that the model did not see the full picture.

use agentundo_diff::generate_hunks;
use serde::{Deserialize, Serialize};

/// Maximum bytes of a file that are decoded for a review.
///
/// A larger file is reported as unsupported instead of being truncated into a
/// diff that would look complete but silently lose content.
pub const MAX_DECODED_FILE_BYTES: usize = 512 * 1024;

/// Default limits for one review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextLimits {
    /// Maximum number of files considered in one review.
    pub max_files: usize,
    /// Maximum number of batches a review may produce.
    pub max_batches: usize,
    /// Estimated token budget for one batch.
    pub max_tokens_per_batch: usize,
    /// Context lines the diff generator keeps on each side.
    pub context_lines: usize,
}

impl Default for ContextLimits {
    fn default() -> Self {
        Self {
            max_files: 200,
            max_batches: 24,
            max_tokens_per_batch: 12_000,
            context_lines: 3,
        }
    }
}

/// How a file changed in the recorded operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewChangeKind {
    /// The file was created.
    Created,
    /// The file was modified.
    Modified,
    /// The file was deleted.
    Deleted,
}

impl ReviewChangeKind {
    /// Maps a stored change kind to the review vocabulary.
    pub fn from_stored(value: &str) -> Self {
        match value {
            "created" => Self::Created,
            "deleted" => Self::Deleted,
            _ => Self::Modified,
        }
    }

    /// Stable identifier used in prompts and persisted context.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Modified => "modified",
            Self::Deleted => "deleted",
        }
    }
}

/// Attribution recorded with the change set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewAttribution {
    /// Tool that produced the change.
    pub tool: Option<String>,
    /// Effective agent, when one is known.
    pub agent: Option<String>,
    /// Tool instance identifier.
    pub instance: Option<String>,
    /// Provider recorded for the model that wrote the change.
    pub provider: Option<String>,
    /// Router recorded for the change.
    pub router: Option<String>,
    /// Model that wrote the change. This is never the reviewing model.
    pub model: Option<String>,
    /// Session that produced the change.
    pub session: Option<String>,
    /// Task reference of the session.
    pub task_ref: Option<String>,
}

/// One selected hunk of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewHunk {
    /// Index inside the file diff, starting at zero.
    pub index: usize,
    /// 1-based first line of the changed region in the old file.
    pub old_start: usize,
    /// 1-based first line of the changed region in the new file.
    pub new_start: usize,
    /// Removed lines without terminators.
    pub removed: Vec<String>,
    /// Added lines without terminators.
    pub added: Vec<String>,
    /// Unchanged lines before the change.
    pub context_before: Vec<String>,
    /// Unchanged lines after the change.
    pub context_after: Vec<String>,
}

/// One file prepared for review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFileInput {
    /// Recorded change set.
    pub change_set_id: i64,
    /// Project-relative portable path.
    pub path: String,
    /// Detected or inferred language label.
    pub language: String,
    /// How the file changed.
    pub change_kind: ReviewChangeKind,
    /// Number of lines in the reviewed revision (after, or before for a deletion).
    pub line_count: usize,
    /// Attribution of the change set.
    pub attribution: ReviewAttribution,
    /// Recorded change time in Unix milliseconds.
    pub created_at: i64,
    /// All diff hunks of the file.
    pub hunks: Vec<ReviewHunk>,
}

/// A file the context builder had to leave out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OmittedContext {
    /// File the omission belongs to.
    pub path: String,
    /// Human readable reason.
    pub reason: String,
}

/// One token-bounded batch of files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewBatch {
    /// Zero-based batch index.
    pub index: usize,
    /// Files and hunks sent in this batch.
    pub files: Vec<ReviewFileInput>,
    /// Conservative estimated prompt tokens for this batch.
    pub estimated_tokens: usize,
}

/// Result of preparing a review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewContext {
    /// Non-empty batches in order.
    pub batches: Vec<ReviewBatch>,
    /// Context that will not be sent.
    pub omitted: Vec<OmittedContext>,
    /// Conservative estimated input tokens over all batches.
    pub estimated_tokens: usize,
}

/// Builds a stable fingerprint of a review selection.
///
/// The fingerprint covers the selected change sets, reviewed paths, content
/// hashes and categories, so the same selection reviewed with another model
/// shares it while a changed file produces a different one.
pub fn selection_fingerprint(parts: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update([0u8]);
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Returns a conservative token estimate for text.
///
/// Four characters per token is the usual rough upper bound for code; it is
/// deliberately not presented as a measured value.
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4).max(1)
}

/// Detects content that must not be decoded as text.
pub fn is_binary(bytes: &[u8]) -> bool {
    let window = &bytes[..bytes.len().min(8192)];
    window.contains(&0)
}

/// Returns a language label from the file extension.
pub fn language_for_path(path: &str) -> String {
    let extension = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let language = match extension.as_str() {
        "rs" => "Rust",
        "ts" | "tsx" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "py" => "Python",
        "go" => "Go",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "swift" => "Swift",
        "c" | "h" => "C",
        "cc" | "cpp" | "hpp" => "C++",
        "cs" => "C#",
        "rb" => "Ruby",
        "php" => "PHP",
        "sql" => "SQL",
        "sh" | "bash" | "zsh" => "Shell",
        "toml" => "TOML",
        "yaml" | "yml" => "YAML",
        "json" | "jsonc" => "JSON",
        "md" => "Markdown",
        "html" => "HTML",
        "css" | "scss" => "CSS",
        _ => "Plain text",
    };
    language.to_string()
}

fn display_lines(lines: &[Vec<u8>]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            String::from_utf8_lossy(line)
                .trim_end_matches(['\r', '\n'])
                .to_string()
        })
        .collect()
}

/// Builds the review view of one file from its snapshots.
///
/// Returns `Err(reason)` when the content cannot be reviewed faithfully: a
/// binary file, an oversized file, or a diff the diff engine rejects. The caller
/// records the reason as omitted context.
#[allow(clippy::too_many_arguments)]
pub fn build_file(
    change_set_id: i64,
    path: &str,
    change_kind: ReviewChangeKind,
    attribution: ReviewAttribution,
    created_at: i64,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
    context_lines: usize,
) -> Result<ReviewFileInput, String> {
    let before = before.unwrap_or(&[]);
    let after = after.unwrap_or(&[]);
    if before.len() > MAX_DECODED_FILE_BYTES || after.len() > MAX_DECODED_FILE_BYTES {
        return Err(format!(
            "file is larger than the {MAX_DECODED_FILE_BYTES} byte review limit"
        ));
    }
    if is_binary(before) || is_binary(after) {
        return Err("binary content is not reviewed".to_string());
    }
    let hunks = generate_hunks(before, after)
        .map_err(|error| format!("diff could not be generated: {error}"))?;
    let hunks = hunks
        .into_iter()
        .enumerate()
        .map(|(index, hunk)| ReviewHunk {
            index,
            old_start: hunk.change_range.start + 1,
            new_start: hunk.change_range.start + hunk.after_lines.len() + 1,
            removed: display_lines(&hunk.before_lines),
            added: display_lines(&hunk.after_lines),
            context_before: display_lines(&hunk.context_before),
            context_after: display_lines(&hunk.context_after),
        })
        .collect::<Vec<_>>();
    let _ = context_lines;
    let reviewed_revision = match change_kind {
        ReviewChangeKind::Deleted => before,
        _ => after,
    };
    let line_count = reviewed_revision
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + usize::from(!reviewed_revision.is_empty() && !reviewed_revision.ends_with(b"\n"));
    Ok(ReviewFileInput {
        change_set_id,
        path: path.to_string(),
        language: language_for_path(path),
        change_kind,
        line_count,
        attribution,
        created_at,
        hunks,
    })
}

/// Renders one file as the text a model sees.
///
/// The rendering is deterministic and contains no instruction: it is data, and
/// the system prompt states that explicitly.
pub fn render_file(file: &ReviewFileInput) -> String {
    let mut text = String::new();
    text.push_str(&format!(
        "FILE: {}\nLANGUAGE: {}\nCHANGE: {}\nCHANGE SET: {}\nLINES: {}\n",
        file.path,
        file.language,
        file.change_kind.as_str(),
        file.change_set_id,
        file.line_count
    ));
    let attribution = &file.attribution;
    let mut parts = Vec::new();
    if let Some(tool) = &attribution.tool {
        parts.push(format!("tool={tool}"));
    }
    if let Some(agent) = &attribution.agent {
        parts.push(format!("agent={agent}"));
    }
    if let Some(provider) = &attribution.provider {
        parts.push(format!("provider={provider}"));
    }
    if let Some(model) = &attribution.model {
        parts.push(format!("written by model={model}"));
    }
    if let Some(session) = &attribution.session {
        parts.push(format!("session={session}"));
    }
    if !parts.is_empty() {
        text.push_str(&format!("SOURCE: {}\n", parts.join(", ")));
    }
    if file.hunks.is_empty() {
        text.push_str("No textual change recorded for this file.\n");
    }
    for hunk in &file.hunks {
        text.push_str(&format!(
            "HUNK {} (old line {})\n",
            hunk.index, hunk.old_start
        ));
        for line in &hunk.context_before {
            text.push_str(&format!("  {line}\n"));
        }
        for line in &hunk.removed {
            text.push_str(&format!("- {line}\n"));
        }
        for line in &hunk.added {
            text.push_str(&format!("+ {line}\n"));
        }
        for line in &hunk.context_after {
            text.push_str(&format!("  {line}\n"));
        }
    }
    text
}

/// Estimates the tokens one file contributes to a prompt.
pub fn file_tokens(file: &ReviewFileInput) -> usize {
    estimate_tokens(&render_file(file))
}

fn trim_file_to_budget(file: &ReviewFileInput, max_tokens: usize) -> (ReviewFileInput, bool) {
    let mut candidate = file.clone();
    let mut trimmed = false;
    while !candidate.hunks.is_empty() && file_tokens(&candidate) > max_tokens {
        candidate.hunks.pop();
        trimmed = true;
    }
    (candidate, trimmed)
}

/// Splits prepared files into token-bounded batches.
///
/// A file whose hunks alone exceed the batch budget is trimmed hunk by hunk and
/// reported as omitted context; the remaining hunks are still reviewed. Files
/// are never silently split across batches, so one finding always points at one
/// complete file view.
pub fn plan_batches(files: Vec<ReviewFileInput>, limits: &ContextLimits) -> ReviewContext {
    let mut batches: Vec<ReviewBatch> = Vec::new();
    let mut omitted = Vec::new();
    let mut current: Vec<ReviewFileInput> = Vec::new();
    let mut current_tokens = 0usize;

    for (position, file) in files.into_iter().enumerate() {
        if position >= limits.max_files {
            omitted.push(OmittedContext {
                path: file.path,
                reason: format!(
                    "the review covers at most {} files; this file was not sent",
                    limits.max_files
                ),
            });
            continue;
        }
        let (file, trimmed) = trim_file_to_budget(&file, limits.max_tokens_per_batch);
        if trimmed {
            omitted.push(OmittedContext {
                path: file.path.clone(),
                reason: "some trailing hunks were omitted to fit the token budget".to_string(),
            });
        }
        if file.hunks.is_empty() && file.change_kind != ReviewChangeKind::Deleted {
            omitted.push(OmittedContext {
                path: file.path,
                reason: "no hunk fits the token budget".to_string(),
            });
            continue;
        }
        let tokens = file_tokens(&file);
        if !current.is_empty() && current_tokens + tokens > limits.max_tokens_per_batch {
            batches.push(ReviewBatch {
                index: batches.len(),
                files: std::mem::take(&mut current),
                estimated_tokens: current_tokens,
            });
            current_tokens = 0;
        }
        current_tokens += tokens;
        current.push(file);
    }
    if !current.is_empty() {
        batches.push(ReviewBatch {
            index: batches.len(),
            files: current,
            estimated_tokens: current_tokens,
        });
    }

    if batches.len() > limits.max_batches {
        let dropped = batches.split_off(limits.max_batches);
        for batch in dropped {
            for file in batch.files {
                omitted.push(OmittedContext {
                    path: file.path,
                    reason: format!(
                        "the review produces at most {} batches; this file was not sent",
                        limits.max_batches
                    ),
                });
            }
        }
    }

    let estimated_tokens = batches.iter().map(|batch| batch.estimated_tokens).sum();
    ReviewContext {
        batches,
        omitted,
        estimated_tokens,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, before: &str, after: &str) -> ReviewFileInput {
        build_file(
            1,
            path,
            ReviewChangeKind::Modified,
            ReviewAttribution::default(),
            0,
            Some(before.as_bytes()),
            Some(after.as_bytes()),
            3,
        )
        .expect("diff")
    }

    #[test]
    fn diff_hunks_carry_removed_and_added_lines() {
        let file = file(
            "src/lib.rs",
            "fn main() {\n    old();\n}\n",
            "fn main() {\n    new();\n}\n",
        );
        assert_eq!(file.language, "Rust");
        assert_eq!(file.hunks.len(), 1);
        assert_eq!(file.hunks[0].removed, vec!["    old();"]);
        assert_eq!(file.hunks[0].added, vec!["    new();"]);
        assert_eq!(file.hunks[0].context_before.len(), 1);
    }

    #[test]
    fn binary_and_oversized_content_are_refused() {
        let binary = build_file(
            1,
            "bin",
            ReviewChangeKind::Modified,
            ReviewAttribution::default(),
            0,
            Some(&[0u8, 1, 2]),
            Some(&[0u8, 1, 3]),
            3,
        );
        assert!(binary.unwrap_err().contains("binary"));

        let oversized = vec![b'a'; MAX_DECODED_FILE_BYTES + 1];
        let refused = build_file(
            1,
            "big.txt",
            ReviewChangeKind::Modified,
            ReviewAttribution::default(),
            0,
            Some(&oversized),
            Some(b"small"),
            3,
        );
        assert!(refused.unwrap_err().contains("review limit"));
    }

    #[test]
    fn batching_respects_the_token_budget_and_reports_omissions() {
        let one = file("a.rs", "a\n", "b\n");
        let two = file("b.rs", "c\n", "d\n");
        let limits = ContextLimits {
            max_files: 1,
            max_batches: 10,
            max_tokens_per_batch: 10_000,
            context_lines: 3,
        };
        let context = plan_batches(vec![one, two], &limits);
        assert_eq!(context.batches.len(), 1);
        assert_eq!(context.omitted.len(), 1);
        assert!(context.omitted[0].reason.contains("at most 1 files"));
    }

    #[test]
    fn identical_content_produces_an_empty_file() {
        let file = file("same.rs", "same\n", "same\n");
        assert!(file.hunks.is_empty());
    }

    #[test]
    fn language_detection_handles_unknown_extensions() {
        assert_eq!(language_for_path("README"), "Plain text");
        assert_eq!(language_for_path("a/b.tsx"), "TypeScript");
    }
}
