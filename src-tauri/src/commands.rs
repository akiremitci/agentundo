// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: commands.rs
// Author: Ahmet Kiremitci
// Description: Tauri IPC commands exposed to the React frontend

use std::path::PathBuf;

use agentundo_ai::standards::{ScanLimits, ScanReport};
use agentundo_core::{CoreError, Project, ProjectId, ProjectName, ProjectRepository};
use agentundo_storage::{DataPaths, Storage};
use serde::Serialize;

use crate::recovery::load_project;

use crate::state::AppState;

/// Identity of the running desktop shell.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVersionInfo {
    /// Product name reported by the shell.
    pub name: String,
    /// Application version. `tauri::generate_context!` resolves it from the
    /// `version` field of `tauri.conf.json`, which is kept in sync with this
    /// crate's manifest version.
    pub version: String,
    /// Version of the embedded Tauri runtime.
    pub tauri_version: String,
}

/// Read-only view of the data directory used by the Settings screen.
///
/// The payload deliberately reports the path and its existence only: it never
/// exposes the database file, its schema or any recorded content, and resolving
/// it does not create the directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfoDto {
    /// Absolute path of the AgentUndo data directory as resolved from the environment.
    pub data_dir: String,
    /// Whether the data directory currently exists on disk.
    pub exists: bool,
}

/// Serialisable projection of a registered project.
///
/// The frontend never receives Rust domain types directly, so the IPC surface
/// stays a stable, explicitly documented contract.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    /// Stable numeric identifier.
    pub id: i64,
    /// Display name.
    pub name: String,
    /// Absolute canonical project root.
    pub root: String,
    /// Registration time as an RFC 3339 UTC string.
    pub created_at: String,
    /// Last metadata change as an RFC 3339 UTC string.
    pub updated_at: String,
}

impl From<&Project> for ProjectSummary {
    fn from(project: &Project) -> Self {
        Self {
            id: project.id.get(),
            name: project.name.as_str().to_owned(),
            root: project.root.to_string_lossy().into_owned(),
            created_at: project.created_at.to_rfc3339(),
            updated_at: project.updated_at.to_rfc3339(),
        }
    }
}

/// Returns the application and Tauri runtime versions.
#[tauri::command]
pub fn app_version(app: tauri::AppHandle) -> AppVersionInfo {
    let package = app.package_info();
    AppVersionInfo {
        name: package.name.clone(),
        version: package.version.to_string(),
        tauri_version: tauri::VERSION.to_string(),
    }
}

/// Reports the resolved data directory and whether it exists on disk.
///
/// This is a pure read: the directory is resolved from the environment and
/// stat'ed, but the storage is never opened and `ensure_created()` is never
/// called, so asking the Settings screen for the location cannot create a
/// directory or touch SQLite.
///
/// The command is synchronous on purpose. Unlike the activity commands it runs
/// no database query, only an environment lookup and a single `stat`, so the
/// work is too small to justify handing it to the async runtime.
#[tauri::command]
pub fn storage_info() -> Result<StorageInfoDto, String> {
    let paths = DataPaths::resolve()
        .map_err(|error| format!("cannot resolve the AgentUndo data directory: {error}"))?;

    Ok(storage_info_for(&paths))
}

/// Builds the storage info payload from already resolved paths.
///
/// Kept separate from the command so the read-only behaviour can be tested
/// without mutating global process environment.
fn storage_info_for(paths: &DataPaths) -> StorageInfoDto {
    let root = paths.root();
    StorageInfoDto {
        data_dir: root.to_string_lossy().into_owned(),
        exists: root.exists(),
    }
}

/// Lists the registered projects, ordered by name.
///
/// TODO(phase 6): replace this blocking call with the storage service used by
/// the activity and recovery screens, and stream registry changes to the UI.
#[tauri::command]
pub fn list_projects(state: tauri::State<'_, AppState>) -> Result<Vec<ProjectSummary>, String> {
    let storage = state.storage()?;
    let projects = storage
        .projects()
        .list()
        .map_err(|error| format!("cannot list projects: {error}"))?;

    Ok(projects.iter().map(ProjectSummary::from).collect())
}

