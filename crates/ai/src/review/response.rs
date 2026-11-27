// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: response.rs
// Author: Ahmet Kiremitci
// Description: Tolerant parsing and reference validation of model review answers

//! Parsing of model answers.
//!
//! A model answer is untrusted data. Parsing is tolerant about the envelope
//! (a bare array, an object with `findings`, a fenced code block) but strict
//! about references: a path or line range is checked against the files that
//! were actually sent, and a finding that points elsewhere is kept with an
//! `unverified` reference status instead of being presented as a fact.
//!
//! Nothing in an answer is executed or interpreted as a command.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::review::context::ReviewFileInput;
use crate::review::secret::redact;

/// Severities accepted by the review schema, most severe first.
pub const SEVERITIES: &[&str] = &["critical", "high", "medium", "low", "info"];

/// Review categories accepted by the review schema.
pub const CATEGORIES: &[&str] = &[
    "general",
    "security",
    "bugs",
    "performance",
    "architecture",
    "quality",
    "maintainability",
    "error_handling",
    "resource_management",
    "concurrency",
    "database_transactions",
    "standards",
    "tests",
];

/// Where a finding's reference stands after validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReferenceStatus {
    /// Path and line range match the reviewed selection.
    Verified,
    /// The path is not part of the reviewed selection.
    UnverifiedFile,
    /// The path exists but the line range does not.
    UnverifiedRange,
}

impl ReferenceStatus {
    /// Stable storage identifier.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::UnverifiedFile => "unverified_file",
            Self::UnverifiedRange => "unverified_range",
        }
    }
}

/// A validated finding ready for persistence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFinding {
    /// Stable key inside one review; identical duplicates collapse.
    pub finding_key: String,
    /// One of [`SEVERITIES`].
    pub severity: String,
    /// One of [`CATEGORIES`].
    pub category: String,
    /// Short title.
    pub title: String,
    /// Full description.
    pub description: String,
    /// Reviewed path, when the model named one that was sent.
    pub path: Option<String>,
    /// First line of the referenced range.
    pub line_start: Option<i64>,
    /// Last line of the referenced range.
    pub line_end: Option<i64>,
    /// Change set the path belongs to.
    pub change_set_id: Option<i64>,
    /// Hunk index inside the file diff.
    pub hunk_index: Option<i64>,
    /// Quoted evidence, redacted.
    pub evidence: Option<String>,
    /// Why the model considers this a problem.
    pub explanation: Option<String>,
    /// Suggested fix. Never applied by this phase.
    pub suggested_fix: Option<String>,
    /// Confidence reported by the model, clamped to 0..1.
    pub confidence: Option<f64>,
    /// Reference verification result.
    pub reference_status: ReferenceStatus,
    /// Model that produced the finding.
    pub review_model: String,
}

/// Outcome of parsing one model answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseOutcome {
    /// Findings that could be validated against the selection.
    pub findings: Vec<ReviewFinding>,
    /// Human readable notes about dropped or corrected entries.
    pub warnings: Vec<String>,
}

impl ParseOutcome {
    fn empty() -> Self {
        Self {
            findings: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawFinding {
    #[serde(default)]
    severity: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default, alias = "name")]
    title: Option<String>,
    #[serde(default, alias = "message", alias = "summary")]
    description: Option<String>,
    #[serde(default, alias = "file", alias = "filePath", alias = "file_path")]
    path: Option<String>,
    #[serde(default, alias = "lineStart", alias = "line_start", alias = "line")]
    line: Option<i64>,
    #[serde(default, alias = "lineEnd", alias = "line_end")]
    line_end: Option<i64>,
    #[serde(default, alias = "changeSetId", alias = "change_set_id")]
    change_set_id: Option<i64>,
    #[serde(default, alias = "hunkIndex", alias = "hunk_index")]
    hunk_index: Option<i64>,
    #[serde(default)]
    evidence: Option<String>,
    #[serde(default)]
    explanation: Option<String>,
    #[serde(
        default,
        alias = "suggestedFix",
        alias = "suggested_fix",
        alias = "fix"
    )]
    suggested_fix: Option<String>,
    #[serde(default)]
    confidence: Option<f64>,
}

fn normalize_severity(value: &str) -> Option<&'static str> {
    let lower = value.trim().to_ascii_lowercase();
    SEVERITIES
        .iter()
        .find(|candidate| **candidate == lower)
        .copied()
        .or(match lower.as_str() {
            "info" | "informational" | "note" => Some("info"),
            _ => None,
        })
}

