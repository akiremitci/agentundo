// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: secret.rs
// Author: Ahmet Kiremitci
// Description: Best-effort secret and personal data detection with redaction

//! Best-effort secret detection for review prompts.
//!
//! The module deliberately makes no claim of completeness. It recognises a
//! small set of well-known credential shapes and key/value patterns, reports
//! how many values of each kind were found (never the values themselves), and
//! replaces them with a placeholder before the text leaves the machine.
//!
//! A user can still choose to review a file after seeing the warning; the
//! preview lists what was detected so the decision is informed.

use serde::{Deserialize, Serialize};

/// Kinds of sensitive value the detector recognises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SecretKind {
    /// PEM encoded private key block.
    PrivateKey,
    /// Amazon access key id.
    AwsAccessKey,
    /// GitHub token.
    GitHubToken,
    /// Generic API key beginning with `sk-`.
    ApiKey,
    /// Slack token.
    SlackToken,
    /// Bearer token in an authorization header.
    BearerToken,
    /// `password = ...` style assignment.
    PasswordAssignment,
    /// `api_key = ...` or `token = ...` style assignment.
    KeyValueSecret,
    /// Email address, reported as personal data rather than a credential.
    EmailAddress,
}

impl SecretKind {
    /// Stable identifier used in the preview payload.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PrivateKey => "privateKey",
            Self::AwsAccessKey => "awsAccessKey",
            Self::GitHubToken => "githubToken",
            Self::ApiKey => "apiKey",
            Self::SlackToken => "slackToken",
            Self::BearerToken => "bearerToken",
            Self::PasswordAssignment => "passwordAssignment",
            Self::KeyValueSecret => "keyValueSecret",
            Self::EmailAddress => "emailAddress",
        }
    }

    /// Human readable placeholder used when redacting.
    fn placeholder(self) -> &'static str {
        match self {
            Self::PrivateKey => "[REDACTED:PRIVATE_KEY]",
            Self::AwsAccessKey => "[REDACTED:AWS_ACCESS_KEY]",
            Self::GitHubToken => "[REDACTED:GITHUB_TOKEN]",
            Self::ApiKey => "[REDACTED:API_KEY]",
            Self::SlackToken => "[REDACTED:SLACK_TOKEN]",
            Self::BearerToken => "[REDACTED:BEARER_TOKEN]",
            Self::PasswordAssignment => "[REDACTED:PASSWORD]",
            Self::KeyValueSecret => "[REDACTED:SECRET]",
            Self::EmailAddress => "[REDACTED:EMAIL]",
        }
    }
}

/// One detected occurrence, without the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretHit {
    /// What was detected.
    pub kind: SecretKind,
    /// 1-based line of the occurrence inside the inspected text.
    pub line: usize,
}

/// Result of inspecting and redacting one text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactionReport {
    /// Redacted text safe to send to a model.
    pub text: String,
    /// Detected occurrences.
    pub hits: Vec<SecretHit>,
}

fn is_token_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'/' | b'+' | b'=' | b'~')
}

fn scan_prefixed(
    line: &str,
    prefixes: &[&str],
    min_len: usize,
    kind: SecretKind,
    line_number: usize,
    hits: &mut Vec<SecretHit>,
) -> Option<(usize, usize)> {
    for prefix in prefixes {
        if let Some(start) = line.find(prefix) {
            let rest = &line[start + prefix.len()..];
            let tail_len = rest.bytes().take_while(|byte| is_token_char(*byte)).count();
            if tail_len >= min_len {
                hits.push(SecretHit {
                    kind,
                    line: line_number,
                });
                return Some((start, start + prefix.len() + tail_len));
            }
        }
    }
    None
}

