// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: ai_review.rs
// Author: Ahmet Kiremitci
// Description: Integration tests for AI provider configuration and review history

use std::fs;

use agentundo_core::{ProjectId, ProjectRepository};
use agentundo_storage::{
    DataPaths, NewAiProvider, NewFinding, NewReview, ProviderModelRecord, ReviewFileRecord, Storage,
};

struct Harness {
    _temp: tempfile::TempDir,
    storage: Storage,
    project: i64,
}

impl Harness {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path().join("project");
        fs::create_dir_all(&root).expect("root");
        let storage = Storage::open(DataPaths::from_root(temp.path().join("data")).expect("paths"))
            .expect("opens");
        let project = storage
            .projects()
            .register(&root, None)
            .expect("registers")
            .id
            .get();
        Self {
            _temp: temp,
            storage,
            project,
        }
    }

    fn provider(&self) -> i64 {
        self.storage
            .ai_reviews()
            .create_provider(&NewAiProvider {
                kind: "ollama".to_string(),
                label: "Local".to_string(),
                base_url: "http://127.0.0.1:11434".to_string(),
                default_model: Some("model-a".to_string()),
                enabled: true,
                is_local: true,
                requires_key: false,
            })
            .expect("provider")
            .id
    }

    fn review(&self, project: i64, provider: i64, started_at: i64) -> i64 {
        self.storage
            .ai_reviews()
            .create_review(&NewReview {
                project_id: project,
                scope_json: "{\"kind\":\"project\"}".to_string(),
                categories_json: "[\"general\"]".to_string(),
                profile_id: None,
                provider_id: Some(provider),
                provider_label: "Local".to_string(),
                model: "model-a".to_string(),
                fingerprint: format!("fingerprint-{started_at}"),
                started_at,
                files: vec![ReviewFileRecord {
                    change_set_id: 1,
                    path: "src/a.rs".to_string(),
                    before_hash: None,
                    after_hash: None,
                }],
            })
            .expect("review")
    }
}

fn finding(key: &str) -> NewFinding {
    NewFinding {
        finding_key: key.to_string(),
        severity: "high".to_string(),
        category: "bugs".to_string(),
        title: "Title".to_string(),
        description: "Description".to_string(),
        path: Some("src/a.rs".to_string()),
        line_start: Some(1),
        line_end: Some(2),
        change_set_id: Some(1),
        hunk_index: None,
        evidence: None,
        explanation: None,
        suggested_fix: None,
        confidence: Some(0.5),
        reference_status: "verified".to_string(),
        review_model: "model-a".to_string(),
        created_at: 10,
    }
}

#[test]
fn the_ai_review_migration_is_applied() {
    let harness = Harness::new();
    assert_eq!(
        harness.storage.schema_version().expect("version"),
        agentundo_storage::migrations::latest_version()
    );
    assert!(harness
        .storage
        .ai_reviews()
        .list_providers()
        .unwrap()
        .is_empty());
}

#[test]
fn a_finished_review_is_not_rewritten_by_a_second_finish() {
    let harness = Harness::new();
    let provider = harness.provider();
    let review = harness.review(harness.project, provider, 100);
    let repository = harness.storage.ai_reviews();
    repository
        .finish_review(review, "completed", 200, 10, 5, None, None, None, false)
        .expect("first finish");
    repository
        .finish_review(
            review,
            "failed",
            300,
            99,
            99,
            None,
            None,
            Some("late"),
            false,
        )
        .expect("second finish is a no-op");
    let stored = repository.review(review).expect("read").expect("row");
    assert_eq!(stored.status, "completed");
    assert_eq!(stored.ended_at, Some(200));
    assert_eq!(stored.tokens_input, 10);
}

#[test]
fn an_unknown_status_is_rejected() {
    let harness = Harness::new();
    let provider = harness.provider();
    let review = harness.review(harness.project, provider, 100);
    let error = harness
        .storage
        .ai_reviews()
        .finish_review(review, "done", 200, 0, 0, None, None, None, false)
        .expect_err("unknown status");
    assert!(error.to_string().contains("unknown review status"));
}