/// Confirmation returned by the `remove_project` command.
///
/// This is a registry-only operation: the project folder, every file inside it
/// and all recorded history (sessions, change sets, recovery operations) stay
/// untouched. The command never calls into the filesystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRemovalSummary {
    /// Identifier the caller asked to remove.
    pub id: i64,
    /// `true` when an active project is now hidden from the registry.
    ///
    /// `false` means the identifier is unknown or the project had already been
    /// removed; in both cases nothing was changed and no file was touched.
    pub removed: bool,
}

/// Registers a project folder and returns the stored registry entry.
///
/// The storage layer canonicalizes the root, so one directory is registered
/// exactly once regardless of how the path was spelled. Re-registering a root
/// that was previously removed reactivates the original row instead of creating
/// a new project, which is why the returned identifier can be an older one.
#[tauri::command]
pub fn register_project(
    state: tauri::State<'_, AppState>,
    root: String,
    name: Option<String>,
) -> Result<ProjectSummary, String> {
    register_for(state.storage()?, &root, name.as_deref())
}

/// Removes a project from the active registry.
///
/// The removal is a soft, registry-only step: the user's folder and files are
/// never deleted or modified and the recorded history is preserved, so adding
/// the same folder again restores the project with its original identifier.
#[tauri::command]
pub fn remove_project(
    state: tauri::State<'_, AppState>,
    project_id: i64,
) -> Result<ProjectRemovalSummary, String> {
    remove_for(state.storage()?, project_id)
}

/// Registers a project against an explicit storage handle.
///
/// Kept separate from the command so the behaviour can be tested with a real
/// database without constructing a Tauri application.
fn register_for(
    storage: &Storage,
    root: &str,
    name: Option<&str>,
) -> Result<ProjectSummary, String> {
    let root = root.trim();
    if root.is_empty() {
        return Err("cannot register the project: the project folder is required".to_owned());
    }
    let path = PathBuf::from(root);
    if !path.is_absolute() {
        return Err(format!(
            "cannot register the project: the project folder must be an absolute path, got {root:?}"
        ));
    }

    // An empty or whitespace-only name means "derive one from the folder", which
    // is exactly what `None` does in the storage contract.
    let name = name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ProjectName::new)
        .transpose()
        .map_err(map_registration_error)?;

    let project = storage
        .projects()
        .register(&path, name.as_ref())
        .map_err(map_registration_error)?;

    Ok(ProjectSummary::from(&project))
}

/// Removes a project from the active registry against an explicit storage handle.
fn remove_for(storage: &Storage, project_id: i64) -> Result<ProjectRemovalSummary, String> {
    let id = ProjectId::new(project_id).map_err(|_| {
        format!("cannot remove the project: {project_id} is not a valid project id")
    })?;
    let removed = storage
        .projects()
        .remove(id)
        .map_err(|error| format!("cannot remove the project from the registry: {error}"))?;

    Ok(ProjectRemovalSummary {
        id: project_id,
        removed,
    })
}

/// Maps a registration failure onto a stable, human readable IPC message.
///
/// The wording is what the Projects screen displays verbatim, so the two cases a
/// user can actually fix — an unusable path and an already registered folder —
/// stay explicit instead of falling back to a generic backend error.
fn map_registration_error(error: CoreError) -> String {
    match error {
        CoreError::InvalidInput { message } => format!("cannot register the project: {message}"),
        CoreError::Conflict { message } => format!("cannot register the project: {message}"),
        other => format!("cannot register the project: {other}"),
    }
}

/// Result of the `standards_scan` command.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardsScanReportDto {
    /// Stable numeric project identifier.
    pub project_id: i64,
    /// Absolute project root as a string.
    pub root: String,
    /// Number of supported files whose header was inspected.
    pub scanned_files: usize,
    /// Files that could not be read or were left out by a limit.
    pub skipped_files: usize,
    /// Deviations found by the scan.
    pub findings: Vec<StandardsFindingDto>,
    /// Rule definitions of the profile that was used.
    pub rules: Vec<StandardsRuleDto>,
    /// Finding counts per severity.
    pub counts: StandardsCountsDto,
    /// Whether a limit stopped the walk or the finding list early.
    pub truncated: bool,
}