fn scan_assignment(
    line: &str,
    keys: &[&str],
    kind: SecretKind,
    line_number: usize,
    hits: &mut Vec<SecretHit>,
    require_literal: bool,
) -> Option<(usize, usize)> {
    let lower = line.to_ascii_lowercase();
    for key in keys {
        let mut search_from = 0;
        while let Some(relative) = lower[search_from..].find(key) {
            let key_start = search_from + relative;
            let after_key = key_start + key.len();
            let rest = &line[after_key..];
            let Some(separator) = rest.find(['=', ':']) else {
                search_from = after_key;
                continue;
            };
            let value_area = &rest[separator + 1..];
            let value_trimmed = value_area.trim_start();
            let leading_space = value_area.len() - value_trimmed.len();
            let quote = value_trimmed.chars().next();
            let (value_offset, quoted) = match quote {
                Some('"') | Some('\'') => (1, true),
                _ => (0, false),
            };
            let candidate = &value_trimmed[value_offset..];
            let length = if quoted {
                candidate.find(quote.unwrap()).unwrap_or(0)
            } else {
                candidate
                    .bytes()
                    .take_while(|byte| !byte.is_ascii_whitespace() && !matches!(byte, b',' | b';'))
                    .count()
            };
            let looks_like_call = candidate
                .bytes()
                .take(length)
                .any(|byte| matches!(byte, b'(' | b')' | b'{' | b'}' | b';'));
            let minimum = if require_literal && !quoted { 16 } else { 6 };
            if length >= minimum && !(require_literal && !quoted && looks_like_call) {
                let start = after_key + separator + 1 + leading_space + value_offset;
                hits.push(SecretHit {
                    kind,
                    line: line_number,
                });
                return Some((start, start + length));
            }
            search_from = after_key;
        }
    }
    None
}

fn scan_email(line: &str, line_number: usize, hits: &mut Vec<SecretHit>) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    for at in 0..bytes.len() {
        if bytes[at] != b'@' {
            continue;
        }
        let mut start = at;
        while start > 0
            && (bytes[start - 1].is_ascii_alphanumeric()
                || matches!(bytes[start - 1], b'.' | b'_' | b'-' | b'+'))
        {
            start -= 1;
        }
        let mut end = at + 1;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'.' | b'-'))
        {
            end += 1;
        }
        let local = &line[start..at];
        let domain = &line[at + 1..end];
        if !local.is_empty() && domain.contains('.') && domain.len() >= 3 {
            hits.push(SecretHit {
                kind: SecretKind::EmailAddress,
                line: line_number,
            });
            return Some((start, end));
        }
    }
    None
}

fn redact_line(line: &str, line_number: usize, hits: &mut Vec<SecretHit>) -> String {
    if line.contains("BEGIN") && line.contains("PRIVATE KEY") {
        hits.push(SecretHit {
            kind: SecretKind::PrivateKey,
            line: line_number,
        });
        return SecretKind::PrivateKey.placeholder().to_string();
    }

    let mut ranges: Vec<(usize, usize, SecretKind)> = Vec::new();
    if let Some((start, end)) = scan_prefixed(
        line,
        &["AKIA"],
        16,
        SecretKind::AwsAccessKey,
        line_number,
        hits,
    ) {
        ranges.push((start, end, SecretKind::AwsAccessKey));
    }
    if let Some((start, end)) = scan_prefixed(
        line,
        &["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"],
        20,
        SecretKind::GitHubToken,
        line_number,
        hits,
    ) {
        ranges.push((start, end, SecretKind::GitHubToken));
    }
    if let Some((start, end)) = scan_prefixed(
        line,
        &["sk-", "sk-ant-"],
        20,
        SecretKind::ApiKey,
        line_number,
        hits,
    ) {
        ranges.push((start, end, SecretKind::ApiKey));
    }
    if let Some((start, end)) = scan_prefixed(
        line,
        &["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"],
        10,
        SecretKind::SlackToken,
        line_number,
        hits,
    ) {
        ranges.push((start, end, SecretKind::SlackToken));
    }
    if let Some((start, end)) = scan_assignment(
        line,
        &["authorization"],
        SecretKind::BearerToken,
        line_number,
        hits,
        false,
    ) {
        ranges.push((start, end, SecretKind::BearerToken));
    }
    if let Some((start, end)) = scan_assignment(
        line,
        &["password", "passwd", "secret"],
        SecretKind::PasswordAssignment,
        line_number,
        hits,
        false,
    ) {
        ranges.push((start, end, SecretKind::PasswordAssignment));
    }
    if let Some((start, end)) = scan_assignment(
        line,
        &["api_key", "apikey", "access_token", "token"],
        SecretKind::KeyValueSecret,
        line_number,
        hits,
        true,
    ) {
        ranges.push((start, end, SecretKind::KeyValueSecret));
    }
    if let Some((start, end)) = scan_email(line, line_number, hits) {
        ranges.push((start, end, SecretKind::EmailAddress));
    }

    if ranges.is_empty() {
        return line.to_string();
    }
    ranges.sort_by_key(|(start, _, _)| *start);
    let mut redacted = String::new();
    let mut cursor = 0;
    for (start, end, kind) in ranges {
        if start < cursor || end <= start || end > line.len() {
            continue;
        }
        redacted.push_str(&line[cursor..start]);
        redacted.push_str(kind.placeholder());
        cursor = end;
    }
    redacted.push_str(&line[cursor..]);
    redacted
}