fn normalize_category(value: &str) -> Option<&'static str> {
    let lower = value.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let lower = lower.trim_end_matches('s');
    CATEGORIES
        .iter()
        .find(|candidate| **candidate == lower)
        .copied()
        .or(match lower {
            "bug" => Some("bugs"),
            "test" | "test_coverage" => Some("tests"),
            "database" | "transaction" | "database_and_transaction_safety" => {
                Some("database_transactions")
            }
            "concurrency_and_thread_safety" => Some("concurrency"),
            "error" => Some("error_handling"),
            "standard" | "standards_compliance" => Some("standards"),
            _ => None,
        })
}

fn extract_json(content: &str) -> Option<&str> {
    let trimmed = content.trim();
    let without_fence = if let Some(rest) = trimmed.strip_prefix("```") {
        let rest = rest.strip_prefix("json").unwrap_or(rest);
        rest.trim_start_matches('\n').trim()
    } else {
        trimmed
    };
    let start = without_fence.find(['{', '['])?;
    let end = without_fence.rfind(['}', ']'])?;
    if end <= start {
        return None;
    }
    Some(&without_fence[start..=end])
}

fn raw_findings(value: Value) -> Option<Vec<Value>> {
    match value {
        Value::Array(items) => Some(items),
        Value::Object(mut object) => {
            let key = ["findings", "issues", "results"]
                .iter()
                .find(|key| object.contains_key(**key))
                .copied();
            key.and_then(|key| object.remove(key))
                .and_then(|value| value.as_array().cloned())
        }
        _ => None,
    }
}

fn stable_key(
    severity: &str,
    category: &str,
    title: &str,
    path: Option<&str>,
    line: Option<i64>,
) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let material = format!(
        "{severity}|{category}|{}|{}|{}",
        title.trim().to_ascii_lowercase(),
        path.unwrap_or(""),
        line.map(|value| value.to_string()).unwrap_or_default()
    );
    for byte in material.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("f-{hash:016x}")
}

fn sanitize_path(path: &str) -> Option<String> {
    let normalized = path.trim().replace('\\', "/");
    if normalized.is_empty()
        || normalized.starts_with('/')
        || normalized.split('/').any(|segment| segment == "..")
        || normalized.contains('\0')
    {
        return None;
    }
    Some(normalized.trim_start_matches("./").to_string())
}

/// Normalized reference of one finding after validation.
type ReferenceParts = (
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    ReferenceStatus,
    Vec<String>,
);

fn validate_reference(
    path: Option<&str>,
    line_start: Option<i64>,
    line_end: Option<i64>,
    files: &[ReviewFileInput],
) -> ReferenceParts {
    let mut warnings = Vec::new();
    let Some(raw_path) = path else {
        return (
            None,
            None,
            None,
            None,
            ReferenceStatus::UnverifiedFile,
            warnings,
        );
    };
    let Some(path) = sanitize_path(raw_path) else {
        warnings.push(
            "a finding referenced an absolute or parent-relative path; the path was dropped"
                .to_string(),
        );
        return (
            None,
            None,
            None,
            None,
            ReferenceStatus::UnverifiedFile,
            warnings,
        );
    };
    let Some(file) = files.iter().find(|file| file.path == path) else {
        warnings.push(format!(
            "a finding referenced `{path}`, which is not part of the reviewed selection"
        ));
        return (
            Some(path),
            None,
            None,
            None,
            ReferenceStatus::UnverifiedFile,
            warnings,
        );
    };
    let max_line = file.line_count.max(1) as i64;
    let start = line_start.filter(|value| *value > 0);
    let end = line_end.filter(|value| *value > 0).or(start);
    let valid = match (start, end) {
        (Some(start), Some(end)) => end >= start && end <= max_line,
        _ => false,
    };
    if !valid {
        if start.is_some() || end.is_some() {
            warnings.push(format!(
                "a finding referenced lines outside the reviewed range of `{path}`"
            ));
        }
        return (
            Some(path),
            start,
            end,
            Some(file.change_set_id),
            ReferenceStatus::UnverifiedRange,
            warnings,
        );
    }
    (
        Some(path),
        start,
        end,
        Some(file.change_set_id),
        ReferenceStatus::Verified,
        warnings,
    )
}

