// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: scan.rs
// Author: Ahmet Kiremitci
// Description: Filesystem walk and rule evaluation for standards scanning

//! Filesystem walk and rule evaluation for standards scanning.
//!
//! The walk is deterministic: directories are read in sorted order, files are
//! processed in sorted order, and the same project always produces the same
//! report. The scan is read-only and never follows symlinks.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::standards::header::{comment_styles, inspect_header};
use crate::standards::{Finding, RuleId, ScanCounts, ScanLimits, ScanReport};
use agentundo_core::path::to_portable_string;
use agentundo_core::standards::{Profile, Rule};

/// Directory names that are never entered.
///
/// Dependency and build output can be huge and is regenerated, so a header
/// deviation there would describe generated code rather than the project.
const SKIPPED_DIRECTORIES: &[&str] = &[
    ".git",
    ".worktrees",
    "target",
    "node_modules",
    "dist",
    "build",
    "vendor",
    ".venv",
    "venv",
    "__pycache__",
    "coverage",
    ".next",
    ".turbo",
    ".cache",
];

/// Runs the scan against a specific profile.
///
/// Only rules with `enabled == true` are evaluated.
pub fn run(root: &Path, limits: &ScanLimits, profile: &Profile) -> ScanReport {
    let enabled_rules: Vec<Rule> = profile.enabled_rules().cloned().collect();
    let mut walker = Walker {
        root: root.to_path_buf(),
        limits: *limits,
        enabled_rules,
        report: ScanReport {
            root: root.to_path_buf(),
            scanned_files: 0,
            skipped_files: 0,
            findings: Vec::new(),
            counts: ScanCounts::default(),
            truncated: false,
        },
    };

    // Check required root files (LICENSE, README) if their rules are enabled
    walker.require_root_files();

    walker.visit(Path::new(""), 0);

    let mut report = walker.report;
    report.counts = ScanCounts::from_findings(&report.findings);
    let truncated =
        report.findings.len() >= limits.max_findings || report.scanned_files >= limits.max_files;
    report.truncated = truncated;
    report
}

/// A root file counts only when it is a regular file; a symlink is not followed.
fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false)
}

struct Walker {
    root: PathBuf,
    limits: ScanLimits,
    enabled_rules: Vec<Rule>,
    report: ScanReport,
}

impl Walker {
    /// Whether a limit already requires the walk to stop.
    fn stopped(&self) -> bool {
        self.report.scanned_files >= self.limits.max_files
            || self.report.findings.len() >= self.limits.max_findings
    }

    fn push(&mut self, finding: Finding) {
        if self.report.findings.len() < self.limits.max_findings {
            self.report.findings.push(finding);
        } else {
            self.report.truncated = true;
        }
    }

    /// Adds findings when root-level required files are missing.
    fn require_root_files(&mut self) {
        // Check LICENSE if rule is enabled
        if self
            .enabled_rules
            .iter()
            .any(|r| r.id == RuleId::LicenseFile.as_str())
            && !is_regular_file(&self.root.join("LICENSE"))
            && !is_regular_file(&self.root.join("LICENSE.txt"))
            && !is_regular_file(&self.root.join("LICENSE.md"))
        {
            // Find the rule to get its severity from the profile
            let rule_severity = self
                .enabled_rules
                .iter()
                .find(|r| r.id == RuleId::LicenseFile.as_str())
                .map(|r| r.severity)
                .unwrap_or(agentundo_core::standards::Severity::Error);
            self.push(Finding::new(
                RuleId::LicenseFile,
                rule_severity,
                "LICENSE",
                None,
                "the project has no LICENSE file at its root",
            ));
        }
        // Check README if rule is enabled
        if self
            .enabled_rules
            .iter()
            .any(|r| r.id == RuleId::ReadmeFile.as_str())
            && !is_regular_file(&self.root.join("README.md"))
            && !is_regular_file(&self.root.join("README"))
            && !is_regular_file(&self.root.join("README.txt"))
        {
            // Find the rule to get its severity from the profile
            let rule_severity = self
                .enabled_rules
                .iter()
                .find(|r| r.id == RuleId::ReadmeFile.as_str())
                .map(|r| r.severity)
                .unwrap_or(agentundo_core::standards::Severity::Warning);
            self.push(Finding::new(
                RuleId::ReadmeFile,
                rule_severity,
                "README.md",
                None,
                "the project has no README.md at its root",
            ));
        }
    }