/// Redacts recognised sensitive values and reports what was found.
pub fn redact(text: &str) -> RedactionReport {
    let mut hits = Vec::new();
    let mut output = String::with_capacity(text.len());
    for (index, line) in text.split_inclusive('\n').enumerate() {
        output.push_str(&redact_line(line, index + 1, &mut hits));
    }
    RedactionReport { text: output, hits }
}

/// Returns the distinct kinds found in a text, for the preview summary.
pub fn detected_kinds(text: &str) -> Vec<SecretKind> {
    let mut kinds: Vec<SecretKind> = redact(text).hits.into_iter().map(|hit| hit.kind).collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_credentials_and_never_echoes_them() {
        let input = concat!(
            "AWS=AKIAIOSFODNN7EXAMPLE\n",
            "github=ghp_1234567890abcdefghijklmnopqrstuvwxyz\n",
            "key=\"sk-1234567890abcdefghijklmnop\"\n",
            "password = \"hunter2secret\"\n",
            "authorization: Bearer abcdefghijklmnop\n",
            "contact: dev@example.com\n",
        );
        let report = redact(input);
        assert!(report.text.contains("[REDACTED:AWS_ACCESS_KEY]"));
        assert!(report.text.contains("[REDACTED:GITHUB_TOKEN]"));
        assert!(report.text.contains("[REDACTED:API_KEY]"));
        assert!(report.text.contains("[REDACTED:PASSWORD]"));
        assert!(report.text.contains("[REDACTED:BEARER_TOKEN]"));
        assert!(report.text.contains("[REDACTED:EMAIL]"));
        assert!(!report.text.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(!report.text.contains("hunter2secret"));
        assert!(!report.text.contains("dev@example.com"));
    }

    #[test]
    fn private_key_headers_are_replaced() {
        let report = redact("-----BEGIN RSA PRIVATE KEY-----\nMIIE...\n");
        assert!(report.text.starts_with("[REDACTED:PRIVATE_KEY]"));
        assert_eq!(report.hits[0].kind, SecretKind::PrivateKey);
    }

    #[test]
    fn ordinary_code_is_unchanged() {
        let report = redact("let token = fetch_token();\n");
        assert_eq!(report.text, "let token = fetch_token();\n");
        assert_eq!(report.hits.len(), 0);
    }

    #[test]
    fn detected_kinds_are_unique() {
        let kinds = detected_kinds("a@b.com\nc@d.com\n");
        assert_eq!(kinds, vec![SecretKind::EmailAddress]);
    }
}
