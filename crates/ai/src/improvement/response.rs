// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: response.rs
// Author: Ahmet Kiremitci
// Description: Structured improvement proposal parsing and validation

//! Parsing of a model answer into validated improvement proposals.
//!
//! A model answer is untrusted data. It is parsed as JSON, never executed. A
//! proposal is accepted only when its path was sent, its hunks anchor exactly
//! once in the supplied base content, and the resulting content differs from
//! the base. Everything else becomes a warning, so a malformed answer cannot
//! turn into a claimed improvement.

use agentundo_diff::{apply_text_hunks, TextHunk};
use serde::{Deserialize, Serialize};

use crate::improvement::context::ImprovementFileInput;
use crate::review::secret::redact;

/// Improvement categories accepted by the schema.
pub const IMPROVEMENT_CATEGORIES: &[&str] = &[
    "bug_fix",
    "security",
    "performance",
    "refactoring",
    "quality",
    "maintainability",
    "architecture",
    "error_handling",
    "resource_management",
    "concurrency",
    "database_safety",
    "standards",
    "tests",
    "custom",
];

/// Risk levels accepted by the schema.
pub const RISK_LEVELS: &[&str] = &["low", "medium", "high"];

/// One validated proposal draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalDraft {
    /// Project-relative path.
    pub path: String,
    /// Improvement category.
    pub category: String,
    /// Short title.
    pub title: String,
    /// Explanation.
    pub explanation: String,
    /// What improves.
    pub expected_improvement: Option<String>,
    /// Risk level.
    pub risk_level: String,
    /// Anchored hunks.
    pub hunks: Vec<TextHunk>,
    /// Unified-style diff text.
    pub diff_text: String,
    /// Content hash the proposal was anchored to.
    pub base_hash: String,
    /// Content hash after the proposal.
    pub proposed_hash: String,
    /// Resulting content.
    pub content_after: String,
}

/// Parsed answer.
#[derive(Debug, Clone, Default)]
pub struct ParseOutcome {
    /// Accepted proposals.
    pub proposals: Vec<ProposalDraft>,
    /// Rejections and normalisation notes.
    pub warnings: Vec<String>,
    /// Proposals the model returned.
    pub raw_count: usize,
}