fn finding_from_raw(
    raw: &RawFinding,
    files: &[ReviewFileInput],
    model: &str,
    warnings: &mut Vec<String>,
) -> Option<ReviewFinding> {
    let title = raw
        .title
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.chars().take(300).collect::<String>());
    let Some(title) = title else {
        warnings.push("a finding without a title was dropped".to_string());
        return None;
    };
    let severity = raw
        .severity
        .as_deref()
        .and_then(normalize_severity)
        .unwrap_or("info");
    let category = raw
        .category
        .as_deref()
        .and_then(normalize_category)
        .unwrap_or("general");
    let raw_description = raw.description.clone().unwrap_or_else(|| title.clone());
    let description = if raw_description.trim().is_empty() {
        title.clone()
    } else {
        raw_description
    };
    let (path, line_start, line_end, change_set_id, reference_status, mut notes) =
        validate_reference(raw.path.as_deref(), raw.line, raw.line_end, files);
    warnings.append(&mut notes);
    if let (Some(reported), Some(actual)) = (raw.change_set_id, change_set_id) {
        if reported != actual {
            warnings.push(format!(
                "a finding reported change set {reported} for a path recorded in change set {actual}"
            ));
        }
    }

    // A hunk index is only meaningful when the path and its file are known.
    let hunk_index = match (path.as_deref(), raw.hunk_index) {
        (Some(path), Some(index)) => files
            .iter()
            .find(|file| file.path == path)
            .and_then(|file| {
                if index >= 0 && (index as usize) < file.hunks.len() {
                    Some(index)
                } else {
                    warnings.push(format!(
                        "a finding referenced hunk {index} of `{path}`, which does not exist"
                    ));
                    None
                }
            }),
        _ => None,
    };

    let confidence = raw.confidence.map(|value| value.clamp(0.0, 1.0));

    Some(ReviewFinding {
        finding_key: stable_key(severity, category, &title, path.as_deref(), line_start),
        severity: severity.to_string(),
        category: category.to_string(),
        title,
        description: redact(&description).text,
        path,
        line_start,
        line_end,
        change_set_id,
        hunk_index,
        evidence: raw.evidence.as_deref().map(|value| redact(value).text),
        explanation: raw.explanation.as_deref().map(|value| redact(value).text),
        suggested_fix: raw.suggested_fix.as_deref().map(|value| redact(value).text),
        confidence,
        reference_status,
        review_model: model.to_string(),
    })
}

/// Parses and validates one model answer.
///
/// A malformed answer produces no findings and one warning; it never panics and
/// never treats arbitrary text as structured output.
pub fn parse_answer(content: &str, files: &[ReviewFileInput], model: &str) -> ParseOutcome {
    let mut outcome = ParseOutcome::empty();
    let Some(json) = extract_json(content) else {
        outcome
            .warnings
            .push("the model answer contained no JSON object or array".to_string());
        return outcome;
    };
    let value: Value = match serde_json::from_str(json) {
        Ok(value) => value,
        Err(error) => {
            outcome
                .warnings
                .push(format!("the model answer was not valid JSON: {error}"));
            return outcome;
        }
    };
    let Some(raw_items) = raw_findings(value) else {
        outcome
            .warnings
            .push("the model answer JSON did not contain a findings array".to_string());
        return outcome;
    };
    let mut seen = std::collections::BTreeSet::new();
    for item in raw_items {
        let raw: RawFinding = match serde_json::from_value(item) {
            Ok(raw) => raw,
            Err(_) => {
                outcome
                    .warnings
                    .push("a malformed finding entry was dropped".to_string());
                continue;
            }
        };
        if let Some(finding) = finding_from_raw(&raw, files, model, &mut outcome.warnings) {
            if seen.insert(finding.finding_key.clone()) {
                outcome.findings.push(finding);
            }
        }
    }
    outcome
}

