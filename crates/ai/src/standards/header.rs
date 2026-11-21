// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: header.rs
// Author: Ahmet Kiremitci
// Description: Source header detection for the comment syntaxes of the default profile

//! Header detection for the comment syntaxes of the default profile.
//!
//! The parser only looks at the top of the file: a header is the first comment
//! block, and any code before it means the header is absent. It never needs the
//! whole file, which lets the walk bound how many bytes it reads per file.

use std::path::Path;

/// Comment syntax a supported file uses for its header block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommentStyle {
    /// Slash line comments; JSONC allows an opening brace before them.
    SlashLine { after_opening_brace: bool },
    /// Hash line comments.
    HashLine,
    /// C-style block comments.
    SlashStarBlock,
    /// HTML block comments.
    HtmlBlock,
}

/// File names that never carry a source header.
const EXEMPT_NAMES: &[&str] = &[
    "license",
    "cargo.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "go.sum",
    "poetry.lock",
    "gemfile.lock",
];

/// Comment styles accepted for one file, in detection order.
///
/// Rust and JavaScript/TypeScript accept both line and block comments, and the
/// repository uses both, so a file may legitimately carry either header form.
const SLASH_COMMENTS: &[CommentStyle] = &[
    CommentStyle::SlashLine {
        after_opening_brace: false,
    },
    CommentStyle::SlashStarBlock,
];
const JSONC_COMMENTS: &[CommentStyle] = &[CommentStyle::SlashLine {
    after_opening_brace: true,
}];
const HASH_COMMENTS: &[CommentStyle] = &[CommentStyle::HashLine];
const CSS_COMMENTS: &[CommentStyle] = &[CommentStyle::SlashStarBlock];
const HTML_COMMENTS: &[CommentStyle] = &[CommentStyle::HtmlBlock];

/// Returns the comment styles accepted for a file, or `None` when the file is
/// exempt or its format has no comment syntax.
pub(crate) fn comment_styles(file_name: &str) -> Option<&'static [CommentStyle]> {
    let lower = file_name.to_ascii_lowercase();

    if EXEMPT_NAMES.contains(&lower.as_str()) {
        return None;
    }

    // Generated and minified files are rewritten by the tool that produces
    // them, so requiring a hand-written header there would only create noise.
    if lower.contains(".generated.") || lower.ends_with(".min.js") || lower.ends_with(".min.css") {
        return None;
    }

    // Dotfiles and build files without an extension conventionally use `#`.
    if matches!(
        lower.as_str(),
        ".editorconfig" | ".gitignore" | ".gitattributes" | "dockerfile" | "makefile"
    ) {
        return Some(HASH_COMMENTS);
    }

    let extension = Path::new(&lower).extension()?.to_str()?;
    match extension {
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => Some(SLASH_COMMENTS),
        // JSON with comments puts the header inside the object, after `{`.
        "jsonc" => Some(JSONC_COMMENTS),
        "css" | "scss" => Some(CSS_COMMENTS),
        "toml" | "yaml" | "yml" | "sh" | "bash" | "zsh" | "py" => Some(HASH_COMMENTS),
        "html" | "htm" | "md" => Some(HTML_COMMENTS),
        _ => None,
    }
}

/// Result of inspecting the first bytes of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeaderInspection {
    /// Whether all required header fields are present.
    pub(crate) has_header: bool,
    /// Value of the `File:` field, when present and non-empty.
    pub(crate) file_field: Option<String>,
    /// 1-based line of the `File:` field.
    pub(crate) file_field_line: Option<usize>,
    /// Human readable names of the fields that are missing.
    pub(crate) missing: Vec<&'static str>,
}

impl HeaderInspection {
    /// Whether the `File:` field names the file that carries it.
    pub(crate) fn file_field_matches(&self, file_name: &str) -> bool {
        matches!(&self.file_field, Some(value) if value == file_name)
    }
}

