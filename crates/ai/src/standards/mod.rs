// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: mod.rs
// Author: Ahmet Kiremitci
// Description: Standards profiles, rules, findings and the read-only scan entry point

//! Deterministic standards checks against configurable profiles.
//!
//! A scan is a pure read: it never writes, never follows a symlink and never
//! enters dependency or build directories. The rules are declared in a
//! [`Profile`] so the desktop screen can show exactly what was checked; the
//! scan only reports findings for enabled rules in that profile.

mod header;
mod scan;

use std::fmt;
use std::path::{Path, PathBuf};

use agentundo_core::standards::{Profile, Severity as CoreSeverity};
use serde::{Deserialize, Serialize};

/// Identifier of the built-in default profile shipped with AgentUndo.
pub const DEFAULT_PROFILE_ID: &str = "agentundo-default";

/// Identifier of the neutral profile (no checks).
pub const NEUTRAL_PROFILE_ID: &str = "neutral";

/// Severity of one rule and of the findings it produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// A rule the project should fix; it breaks the shipped standard.
    Error,
    /// A rule worth fixing, but not a hard violation.
    Warning,
}

impl Severity {
    /// Stable lowercase name used by the IPC contract.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// Stable identifier of one rule of the default profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleId {
    /// A supported file does not start with the required header block.
    FileHeader,
    /// The `File:` header field does not name the file that carries it.
    FileHeaderName,
    /// The project root has no `LICENSE` file.
    LicenseFile,
    /// The project root has no `README.md`.
    ReadmeFile,
}

impl RuleId {
    /// Stable rule id used by the IPC contract and shown on the screen.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FileHeader => "AU-HDR-001",
            Self::FileHeaderName => "AU-HDR-002",
            Self::LicenseFile => "AU-REPO-001",
            Self::ReadmeFile => "AU-REPO-002",
        }
    }

    /// Severity shipped with the default profile.
    pub fn severity(self) -> Severity {
        match self {
            Self::FileHeader | Self::LicenseFile => Severity::Error,
            Self::FileHeaderName | Self::ReadmeFile => Severity::Warning,
        }
    }
}

/// One rule of a standards profile (legacy definition for backward compat).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleDefinition {
    /// Stable rule identifier.
    pub id: RuleId,
    /// Severity of the findings the rule produces.
    pub severity: Severity,
    /// Short English title shown next to a finding.
    pub title: &'static str,
    /// What the rule requires, in one or two sentences.
    pub description: &'static str,
}

/// Default profile: the four rules AgentUndo ships with.
///
/// The rules are additive: a future profile reuses [`RuleId`] values and adds
/// new ones, and the scan keeps reporting per rule instead of an aggregate
/// score. There is deliberately no "overall compliance" number, because a
/// percentage over an incomplete rule set would overstate what was checked.
pub static DEFAULT_PROFILE: &[RuleDefinition] = &[
    RuleDefinition {
        id: RuleId::FileHeader,
        severity: Severity::Error,
        title: "Missing source header",
        description: "Every supported source or documentation file starts with the standards \
                      header block: Copyright, license notice, File, Author and Description.",
    },
    RuleDefinition {
        id: RuleId::FileHeaderName,
        severity: Severity::Warning,
        title: "Header names another file",
        description: "The File field of the header block must name the file that carries it.",
    },
    RuleDefinition {
        id: RuleId::LicenseFile,
        severity: Severity::Error,
        title: "Missing LICENSE",
        description: "The project root contains a LICENSE file.",
    },
    RuleDefinition {
        id: RuleId::ReadmeFile,
        severity: Severity::Warning,
        title: "Missing README",
        description: "The project root contains a README.md.",
    },
];

/// Returns the shipped default profile as legacy definitions.
pub fn default_profile_legacy() -> &'static [RuleDefinition] {
    DEFAULT_PROFILE
}