#[test]
fn reviews_are_isolated_per_project() {
    let harness = Harness::new();
    let provider = harness.provider();
    let other_root = harness._temp.path().join("other");
    fs::create_dir_all(&other_root).expect("other root");
    let other = harness
        .storage
        .projects()
        .register(&other_root, None)
        .expect("registers")
        .id
        .get();
    let first = harness.review(harness.project, provider, 100);
    let second = harness.review(other, provider, 200);
    let repository = harness.storage.ai_reviews();
    let listed = repository.list_reviews(harness.project, 10).expect("lists");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, first);
    assert!(repository
        .list_reviews(other, 10)
        .expect("lists")
        .iter()
        .any(|review| review.id == second));
}

#[test]
fn duplicate_findings_inside_one_review_are_ignored() {
    let harness = Harness::new();
    let provider = harness.provider();
    let review = harness.review(harness.project, provider, 100);
    let repository = harness.storage.ai_reviews();
    let inserted = repository
        .insert_findings(review, &[finding("f-1"), finding("f-1")])
        .expect("insert");
    assert_eq!(inserted, 1);
    assert_eq!(repository.findings(review).expect("findings").len(), 1);
    assert_eq!(
        repository
            .severity_counts(review)
            .expect("counts")
            .get("high"),
        Some(&1)
    );
}

#[test]
fn deleting_a_provider_keeps_the_review_history_readable() {
    let harness = Harness::new();
    let provider = harness.provider();
    let review = harness.review(harness.project, provider, 100);
    let repository = harness.storage.ai_reviews();
    assert!(repository.delete_provider(provider).expect("delete"));
    let stored = repository.review(review).expect("read").expect("row");
    assert_eq!(stored.provider_label, "Local");
    assert_eq!(stored.provider_id, None);
}

#[test]
fn provider_models_are_replaced_atomically() {
    let harness = Harness::new();
    let provider = harness.provider();
    let repository = harness.storage.ai_reviews();
    repository
        .replace_models(
            provider,
            &[
                ProviderModelRecord {
                    model: "a".to_string(),
                    verified_free: true,
                    context_window: Some(8192),
                },
                ProviderModelRecord {
                    model: "b".to_string(),
                    verified_free: false,
                    context_window: None,
                },
            ],
        )
        .expect("models");
    let models = repository.models(provider).expect("models");
    assert_eq!(models.len(), 2);
    assert!(models[0].verified_free);
}

#[test]
fn a_finding_status_history_is_append_only() {
    let harness = Harness::new();
    let provider = harness.provider();
    let review = harness.review(harness.project, provider, 100);
    let repository = harness.storage.ai_reviews();
    repository
        .insert_findings(review, &[finding("f-1")])
        .expect("insert");
    let id = repository.findings(review).expect("findings")[0].id;
    repository
        .set_finding_status(id, "dismissed", Some("not applicable"), 10)
        .expect("dismiss");
    repository
        .set_finding_status(id, "open", None, 20)
        .expect("reopen");
    let events = repository.finding_status_events(id).expect("history");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].to_status, "dismissed");
    assert_eq!(events[1].from_status, "dismissed");
    assert_eq!(events[1].to_status, "open");
}

#[test]
fn a_review_without_categories_is_refused() {
    let harness = Harness::new();
    let provider = harness.provider();
    let error = harness
        .storage
        .ai_reviews()
        .create_review(&NewReview {
            project_id: ProjectId::new(harness.project).unwrap().get(),
            scope_json: "{}".to_string(),
            categories_json: "[]".to_string(),
            profile_id: None,
            provider_id: Some(provider),
            provider_label: "Local".to_string(),
            model: "model-a".to_string(),
            fingerprint: "f".to_string(),
            started_at: 100,
            files: Vec::new(),
        })
        .expect_err("no categories");
    assert!(error.to_string().contains("at least one category"));
}