/// One deviation found by the scan.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardsFindingDto {
    /// Stable rule identifier.
    pub rule_id: String,
    /// Severity of the rule.
    pub severity: String,
    /// Project-relative path in portable form.
    pub path: String,
    /// 1-based line of the offending content, when the rule has one.
    pub line: Option<usize>,
    /// Readable English explanation.
    pub message: String,
}

/// One rule of the profile, for the screen's rule catalogue.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardsRuleDto {
    /// Stable rule identifier.
    pub id: String,
    /// Short English title shown next to a finding.
    pub title: String,
    /// What the rule requires, in one or two sentences.
    pub description: String,
    /// Severity of the findings the rule produces.
    pub severity: String,
}

/// Finding counts per severity.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardsCountsDto {
    /// Findings of severity `error`.
    pub errors: usize,
    /// Findings of severity `warning`.
    pub warnings: usize,
}

/// Converts the internal scan report into the IPC DTO.
fn scan_report_to_dto(project_id: i64, report: ScanReport) -> StandardsScanReportDto {
    StandardsScanReportDto {
        project_id,
        root: report.root.to_string_lossy().into_owned(),
        scanned_files: report.scanned_files,
        skipped_files: report.skipped_files,
        findings: report
            .findings
            .into_iter()
            .map(|finding| StandardsFindingDto {
                rule_id: finding.rule.as_str().to_owned(),
                severity: finding.severity.as_str().to_owned(),
                path: finding.path,
                line: finding.line,
                message: finding.message,
            })
            .collect(),
        rules: agentundo_ai::standards::default_profile()
            .iter()
            .map(|rule| StandardsRuleDto {
                id: rule.id.as_str().to_owned(),
                title: rule.title.to_owned(),
                description: rule.description.to_owned(),
                severity: rule.severity.as_str().to_owned(),
            })
            .collect(),
        counts: StandardsCountsDto {
            errors: report.counts.errors,
            warnings: report.counts.warnings,
        },
        truncated: report.truncated,
    }
}