/// Inspects the header block at the top of `bytes`.
///
/// Every accepted style is tried; the first complete header wins, and when none
/// is complete the inspection with the fewest missing fields is reported so the
/// message names what the file actually lacks.
pub(crate) fn inspect_header(bytes: &[u8], styles: &[CommentStyle]) -> HeaderInspection {
    let text = String::from_utf8_lossy(bytes);
    let mut best: Option<HeaderInspection> = None;

    for style in styles {
        let lines = match style {
            CommentStyle::SlashLine {
                after_opening_brace,
            } => line_comment_header(&text, "//", *after_opening_brace),
            CommentStyle::HashLine => line_comment_header(&text, "#", false),
            CommentStyle::SlashStarBlock => block_comment_header(&text, "/*", "*/"),
            CommentStyle::HtmlBlock => block_comment_header(&text, "<!--", "-->"),
        };
        let inspection = parse_fields(&lines);

        if inspection.has_header {
            return inspection;
        }
        if best
            .as_ref()
            .is_none_or(|current| inspection.missing.len() < current.missing.len())
        {
            best = Some(inspection);
        }
    }

    best.unwrap_or_else(|| parse_fields(&[]))
}

/// Extracts the leading line-comment block, with 1-based line numbers.
fn line_comment_header(
    text: &str,
    marker: &str,
    allow_opening_brace: bool,
) -> Vec<(usize, String)> {
    let mut header = Vec::new();
    let mut started = false;

    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let trimmed = raw.trim_start();

        if !started {
            if trimmed.is_empty() {
                continue;
            }
            // JSONC: the object opens before the comment block.
            if allow_opening_brace && trimmed == "{" {
                continue;
            }
            started = true;
        }

        match trimmed.strip_prefix(marker) {
            Some(rest) => header.push((number, rest.strip_prefix(' ').unwrap_or(rest).to_owned())),
            // The first non-comment line ends the header block: a comment that
            // appears after code is not a file header.
            None => break,
        }
    }

    header
}

/// Extracts a leading block comment, with 1-based line numbers.
fn block_comment_header(text: &str, open: &str, close: &str) -> Vec<(usize, String)> {
    let trimmed = text.trim_start();
    if !trimmed.starts_with(open) {
        return Vec::new();
    }

    let content_start = text.len() - trimmed.len() + open.len();
    let Some(end) = text[content_start..].find(close) else {
        return Vec::new();
    };
    let content = &text[content_start..content_start + end];
    let base_line = text[..content_start].matches('\n').count() + 1;

    content
        .lines()
        .enumerate()
        .map(|(offset, line)| {
            let stripped = line.trim_start();
            // `/** ... */` and aligned ` * ...` headers share this decoration.
            let value = stripped
                .strip_prefix('*')
                .map(|rest| rest.strip_prefix(' ').unwrap_or(rest))
                .unwrap_or(stripped);
            (base_line + offset, value.to_owned())
        })
        .collect()
}

/// Reads the five required fields out of the header block lines.
fn parse_fields(lines: &[(usize, String)]) -> HeaderInspection {
    let mut copyright = false;
    let mut licensed = false;
    let mut author = false;
    let mut description = false;
    let mut file_field: Option<String> = None;
    let mut file_field_line = None;

    for (number, raw) in lines {
        let value = raw.trim();

        if value.starts_with("Copyright (c)") {
            copyright = true;
        } else if value.starts_with("Licensed under ") {
            licensed = true;
        } else if let Some(rest) = value.strip_prefix("File:") {
            let name = rest.trim();
            if !name.is_empty() && file_field.is_none() {
                file_field = Some(name.to_owned());
                file_field_line = Some(*number);
            }
        } else if let Some(rest) = value.strip_prefix("Author:") {
            if !rest.trim().is_empty() {
                author = true;
            }
        } else if let Some(rest) = value.strip_prefix("Description:") {
            if !rest.trim().is_empty() {
                description = true;
            }
        }
    }

    let mut missing = Vec::new();
    if !copyright {
        missing.push("Copyright");
    }
    if !licensed {
        missing.push("Licensed under");
    }
    if file_field.is_none() {
        missing.push("File:");
    }
    if !author {
        missing.push("Author:");
    }
    if !description {
        missing.push("Description:");
    }

    HeaderInspection {
        has_header: missing.is_empty(),
        file_field,
        file_field_line,
        missing,
    }
}