    /// Visits one directory, in sorted order for a deterministic report.
    fn visit(&mut self, relative: &Path, depth: usize) {
        if self.stopped() {
            self.report.truncated = true;
            return;
        }

        let directory = self.root.join(relative);
        let Ok(entries) = fs::read_dir(&directory) else {
            self.report.skipped_files += 1;
            return;
        };
        let mut entries: Vec<fs::DirEntry> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(|entry| entry.file_name());

        for entry in entries {
            if self.stopped() {
                self.report.truncated = true;
                return;
            }

            let file_name = entry.file_name();
            let name = file_name.to_string_lossy().into_owned();

            let Ok(file_type) = entry.file_type() else {
                self.report.skipped_files += 1;
                continue;
            };

            // A symlink is never followed, so a scan cannot read outside the
            // project root through a link planted inside it.
            if file_type.is_symlink() {
                continue;
            }

            let child = relative.join(&file_name);
            if file_type.is_dir() {
                if SKIPPED_DIRECTORIES.contains(&name.to_ascii_lowercase().as_str()) {
                    continue;
                }
                if depth + 1 > self.limits.max_depth {
                    self.report.truncated = true;
                    continue;
                }
                self.visit(&child, depth + 1);
            } else if file_type.is_file() {
                self.scan_file(&child, &name);
            }
        }
    }

    /// Inspects the header of one supported file.
    fn scan_file(&mut self, relative: &Path, name: &str) {
        let Some(styles) = comment_styles(name) else {
            return;
        };

        if self.report.scanned_files >= self.limits.max_files {
            self.report.truncated = true;
            return;
        }
        self.report.scanned_files += 1;

        let path = self.root.join(relative);
        let Ok(file) = fs::File::open(&path) else {
            self.report.skipped_files += 1;
            return;
        };

        // Only the start of the file can contain the header, so the read is
        // bounded even for a file of several hundred megabytes.
        let mut bytes = Vec::new();
        let mut reader = file.take(self.limits.bytes_per_file);
        if reader.read_to_end(&mut bytes).is_err() {
            self.report.skipped_files += 1;
            return;
        }

        let inspection = inspect_header(&bytes, styles);
        let portable = to_portable_string(relative);

        // Check FileHeader rule if enabled
        if self
            .enabled_rules
            .iter()
            .any(|r| r.id == RuleId::FileHeader.as_str())
            && !inspection.has_header
        {
            let message = if inspection.missing.is_empty() {
                "the file does not start with the required source header".to_owned()
            } else {
                format!(
                    "the file does not start with the required source header; missing {}",
                    inspection.missing.join(", ")
                )
            };
            // Find the rule to get its severity from the profile
            let rule_severity = self
                .enabled_rules
                .iter()
                .find(|r| r.id == RuleId::FileHeader.as_str())
                .map(|r| r.severity)
                .unwrap_or(agentundo_core::standards::Severity::Error);
            self.push(Finding::new(
                RuleId::FileHeader,
                rule_severity,
                portable.clone(),
                Some(1),
                message,
            ));
        }

        // Check FileHeaderName rule if enabled
        if self
            .enabled_rules
            .iter()
            .any(|r| r.id == RuleId::FileHeaderName.as_str())
            && inspection.has_header
            && !inspection.file_field_matches(name)
        {
            let reported = inspection.file_field.clone().unwrap_or_default();
            // Find the rule to get its severity from the profile
            let rule_severity = self
                .enabled_rules
                .iter()
                .find(|r| r.id == RuleId::FileHeaderName.as_str())
                .map(|r| r.severity)
                .unwrap_or(agentundo_core::standards::Severity::Warning);
            self.push(Finding::new(
                RuleId::FileHeaderName,
                rule_severity,
                portable,
                inspection.file_field_line,
                format!("the File field names \"{reported}\" but the file is \"{name}\""),
            ));
        }
    }
}