/// One deviation found by a scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Rule that produced the finding.
    pub rule: RuleId,
    /// Severity of the rule.
    pub severity: CoreSeverity,
    /// Project-relative path in portable (forward slash) form.
    pub path: String,
    /// 1-based line of the offending content, when the rule has one.
    pub line: Option<usize>,
    /// Readable English explanation.
    pub message: String,
}

impl Finding {
    pub fn new(
        rule: RuleId,
        severity: CoreSeverity,
        path: impl Into<String>,
        line: Option<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            rule,
            severity,
            path: path.into(),
            line,
            message: message.into(),
        }
    }
}

/// Number of findings per severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScanCounts {
    /// Findings of severity [`Severity::Error`].
    pub errors: usize,
    /// Findings of severity [`Severity::Warning`].
    pub warnings: usize,
}

impl ScanCounts {
    pub(crate) fn from_findings(findings: &[Finding]) -> Self {
        let mut counts = Self::default();
        for finding in findings {
            match finding.severity {
                CoreSeverity::Error => counts.errors += 1,
                CoreSeverity::Warning => counts.warnings += 1,
            }
        }
        counts
    }
}

/// Result of scanning one project root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReport {
    /// Root that was scanned.
    pub root: PathBuf,
    /// Supported files whose header was inspected.
    pub scanned_files: usize,
    /// Entries that could not be read or were left out by a limit.
    pub skipped_files: usize,
    /// Deviations, in deterministic walk order.
    pub findings: Vec<Finding>,
    /// Finding counts per severity.
    pub counts: ScanCounts,
    /// Whether a limit stopped the walk or the finding list early.
    pub truncated: bool,
}

impl ScanReport {
    /// Returns the rule of the finding with the given index.
    ///
    /// A convenience for screens that render a finding next to its rule
    /// definition without a second lookup table.
    pub fn rule_of<'a>(&'a self, finding: &Finding, profile: &'a Profile) -> Option<&'a Rule> {
        profile
            .rules
            .iter()
            .find(|rule| rule.id == finding.rule.as_str())
    }
}

/// Bounds of one scan.
///
/// The defaults are sized for a normal source repository: a large monorepo is
/// stopped by [`ScanLimits::max_files`] rather than by walking forever, and a
/// truncated report says so instead of pretending the scan was complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanLimits {
    /// Maximum number of supported files whose header is inspected.
    pub max_files: usize,
    /// Maximum bytes read from the start of each file.
    ///
    /// The header is at the top of the file, so a small prefix is enough; the
    /// bound keeps a huge generated file from being read whole.
    pub bytes_per_file: u64,
    /// Maximum number of findings kept in the report.
    pub max_findings: usize,
    /// Maximum directory depth below the project root.
    pub max_depth: usize,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self {
            max_files: 20_000,
            bytes_per_file: 8 * 1024,
            max_findings: 500,
            max_depth: 32,
        }
    }
}

/// Why a project root could not be scanned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanError {
    /// The root is missing or is not a directory.
    RootUnavailable {
        /// Root that was requested.
        path: PathBuf,
    },
}

impl fmt::Display for ScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RootUnavailable { path } => write!(
                formatter,
                "the project root {} is not a readable directory",
                path.display()
            ),
        }
    }
}

impl std::error::Error for ScanError {}

/// Scans one project root against a specific profile.
///
/// The scan is read-only: it opens files for reading, never creates or removes
/// anything, and never follows a symlink. A root that is missing or not a
/// directory is an error rather than an empty report, so the screen cannot show
/// "no deviations" for a project it could not inspect.
///
/// Only rules with `enabled == true` in the profile are evaluated.
pub fn scan_project(
    root: &Path,
    limits: &ScanLimits,
    profile: &Profile,
) -> Result<ScanReport, ScanError> {
    let unavailable = || ScanError::RootUnavailable {
        path: root.to_path_buf(),
    };

    let metadata = std::fs::metadata(root).map_err(|_| unavailable())?;
    if !metadata.is_dir() {
        return Err(unavailable());
    }

    Ok(scan::run(root, limits, profile))
}