#[derive(Debug, Deserialize)]
struct WireAnswer {
    #[serde(default)]
    proposals: Vec<WireProposal>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireProposal {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    explanation: Option<String>,
    #[serde(default, alias = "expected_improvement", alias = "expectedBenefit")]
    expected_improvement: Option<String>,
    #[serde(default, alias = "risk_level", alias = "risk")]
    risk_level: Option<String>,
    #[serde(default)]
    hunks: Vec<WireHunk>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireHunk {
    #[serde(default)]
    removed: Vec<String>,
    #[serde(default)]
    added: Vec<String>,
    #[serde(default, alias = "context_before", alias = "before")]
    context_before: Vec<String>,
    #[serde(default, alias = "context_after", alias = "after")]
    context_after: Vec<String>,
}

/// Extracts the JSON object from an answer that may be fenced.
fn extract_json(answer: &str) -> Option<&str> {
    let trimmed = answer.trim();
    if let Some(start) = trimmed.find("```") {
        let after = &trimmed[start + 3..];
        let after = after.strip_prefix("json").unwrap_or(after);
        let end = after.find("```")?;
        return Some(after[..end].trim());
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    (end > start).then(|| &trimmed[start..=end])
}

/// Returns the content hash used to identify a proposal base and result.
pub fn content_hash(content: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn normalize_category(value: &str) -> Option<&'static str> {
    let lower = value.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let lower = lower.trim_end_matches('s');
    IMPROVEMENT_CATEGORIES
        .iter()
        .find(|candidate| **candidate == lower)
        .copied()
        .or(match lower {
            "bug" | "bugs" | "fix" => Some("bug_fix"),
            "test" => Some("tests"),
            "database" | "transaction" => Some("database_safety"),
            "resource" | "leak" => Some("resource_management"),
            "error" => Some("error_handling"),
            _ => None,
        })
}

/// Flattens one hunk line array into single lines.
///
/// Models frequently put several source lines into one array element, either
/// because the prompt asked for a block or because the answer was formatted
/// with escaped newlines. A raw multi-line element can never match a single
/// line of the base content, so such a proposal was silently rejected even
/// though it was valid.
///
/// Splitting on the line terminator is safe: anchoring still requires an exact,
/// unique match of every resulting line, so a wrong split fails closed exactly
/// like a wrong line would. A single trailing terminator is dropped because it
/// only marks the end of the element and does not describe an extra blank line.
fn flatten_lines(value: Vec<String>) -> Vec<String> {
    let mut lines = Vec::with_capacity(value.len());
    for element in value {
        if !element.contains('\n') {
            lines.push(element);
            continue;
        }
        let mut parts: Vec<&str> = element.split('\n').collect();
        if element.ends_with('\n') {
            parts.pop();
        }
        lines.extend(parts.into_iter().map(ToString::to_string));
    }
    lines
}

fn normalize_risk(value: Option<&str>) -> &'static str {
    match value.map(|value| value.trim().to_ascii_lowercase()) {
        Some(value) if value == "low" => "low",
        Some(value) if value == "high" => "high",
        _ => "medium",
    }
}

fn render_diff(path: &str, hunks: &[TextHunk]) -> String {
    let mut diff = format!("--- a/{path}\n+++ b/{path}\n");
    for hunk in hunks {
        diff.push_str("@@\n");
        for line in &hunk.context_before {
            diff.push_str(&format!(" {line}\n"));
        }
        for line in &hunk.removed {
            diff.push_str(&format!("-{line}\n"));
        }
        for line in &hunk.added {
            diff.push_str(&format!("+{line}\n"));
        }
        for line in &hunk.context_after {
            diff.push_str(&format!(" {line}\n"));
        }
    }
    diff
}

/// Parses and validates a model answer against the files it was shown.
pub fn parse_answer(answer: &str, files: &[ImprovementFileInput], model: &str) -> ParseOutcome {
    let mut outcome = ParseOutcome::default();
    let Some(json) = extract_json(answer) else {
        outcome
            .warnings
            .push("the answer contained no JSON object; no proposal was accepted".to_string());
        return outcome;
    };
    let parsed: WireAnswer = match serde_json::from_str(json) {
        Ok(parsed) => parsed,
        Err(error) => {
            outcome
                .warnings
                .push(format!("the answer is not valid JSON: {error}"));
            return outcome;
        }
    };
    outcome.raw_count = parsed.proposals.len();

    for (index, wire) in parsed.proposals.into_iter().enumerate() {
        let label = wire
            .title
            .as_deref()
            .map(|title| format!("proposal {} ({title})", index + 1))
            .unwrap_or_else(|| format!("proposal {}", index + 1));
        let Some(path) = wire
            .path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        else {
            outcome
                .warnings
                .push(format!("{label} has no path and was rejected"));
            continue;
        };
        let Some(file) = files.iter().find(|file| file.path == path) else {
            // A fabricated or out-of-scope path is rejected; it is never
            // created on disk.
            outcome.warnings.push(format!(
                "{label} references {path}, which was not sent, and was rejected"
            ));
            continue;
        };
        let Some(category) = wire.category.as_deref().and_then(normalize_category) else {
            outcome
                .warnings
                .push(format!("{label} has an unknown category and was rejected"));
            continue;
        };
        let title = wire.title.as_deref().map(str::trim).unwrap_or("");
        let explanation = wire.explanation.as_deref().map(str::trim).unwrap_or("");
        if title.is_empty() || explanation.is_empty() {
            outcome.warnings.push(format!(
                "{label} has no title or explanation and was rejected"
            ));
            continue;
        }
        if wire.hunks.is_empty() {
            outcome
                .warnings
                .push(format!("{label} contains no hunk and was rejected"));
            continue;
        }
        let hunks: Vec<TextHunk> = wire
            .hunks
            .into_iter()
            .map(|hunk| TextHunk {
                removed: flatten_lines(hunk.removed),
                added: flatten_lines(hunk.added),
                context_before: flatten_lines(hunk.context_before),
                context_after: flatten_lines(hunk.context_after),
            })
            .collect();
        let content_after = match apply_text_hunks(&file.content, &hunks) {
            Ok(content) => content,
            Err(error) => {
                outcome.warnings.push(format!(
                    "{label} cannot be anchored to {path} and was rejected: {error}"
                ));
                continue;
            }
        };
        if content_after == file.content {
            outcome
                .warnings
                .push(format!("{label} does not change {path} and was rejected"));
            continue;
        }
        let base_hash = content_hash(&file.content);
        if base_hash != file.base_hash {
            outcome.warnings.push(format!(
                "{label} was anchored to a stale copy of {path} and was rejected"
            ));
            continue;
        }
        let proposed_hash = content_hash(&content_after);
        if outcome
            .proposals
            .iter()
            .any(|proposal| proposal.path == path && proposal.proposed_hash == proposed_hash)
        {
            outcome.warnings.push(format!(
                "{label} duplicates an earlier proposal and was collapsed"
            ));
            continue;
        }
        outcome.proposals.push(ProposalDraft {
            path: path.to_string(),
            category: category.to_string(),
            title: redact(title).text,
            explanation: redact(explanation).text,
            expected_improvement: wire
                .expected_improvement
                .as_deref()
                .map(|value| redact(value).text)
                .filter(|value| !value.trim().is_empty()),
            risk_level: normalize_risk(wire.risk_level.as_deref()).to_string(),
            diff_text: redact(&render_diff(path, &hunks)).text,
            hunks,
            base_hash,
            proposed_hash,
            content_after,
        });
    }

    if outcome.proposals.is_empty() && outcome.warnings.is_empty() {
        outcome
            .warnings
            .push(format!("{model} returned no proposal"));
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::improvement::context::build_improvement_file;
    use crate::review::context::ReviewAttribution;

    fn file() -> ImprovementFileInput {
        let content = "fn read() {\n    let value = 1;\n    value\n}\n";
        build_improvement_file(
            "src/lib.rs",
            &content_hash(content),
            content.as_bytes(),
            ReviewAttribution::default(),
            Vec::new(),
        )
        .expect("file")
    }

    fn answer(path: &str) -> String {
        format!(
            "{{\"proposals\":[{{\"path\":\"{path}\",\"category\":\"bug_fix\",\
\"title\":\"Use checked access\",\"explanation\":\"Avoids a panic\",\
\"riskLevel\":\"low\",\"hunks\":[{{\"removed\":[\"    let value = 1;\"],\
\"added\":[\"    let value = 1_i64;\"],\
\"contextBefore\":[\"fn read() {{\"],\"contextAfter\":[\"    value\"]}}]}}]}}"
        )
    }

    #[test]
    fn a_valid_proposal_is_anchored_and_hashed() {
        let parsed = parse_answer(&answer("src/lib.rs"), &[file()], "model");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.proposals.len(), 1);
        let proposal = &parsed.proposals[0];
        assert_eq!(proposal.category, "bug_fix");
        assert_eq!(proposal.risk_level, "low");
        assert!(proposal.content_after.contains("1_i64"));
        assert_eq!(
            proposal.proposed_hash,
            content_hash(&proposal.content_after)
        );
    }

    #[test]
    fn a_fabricated_path_is_rejected() {
        let parsed = parse_answer(&answer("src/other.rs"), &[file()], "model");
        assert!(parsed.proposals.is_empty());
        assert!(parsed.warnings[0].contains("was not sent"));
    }

    #[test]
    fn malformed_answers_produce_warnings_not_proposals() {
        let parsed = parse_answer("not json", &[file()], "model");
        assert!(parsed.proposals.is_empty());
        assert!(!parsed.warnings.is_empty());
        let parsed = parse_answer("{\"proposals\":[]}", &[file()], "model");
        assert!(parsed.proposals.is_empty());
    }

    #[test]
    fn a_hunk_that_does_not_anchor_is_rejected() {
        let bad = answer("src/lib.rs").replace("let value = 1;", "let value = 99;");
        let parsed = parse_answer(&bad, &[file()], "model");
        assert!(parsed.proposals.is_empty());
        assert!(parsed.warnings[0].contains("cannot be anchored"));
    }

    #[test]
    fn secrets_in_a_proposal_are_redacted() {
        let secret =
            answer("src/lib.rs").replace("Avoids a panic", "token sk-abcdefghijklmnopqrstuvwx");
        let parsed = parse_answer(&secret, &[file()], "model");
        assert_eq!(parsed.proposals.len(), 1);
        assert!(!parsed.proposals[0]
            .explanation
            .contains("sk-abcdefghijklmnopqrstuvwx"));
    }

    #[test]
    fn a_multi_line_hunk_element_is_split_and_anchored() {
        // Real models regularly put several source lines into one array element.
        // Such an answer must be applied, not silently rejected.
        let content = "fn read() {\n    let value = 1;\n    println!(\"{value}\");\n    value\n}\n";
        let file = build_improvement_file(
            "src/lib.rs",
            &content_hash(content),
            content.as_bytes(),
            ReviewAttribution::default(),
            Vec::new(),
        )
        .expect("file");
        let multiline = "{\"proposals\":[{\"path\":\"src/lib.rs\",\"category\":\"bug_fix\",\
\"title\":\"Keep the value\",\"explanation\":\"Prints before returning\",\"riskLevel\":\"low\",\
\"hunks\":[{\"removed\":[\"    let value = 1;\\n    println!(\\\"{value}\\\");\"],\
\"added\":[\"    let value = 1;\\n    println!(\\\"value={value}\\\");\"],\
\"contextBefore\":[\"fn read() {\"],\"contextAfter\":[\"    value\"]}]}]}";
        let parsed = parse_answer(multiline, &[file], "model");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.proposals.len(), 1);
        let proposal = &parsed.proposals[0];
        assert_eq!(proposal.hunks[0].removed.len(), 2);
        assert_eq!(proposal.hunks[0].added.len(), 2);
        assert!(proposal.content_after.contains("value={value}"));
    }

    #[test]
    fn a_multi_line_element_still_fails_closed_when_it_does_not_match() {
        // Splitting must not weaken the exact anchor: a wrong second line is
        // still a rejection, never a partial write.
        let multiline = "{\"proposals\":[{\"path\":\"src/lib.rs\",\"category\":\"bug_fix\",\
\"title\":\"Wrong block\",\"explanation\":\"Replaces two lines\",\"riskLevel\":\"low\",\
\"hunks\":[{\"removed\":[\"    let value = 1;\\n    let other = 2;\"],\
\"added\":[\"    let value = 2;\\n    let other = 3;\"],\
\"contextBefore\":[\"fn read() {\"],\"contextAfter\":[\"    value\"]}]}]}";
        let parsed = parse_answer(multiline, &[file()], "model");
        assert!(parsed.proposals.is_empty());
        assert!(parsed.warnings[0].contains("cannot be anchored"));
    }

    #[test]
    fn a_trailing_terminator_does_not_add_a_blank_line() {
        // An element that ends with a newline only marks the end of the block.
        let trailing = "{\"proposals\":[{\"path\":\"src/lib.rs\",\"category\":\"bug_fix\",\
\"title\":\"Use a wider type\",\"explanation\":\"Avoids a panic\",\"riskLevel\":\"low\",\
\"hunks\":[{\"removed\":[\"    let value = 1;\\n\"],\
\"added\":[\"    let value = 1_i64;\\n\"],\
\"contextBefore\":[\"fn read() {\"],\"contextAfter\":[\"    value\"]}]}]}";
        let parsed = parse_answer(trailing, &[file()], "model");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(parsed.proposals[0].hunks[0].removed.len(), 1);
        assert_eq!(parsed.proposals[0].hunks[0].added.len(), 1);
    }
}