/// Scans the project against the default standards profile.
///
/// The scan is read-only and bounded; it never follows symlinks, never enters
/// dependency or build directories, and caps the number of files, bytes per
/// file and findings so a large repository cannot cause unbounded work.
#[tauri::command]
pub async fn standards_scan(
    state: tauri::State<'_, AppState>,
    project_id: i64,
) -> Result<StandardsScanReportDto, String> {
    let storage = state.storage()?.clone();
    let project = load_project(&storage, project_id)?;
    let root = project.root;

    // The scan runs on Tauri's blocking thread pool because it reads the
    // filesystem and must not block the IPC thread.
    let report = tauri::async_runtime::spawn_blocking(move || {
        agentundo_ai::standards::scan_project(&root, &ScanLimits::default())
    })
    .await
    .map_err(|error| format!("standards task could not be completed: {error}"))?
    .map_err(|error| format!("cannot scan project {}: {error}", project_id))?;

    Ok(scan_report_to_dto(project_id, report))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use agentundo_core::{ProjectId, ProjectName, Timestamp};
    use agentundo_storage::DataPaths;

    use super::*;

    /// Temporary directory that removes itself when the test ends.
    struct TestRoot {
        /// Directory removed when the fixture is dropped.
        path: PathBuf,
    }

    impl TestRoot {
        /// Creates a fresh, uniquely named directory for one test.
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "agentundo-ipc-projects-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("creates the temporary directory");
            Self { path }
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// Real storage in a temporary data directory plus a project folder.
    fn fixture(label: &str) -> (TestRoot, Storage, PathBuf) {
        let temp = TestRoot::new(label);
        let project_root = temp.path.join("project");
        fs::create_dir_all(&project_root).expect("creates the project directory");
        let paths = DataPaths::from_root(temp.path.join("data")).expect("data paths");
        let storage = Storage::open(paths).expect("opens storage");
        (temp, storage, project_root)
    }

    #[test]
    fn register_list_remove_and_reactivate_round_trip() {
        let (_temp, storage, root) = fixture("round-trip");
        let root = root.to_str().expect("utf-8 root").to_owned();
        let name = ProjectName::new("Demo App").expect("valid name");

        let registered = register_for(&storage, &root, Some(name.as_str())).expect("registers");
        assert_eq!(registered.name, "Demo App");
        assert_eq!(registered.id, 1);

        assert_eq!(storage.projects().list().expect("lists").len(), 1);

        let removed = remove_for(&storage, registered.id).expect("removes");
        assert_eq!(
            removed,
            ProjectRemovalSummary {
                id: registered.id,
                removed: true,
            }
        );
        // A removed project is hidden from the active registry, and a second
        // removal is an idempotent no-op rather than an error.
        assert!(storage.projects().list().expect("lists").is_empty());
        assert!(
            !remove_for(&storage, registered.id)
                .expect("second removal is a no-op")
                .removed
        );

        // Re-adding the same folder reactivates the original project, so the
        // identifier and therefore its history are preserved.
        let reactivated = register_for(&storage, &root, None).expect("re-registers");
        assert_eq!(reactivated.id, registered.id);
        assert_eq!(reactivated.name, "Demo App");
        assert_eq!(storage.projects().list().expect("lists").len(), 1);
    }

    #[test]
    fn removal_never_touches_the_project_folder() {
        let (_temp, storage, root) = fixture("no-touch");
        let file = root.join("main.rs");
        fs::write(&file, b"fn main() {}\n").expect("writes a project file");

        let registered =
            register_for(&storage, root.to_str().expect("utf-8"), None).expect("registers");
        remove_for(&storage, registered.id).expect("removes");

        assert!(root.is_dir(), "the project folder must still exist");
        assert_eq!(
            fs::read(&file).expect("main.rs is still readable"),
            b"fn main() {}\n"
        );
    }

    #[test]
    fn registration_reports_readable_errors() {
        let (_temp, storage, root) = fixture("errors");
        let root = root.to_str().expect("utf-8").to_owned();

        let relative = register_for(&storage, "relative/path", None).expect_err("relative path");
        assert!(relative.contains("absolute path"), "{relative}");

        let empty = register_for(&storage, "   ", None).expect_err("empty path");
        assert!(empty.contains("project folder is required"), "{empty}");

        let missing =
            register_for(&storage, "/does/not/exist/agentundo", None).expect_err("missing path");
        assert!(missing.contains("does not exist"), "{missing}");

        let file = PathBuf::from(&root).join("README.md");
        fs::write(&file, b"file").expect("writes a file");
        let not_a_directory =
            register_for(&storage, file.to_str().expect("utf-8"), None).expect_err("file path");
        assert!(
            not_a_directory.contains("not a directory"),
            "{not_a_directory}"
        );

        register_for(&storage, &root, None).expect("registers");
        let duplicate = register_for(&storage, &root, None).expect_err("active root");
        assert!(duplicate.contains("already registered"), "{duplicate}");
        // The message stays a stable, human readable sentence.
        assert!(duplicate.starts_with("cannot register the project: "));
    }

    #[test]
    fn removing_an_unknown_id_is_reported_without_an_error() {
        let (_temp, storage, _root) = fixture("unknown");
        assert_eq!(
            remove_for(&storage, 999).expect("unknown id is not an error"),
            ProjectRemovalSummary {
                id: 999,
                removed: false,
            }
        );
        assert!(remove_for(&storage, 0)
            .expect_err("a non-positive id is invalid")
            .contains("not a valid project id"));
    }

    #[test]
    fn removal_summary_uses_the_frontend_field_names() {
        let json = serde_json::to_value(ProjectRemovalSummary {
            id: 3,
            removed: true,
        })
        .expect("serialises");

        assert_eq!(json["id"], 3);
        assert_eq!(json["removed"], true);
        assert!(json.get("project_id").is_none());
    }

    fn project() -> Project {
        Project::new(
            ProjectId::new(7).expect("positive id"),
            ProjectName::new("demo").expect("valid name"),
            PathBuf::from("/work/demo"),
            Timestamp::from_millis(1_000).expect("valid timestamp"),
        )
        .expect("absolute root")
    }

    #[test]
    fn project_summaries_use_the_frontend_field_names() {
        let json = serde_json::to_value(ProjectSummary::from(&project())).expect("serialises");

        assert_eq!(json["id"], 7);
        assert_eq!(json["name"], "demo");
        assert_eq!(json["root"], "/work/demo");
        assert_eq!(json["createdAt"], "1970-01-01T00:00:01.000Z");
        assert_eq!(json["updatedAt"], "1970-01-01T00:00:01.000Z");
        assert!(json.get("created_at").is_none());
    }

    #[test]
    fn app_version_uses_the_frontend_field_names() {
        let json = serde_json::to_value(AppVersionInfo {
            name: "AgentUndo".to_owned(),
            version: "0.1.0-alpha".to_owned(),
            tauri_version: "2.12.5".to_owned(),
        })
        .expect("serialises");

        assert_eq!(json["name"], "AgentUndo");
        assert_eq!(json["version"], "0.1.0-alpha");
        assert_eq!(json["tauriVersion"], "2.12.5");
        assert!(json.get("tauri_version").is_none());
    }

    #[test]
    fn standards_scan_uses_the_frontend_field_names() {
        // Build a minimal internal report with one finding of each severity.
        use agentundo_ai::standards::{Finding, RuleId, ScanCounts, ScanReport};

        let report = ScanReport {
            root: PathBuf::from("/tmp/project"),
            scanned_files: 10,
            skipped_files: 2,
            findings: vec![
                Finding::new(
                    RuleId::FileHeader,
                    "src/main.rs",
                    Some(1),
                    "missing Copyright",
                ),
                Finding::new(RuleId::LicenseFile, "LICENSE", None, "no LICENSE file"),
            ],
            counts: ScanCounts {
                errors: 2,
                warnings: 0,
            },
            truncated: false,
        };

        let dto = scan_report_to_dto(42, report);

        let json = serde_json::to_value(&dto).expect("serialises");

        // Exact key set: adding a field to the DTO must fail here.
        let mut keys: Vec<&str> = json
            .as_object()
            .expect("the payload is an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "counts",
                "findings",
                "projectId",
                "root",
                "rules",
                "scannedFiles",
                "skippedFiles",
                "truncated"
            ]
        );

        assert_eq!(json["projectId"], 42);
        assert_eq!(json["scannedFiles"], 10);
        assert_eq!(json["skippedFiles"], 2);
        assert_eq!(json["counts"]["errors"], 2);
        assert_eq!(json["counts"]["warnings"], 0);
        assert!(!json["truncated"].as_bool().expect("bool"));
        assert_eq!(json["findings"].as_array().expect("array").len(), 2);
        assert_eq!(json["rules"].as_array().expect("array").len(), 4);
        // The rules carry the four default profile rules in order.
        assert_eq!(json["rules"][0]["id"], "AU-HDR-001");
        assert_eq!(json["rules"][1]["id"], "AU-HDR-002");
        assert_eq!(json["rules"][2]["id"], "AU-REPO-001");
        assert_eq!(json["rules"][3]["id"], "AU-REPO-002");
    }

    #[test]
    fn storage_info_uses_the_frontend_field_names() {
        let json = serde_json::to_value(StorageInfoDto {
            data_dir: "/tmp/agentundo".to_owned(),
            exists: true,
        })
        .expect("serialises");

        // The exact key set is pinned: adding a field to the DTO must fail here
        // so the TypeScript contract cannot drift silently.
        let mut keys: Vec<&str> = json
            .as_object()
            .expect("the payload is an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["dataDir", "exists"]);

        assert_eq!(json["dataDir"], "/tmp/agentundo");
        assert_eq!(json["exists"], true);
        assert!(json.get("data_dir").is_none());
    }

    #[test]
    fn storage_info_reports_the_data_directory_without_creating_it() {
        let temp = TestRoot::new("storage-info");
        let data_dir = temp.path.join("data");
        let paths = DataPaths::from_root(&data_dir).expect("data paths");

        let missing = storage_info_for(&paths);
        assert_eq!(missing.data_dir, data_dir.to_string_lossy().into_owned());
        assert!(!missing.exists);
        // The read-only contract: resolving and stat'ing the path must never
        // create the directory, the blob folder or the database file.
        assert!(
            !data_dir.exists(),
            "storage_info must not create the data directory"
        );

        fs::create_dir_all(&data_dir).expect("creates the data directory");
        let present = storage_info_for(&paths);
        assert_eq!(present.data_dir, data_dir.to_string_lossy().into_owned());
        assert!(present.exists);
        assert!(
            !paths.database_path().exists(),
            "storage_info must not open the database"
        );
    }
}