/// Advice given to a model that reports no findings.
pub fn empty_answer_note(warnings: &[String]) -> Option<String> {
    warnings.first().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::context::{build_file, ReviewAttribution, ReviewChangeKind};

    fn file() -> ReviewFileInput {
        build_file(
            7,
            "src/lib.rs",
            ReviewChangeKind::Modified,
            ReviewAttribution::default(),
            0,
            Some(b"fn a() {\n    old();\n}\n"),
            Some(b"fn a() {\n    new();\n}\n"),
            3,
        )
        .expect("file")
    }

    #[test]
    fn parses_a_fenced_findings_object_and_validates_the_reference() {
        let answer = "Here you go:\n```json\n{\"findings\":[{\"severity\":\"HIGH\",\"category\":\"Security\",\"title\":\"Unchecked input\",\"description\":\"Input is trusted\",\"path\":\"./src/lib.rs\",\"line\":2,\"lineEnd\":2,\"evidence\":\"new();\",\"confidence\":1.4}]}\n```";
        let outcome = parse_answer(answer, &[file()], "model-a");
        assert_eq!(outcome.findings.len(), 1);
        let finding = &outcome.findings[0];
        assert_eq!(finding.severity, "high");
        assert_eq!(finding.category, "security");
        assert_eq!(finding.path.as_deref(), Some("src/lib.rs"));
        assert_eq!(finding.reference_status, ReferenceStatus::Verified);
        assert_eq!(finding.change_set_id, Some(7));
        assert_eq!(finding.confidence, Some(1.0));
        assert_eq!(finding.review_model, "model-a");
    }

    #[test]
    fn a_bare_array_is_accepted() {
        let answer =
            r#"[{"severity":"low","category":"quality","title":"Naming","description":"x"}]"#;
        let outcome = parse_answer(answer, &[file()], "m");
        assert_eq!(outcome.findings.len(), 1);
        assert_eq!(
            outcome.findings[0].reference_status,
            ReferenceStatus::UnverifiedFile
        );
    }

    #[test]
    fn a_fake_path_is_flagged_not_trusted() {
        let answer = r#"{"findings":[{"severity":"critical","category":"security","title":"Remote","description":"x","path":"../../etc/passwd","line":1}]}"#;
        let outcome = parse_answer(answer, &[file()], "m");
        assert_eq!(outcome.findings[0].path, None);
        assert_eq!(
            outcome.findings[0].reference_status,
            ReferenceStatus::UnverifiedFile
        );
        assert!(!outcome.warnings.is_empty());
    }

    #[test]
    fn an_out_of_range_line_is_flagged() {
        let answer = r#"{"findings":[{"severity":"medium","category":"bugs","title":"Range","description":"x","path":"src/lib.rs","line":900}]}"#;
        let outcome = parse_answer(answer, &[file()], "m");
        assert_eq!(
            outcome.findings[0].reference_status,
            ReferenceStatus::UnverifiedRange
        );
    }

    #[test]
    fn malformed_json_is_reported_without_findings() {
        let outcome = parse_answer("not json at all", &[file()], "m");
        assert!(outcome.findings.is_empty());
        assert_eq!(outcome.warnings.len(), 1);
        let broken = parse_answer("{ \"findings\": [ {", &[file()], "m");
        assert!(broken.findings.is_empty());
        assert!(!broken.warnings.is_empty());
    }

    #[test]
    fn duplicates_and_missing_titles_are_collapsed() {
        let answer = r#"{"findings":[
            {"severity":"low","title":"Same","description":"a","path":"src/lib.rs","line":2},
            {"severity":"low","title":"Same","description":"b","path":"src/lib.rs","line":2},
            {"severity":"low","description":"no title"}
        ]}"#;
        let outcome = parse_answer(answer, &[file()], "m");
        assert_eq!(outcome.findings.len(), 1);
        assert!(outcome
            .warnings
            .iter()
            .any(|warning| warning.contains("without a title")));
    }

    #[test]
    fn secrets_in_a_model_answer_are_redacted_before_storage() {
        let answer = r#"{"findings":[{"severity":"high","title":"Leak","description":"token ghp_1234567890abcdefghijklmnopqrstuvwxyz"}]}"#;
        let outcome = parse_answer(answer, &[file()], "m");
        assert!(!outcome.findings[0].description.contains("ghp_"));
        assert!(outcome.findings[0]
            .description
            .contains("[REDACTED:GITHUB_TOKEN]"));
    }

    #[test]
    fn unknown_severity_and_category_fall_back_safely() {
        let answer = r#"{"findings":[{"severity":"catastrophic","category":"vibes","title":"Odd","description":"x"}]}"#;
        let outcome = parse_answer(answer, &[file()], "m");
        assert_eq!(outcome.findings[0].severity, "info");
        assert_eq!(outcome.findings[0].category, "general");
    }
}