/// Backward-compatible scan against the default profile.
///
/// This maintains the exact P3-6 behavior: the four AgentUndo rules are always
/// checked. For projects without an explicit profile assignment, callers should
/// use the neutral profile instead.
pub fn scan_project_default(root: &Path, limits: &ScanLimits) -> Result<ScanReport, ScanError> {
    let default = default_profile();
    scan_project(root, limits, &default)
}

/// Scans with the neutral profile (no checks).
pub fn scan_project_neutral(root: &Path, limits: &ScanLimits) -> Result<ScanReport, ScanError> {
    let neutral = neutral_profile();
    scan_project(root, limits, &neutral)
}

// Re-export profile types from core
pub use agentundo_core::standards::{
    default_profile, neutral_profile, CloneProfileError, ProfileId, ProfileIdError, ProfileName,
    ProfileNameError, ProfileRegistry, RemoveProfileError, Rule, RuleCategory,
};

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use super::*;
    use agentundo_core::standards::Severity as CoreSeverity;

    /// Creates a project with the two required root files.
    fn project() -> TempDir {
        let temp = tempfile::tempdir().expect("creates a temporary project");
        fs::write(temp.path().join("LICENSE"), "license text\n").expect("writes LICENSE");
        fs::write(temp.path().join("README.md"), html_header("README.md")).expect("writes README");
        temp
    }

    fn slash_header(file_name: &str) -> String {
        format!(
            "// Copyright (c) 2026 Ahmet Kiremitci.\n\
             // Licensed under the Apache License, Version 2.0.\n\
             //\n\
             // File: {file_name}\n\
             // Author: Ahmet Kiremitci\n\
             // Description: test fixture\n"
        )
    }

    fn hash_header(file_name: &str) -> String {
        format!(
            "# Copyright (c) 2026 Ahmet Kiremitci.\n\
             # Licensed under the Apache License, Version 2.0.\n\
             #\n\
             # File: {file_name}\n\
             # Author: Ahmet Kiremitci\n\
             # Description: test fixture\n"
        )
    }

    fn block_header(file_name: &str) -> String {
        format!(
            "/**\n\
             * Copyright (c) 2026 Ahmet Kiremitci.\n\
             * Licensed under the Apache License, Version 2.0.\n\
             *\n\
             * File: {file_name}\n\
             * Author: Ahmet Kiremitci\n\
             * Description: test fixture\n\
             */\n"
        )
    }

    fn html_header(file_name: &str) -> String {
        format!(
            "<!--\n  Copyright (c) 2026 Ahmet Kiremitci.\n  Licensed under the Apache License, Version 2.0.\n\n  File: {file_name}\n  Author: Ahmet Kiremitci\n  Description: test fixture\n-->\n"
        )
    }

    fn jsonc_header(file_name: &str) -> String {
        format!(
            "{{\n  // Copyright (c) 2026 Ahmet Kiremitci.\n  // Licensed under the Apache License, Version 2.0.\n  //\n  // File: {file_name}\n  // Author: Ahmet Kiremitci\n  // Description: test fixture\n}}\n"
        )
    }

    fn write_file(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("creates the parent directory");
        }
        fs::write(path, contents).expect("writes the test file");
    }

    fn scan(root: &Path) -> ScanReport {
        scan_project_default(root, &ScanLimits::default()).expect("scans the project")
    }

    fn scan_neutral(root: &Path) -> ScanReport {
        scan_project_neutral(root, &ScanLimits::default()).expect("scans the project")
    }

    fn rules(findings: &[Finding]) -> Vec<&'static str> {
        findings
            .iter()
            .map(|finding| finding.rule.as_str())
            .collect()
    }

    #[test]
    fn default_profile_lists_the_four_shipped_rules() {
        let profile = default_profile_legacy();
        assert_eq!(profile.len(), 4);
        assert_eq!(
            profile
                .iter()
                .map(|rule| rule.id.as_str())
                .collect::<Vec<_>>(),
            ["AU-HDR-001", "AU-HDR-002", "AU-REPO-001", "AU-REPO-002"]
        );
        assert_eq!(RuleId::FileHeader.severity(), Severity::Error);
        assert_eq!(RuleId::FileHeaderName.severity(), Severity::Warning);
        assert_eq!(RuleId::LicenseFile.severity(), Severity::Error);
        assert_eq!(RuleId::ReadmeFile.severity(), Severity::Warning);
    }

    #[test]
    fn accepts_every_supported_comment_style() {
        let temp = project();
        write_file(temp.path(), "a.rs", &slash_header("a.rs"));
        write_file(temp.path(), "b.ts", &block_header("b.ts"));
        write_file(temp.path(), "c.toml", &hash_header("c.toml"));
        write_file(temp.path(), "d.md", &html_header("d.md"));
        write_file(temp.path(), "e.jsonc", &jsonc_header("e.jsonc"));
        write_file(temp.path(), "f.html", &html_header("f.html"));

        let report = scan(temp.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert_eq!(report.scanned_files, 7);
        assert_eq!(report.counts, ScanCounts::default());
        assert!(!report.truncated);
    }

    #[test]
    fn flags_a_missing_header_with_the_file_and_line() {
        let temp = project();
        write_file(temp.path(), "src/main.rs", "fn main() {}\n");

        let report = scan(temp.path());
        assert_eq!(report.findings.len(), 1);
        let finding = &report.findings[0];
        assert_eq!(finding.rule, RuleId::FileHeader);
        assert_eq!(finding.severity, CoreSeverity::Error);
        assert_eq!(finding.path, "src/main.rs");
        assert_eq!(finding.line, Some(1));
        assert!(finding.message.contains("Copyright"));
        assert_eq!(report.counts.errors, 1);
        assert_eq!(report.counts.warnings, 0);
    }

    #[test]
    fn flags_a_file_field_that_names_another_file() {
        let temp = project();
        write_file(temp.path(), "main.rs", &slash_header("other.rs"));

        let report = scan(temp.path());
        assert_eq!(rules(&report.findings), ["AU-HDR-002"]);
        let finding = &report.findings[0];
        assert_eq!(finding.severity, CoreSeverity::Warning);
        assert_eq!(finding.path, "main.rs");
        assert_eq!(finding.line, Some(4));
        assert!(finding.message.contains("other.rs"));
        assert!(finding.message.contains("main.rs"));
    }

    #[test]
    fn reports_missing_required_root_files() {
        let temp = tempfile::tempdir().expect("creates an empty project");

        let report = scan(temp.path());
        assert_eq!(rules(&report.findings), ["AU-REPO-001", "AU-REPO-002"]);
        assert_eq!(report.findings[0].path, "LICENSE");
        assert_eq!(report.findings[1].path, "README.md");
        assert_eq!(report.counts.errors, 1);
        assert_eq!(report.counts.warnings, 1);
        assert_eq!(report.scanned_files, 0);
    }

    #[test]
    fn ignores_exempt_and_generated_files() {
        let temp = project();
        write_file(temp.path(), "package.json", "{\"name\":\"demo\"}\n");
        write_file(temp.path(), "logo.svg", "<svg />\n");
        write_file(temp.path(), "app.min.js", "var a=1;\n");
        write_file(temp.path(), "gen.generated.ts", "export const a = 1;\n");
        write_file(temp.path(), "Cargo.lock", "version = 3\n");
        write_file(temp.path(), "notes.txt", "no header here\n");
        write_file(temp.path(), "ui/package-lock.json", "{}\n");

        let report = scan(temp.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        // Only the README is a supported file besides the generated/exempt ones.
        assert_eq!(report.scanned_files, 1);
    }

    #[test]
    fn skips_dependency_and_build_directories() {
        let temp = project();
        write_file(
            temp.path(),
            "node_modules/pkg/bad.ts",
            "export const a = 1;\n",
        );
        write_file(temp.path(), "target/debug/bad.rs", "fn main() {}\n");
        write_file(temp.path(), "dist/bad.js", "var a = 1;\n");
        write_file(temp.path(), ".git/hooks/bad.sh", "echo hi\n");

        let report = scan(temp.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert_eq!(report.scanned_files, 1);
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_symlinks() {
        let temp = project();
        let outside = tempfile::tempdir().expect("creates an outside directory");
        write_file(outside.path(), "bad.rs", "fn main() {}\n");
        std::os::unix::fs::symlink(outside.path(), temp.path().join("linked"))
            .expect("creates the symlink");

        let report = scan(temp.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert_eq!(report.scanned_files, 1);
    }

    #[cfg(unix)]
    #[test]
    fn does_not_accept_a_symlinked_required_file() {
        let temp = project();
        let outside = tempfile::tempdir().expect("creates an outside directory");
        fs::write(outside.path().join("LICENSE"), "license text\n").expect("writes the target");
        fs::remove_file(temp.path().join("LICENSE")).expect("removes the real LICENSE");
        std::os::unix::fs::symlink(outside.path().join("LICENSE"), temp.path().join("LICENSE"))
            .expect("creates the symlink");

        let report = scan(temp.path());
        assert_eq!(rules(&report.findings), ["AU-REPO-001"]);
    }

    #[test]
    fn stops_at_the_file_limit_and_says_so() {
        let temp = project();
        write_file(temp.path(), "a.rs", "fn a() {}\n");
        write_file(temp.path(), "b.rs", "fn b() {}\n");

        // Walk order is deterministic: README.md, a.rs, b.rs. The limit stops
        // after a.rs, so exactly one deviation is reported and the report is
        // marked truncated.
        let limits = ScanLimits {
            max_files: 2,
            ..ScanLimits::default()
        };
        let report = scan_project_default(temp.path(), &limits).expect("scans");

        assert_eq!(report.scanned_files, 2);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].path, "a.rs");
        assert!(report.truncated);
    }

    #[test]
    fn stops_at_the_finding_limit_and_says_so() {
        let temp = project();
        for name in ["a.rs", "b.rs", "c.rs"] {
            write_file(temp.path(), name, "fn x() {}\n");
        }

        let limits = ScanLimits {
            max_findings: 1,
            ..ScanLimits::default()
        };
        let report = scan_project_default(temp.path(), &limits).expect("scans");

        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].path, "a.rs");
        assert!(report.truncated);
    }

    #[test]
    fn a_small_read_limit_reports_an_incomplete_header() {
        let temp = project();
        write_file(temp.path(), "main.rs", &slash_header("main.rs"));

        let limits = ScanLimits {
            bytes_per_file: 32,
            ..ScanLimits::default()
        };
        let report = scan_project_default(temp.path(), &limits).expect("scans");

        // The README is cut at the same limit, so only the file under test is
        // asserted; with the default limit it carries a complete header.
        assert!(report
            .findings
            .iter()
            .any(|finding| finding.path == "main.rs" && finding.rule == RuleId::FileHeader));
    }

    #[test]
    fn scanning_is_deterministic() {
        let temp = project();
        write_file(temp.path(), "zeta/b.rs", "fn b() {}\n");
        write_file(temp.path(), "alpha/a.rs", "fn a() {}\n");

        assert_eq!(scan(temp.path()), scan(temp.path()));
    }

    #[test]
    fn scanning_does_not_change_the_project() {
        let temp = project();
        write_file(temp.path(), "src/a.rs", &slash_header("a.rs"));
        write_file(temp.path(), "src/b.rs", "fn b() {}\n");
        let before = snapshot(temp.path());

        let _ = scan(temp.path());

        assert_eq!(snapshot(temp.path()), before);
    }

    #[test]
    fn rejects_a_missing_root() {
        let missing = PathBuf::from("/does/not/exist/agentundo-standards-test");
        let error =
            scan_project_default(&missing, &ScanLimits::default()).expect_err("missing root");
        assert!(matches!(error, ScanError::RootUnavailable { .. }));
        assert!(error.to_string().contains("not a readable directory"));
    }

    #[test]
    fn rejects_a_file_as_root() {
        let temp = project();
        let file = temp.path().join("README.md");
        let error = scan_project_default(&file, &ScanLimits::default()).expect_err("file root");
        assert!(matches!(error, ScanError::RootUnavailable { .. }));
    }

    // New tests for profile-based scanning

    #[test]
    fn neutral_profile_produces_no_findings() {
        let temp = project();
        write_file(temp.path(), "src/main.rs", "fn main() {}\n"); // missing header
        write_file(temp.path(), "other.rs", "fn other() {}\n"); // missing header

        let report = scan_neutral(temp.path());
        assert!(
            report.findings.is_empty(),
            "neutral profile should produce no findings: {:?}",
            report.findings
        );
        assert_eq!(report.scanned_files, 3); // README + 2 source files
        assert_eq!(report.counts, ScanCounts::default());
    }

    #[test]
    fn default_profile_produces_findings_neutral_does_not() {
        let temp = tempfile::tempdir().expect("creates an empty project");

        let default_report =
            scan_project_default(temp.path(), &ScanLimits::default()).expect("scan");
        let neutral_report = scan_neutral(temp.path());

        assert_eq!(default_report.counts.errors, 1); // LICENSE missing
        assert_eq!(default_report.counts.warnings, 1); // README missing
        assert!(
            neutral_report.findings.is_empty(),
            "neutral should have no findings"
        );
    }

    #[test]
    fn disabled_rules_produce_no_findings() {
        use agentundo_core::standards::{Profile, Severity as CoreSeverity};

        use agentundo_core::Timestamp;

        let temp = project();
        write_file(temp.path(), "src/main.rs", "fn main() {}\n"); // missing header

        // Create a profile with FileHeader rule disabled
        let profile = Profile {
            id: ProfileId::new("test-no-header").unwrap(),
            name: ProfileName::new("Test No Header").unwrap(),
            description: "Test".to_string(),
            version: 1,
            base_profile: None,
            rules: vec![
                Rule {
                    id: RuleId::FileHeader.as_str().to_string(),
                    severity: CoreSeverity::Error,
                    enabled: false, // DISABLED
                    title: "Missing source header".to_string(),
                    description: "...".to_string(),
                    category: RuleCategory::FileHeader,
                    params: serde_json::Value::Null,
                },
                Rule {
                    id: RuleId::FileHeaderName.as_str().to_string(),
                    severity: CoreSeverity::Warning,
                    enabled: true,
                    title: "Header names another file".to_string(),
                    description: "...".to_string(),
                    category: RuleCategory::FileHeader,
                    params: serde_json::Value::Null,
                },
            ],
            is_builtin: false,
            created_at: Timestamp::now().as_millis(),
            updated_at: Timestamp::now().as_millis(),
        };

        let report = scan_project(temp.path(), &ScanLimits::default(), &profile).expect("scan");
        assert!(
            report.findings.is_empty(),
            "disabled rule should produce no findings: {:?}",
            report.findings
        );
    }

    /// Collects every path, size and content below the root for change checks.
    fn snapshot(root: &Path) -> Vec<(PathBuf, u64, Vec<u8>)> {
        fn walk(root: &Path, relative: &Path, out: &mut Vec<(PathBuf, u64, Vec<u8>)>) {
            let directory = root.join(relative);
            let mut entries: Vec<fs::DirEntry> = fs::read_dir(&directory)
                .expect("reads the directory")
                .filter_map(Result::ok)
                .collect();
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                let child = relative.join(entry.file_name());
                let metadata = entry.metadata().expect("reads metadata");
                if metadata.is_dir() {
                    walk(root, &child, out);
                } else {
                    out.push((
                        child.clone(),
                        metadata.len(),
                        fs::read(root.join(&child)).expect("reads the file"),
                    ));
                }
            }
        }

        let mut out = Vec::new();
        walk(root, Path::new(""), &mut out);
        out
    }
}
