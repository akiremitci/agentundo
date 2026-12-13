// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: commands.rs
// Author: Ahmet Kiremitci
// Description: Tauri IPC commands exposed to the React frontend

use std::path::PathBuf;

use agentundo_ai::standards::{ScanLimits, ScanReport};
use agentundo_core::standards::{Profile, ProfileId, ProfileName, Rule, RuleCategory};
use agentundo_core::{CoreError, Project, ProjectId, ProjectName, ProjectRepository};
use agentundo_storage::{standards_profiles::SqliteStandardsProfileRepository, DataPaths, Storage};
use serde::{Deserialize, Serialize};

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

/// A rule in a standards profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRuleDto {
    /// Stable rule identifier (e.g., "AU-HDR-001").
    pub id: String,
    /// Severity of findings this rule produces.
    pub severity: String,
    /// Whether the rule is enabled in this profile.
    pub enabled: bool,
    /// Short English title shown next to a finding.
    pub title: String,
    /// What the rule requires, in one or two sentences.
    pub description: String,
    /// Category for grouping in the UI.
    pub category: String,
    /// Optional JSON parameters for parametric rules.
    pub params: serde_json::Value,
}

/// Standards profile as returned by the backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardsProfileDto {
    /// Unique profile identifier (slug-like).
    pub id: String,
    /// Human-readable profile name.
    pub name: String,
    /// Profile description.
    pub description: String,
    /// Profile version number.
    pub version: u32,
    /// Base profile ID for inheritance, null for root profiles.
    pub base_profile: Option<String>,
    /// Whether this is a built-in profile shipped with AgentUndo.
    pub is_builtin: bool,
    /// Creation timestamp as Unix milliseconds.
    pub created_at: i64,
    /// Last update timestamp as Unix milliseconds.
    pub updated_at: i64,
    /// Rules belonging to this profile.
    pub rules: Vec<ProfileRuleDto>,
}

/// Request payload for creating a custom profile.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProfileRequestDto {
    /// Profile identifier (slug-like, user-provided).
    pub id: String,
    /// Human-readable profile name.
    pub name: String,
    /// Profile description.
    pub description: String,
    /// Optional base profile ID for inheritance.
    pub base_profile: Option<String>,
    /// Rules to include in the profile.
    pub rules: Vec<ProfileRuleDto>,
}

/// Request payload for duplicating a profile into a new custom profile.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateProfileRequestDto {
    /// Identifier of the profile to copy.
    pub profile_id: String,
    /// Identifier the copy is created under.
    pub new_id: String,
    /// Optional name for the copy; the source name is reused when omitted.
    ///
    /// The field is optional on the wire so an older client that sends only the
    /// two identifiers still duplicates correctly instead of failing to
    /// deserialize.
    #[serde(default)]
    pub name: Option<String>,
}

/// Request payload for updating a custom profile.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProfileRequestDto {
    /// Human-readable profile name.
    pub name: String,
    /// Profile description.
    pub description: String,
    /// Optional base profile ID for inheritance.
    pub base_profile: Option<String>,
    /// Rules to include in the profile.
    pub rules: Vec<ProfileRuleDto>,
}

/// Response of the profile list command.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListProfilesResponseDto {
    /// All available profiles.
    pub profiles: Vec<StandardsProfileDto>,
    /// The raw profile assignment of the project (null = no profile assigned).
    ///
    /// Any identifier is an explicit choice, including `neutral` and
    /// `agentundo-default`; only `null` means the user has not picked a profile.
    pub selected_profile_id: Option<String>,
}

/// Request to set the active profile for a project.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetProjectProfileRequestDto {
    /// Project identifier.
    pub project_id: i64,
    /// Profile ID to assign, or null to clear the assignment (the project
    /// becomes unconfigured).
    pub profile_id: Option<String>,
}

/// Response of the set project profile command.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetProjectProfileResponseDto {
    /// The project that was updated.
    pub project_id: i64,
    /// The profile ID that was assigned (null = the assignment was cleared).
    pub profile_id: Option<String>,
}

/// Result of deleting a custom profile.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteProfileResponseDto {
    /// The profile ID that was deleted.
    pub id: String,
    /// Whether the deletion succeeded.
    pub deleted: bool,
}

/// Converts the internal scan report into the IPC DTO.
fn scan_report_to_dto(
    project_id: i64,
    report: ScanReport,
    profile: &Profile,
) -> StandardsScanReportDto {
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
        rules: profile
            .enabled_rules()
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

/// Scans the project against the standards profile assigned to it.
///
/// The profile is the one recorded for the project. A project without an
/// explicit assignment is scanned with the neutral profile, which carries no
/// rules, so it receives no findings until a profile is chosen for it.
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

    // Get the profile assigned to this project
    let profiles_repo = SqliteStandardsProfileRepository::new(storage.database().clone());
    let profile = profiles_repo
        .get_for_project(project_id)
        .map_err(|e| format!("cannot get project profile: {e}"))?;

    // The scan runs on Tauri's blocking thread pool because it reads the
    // filesystem and must not block the IPC thread.
    let profile_for_scan = profile.clone();
    let report = tauri::async_runtime::spawn_blocking(move || {
        agentundo_ai::standards::scan_project(&root, &ScanLimits::default(), &profile_for_scan)
    })
    .await
    .map_err(|error| format!("standards task could not be completed: {error}"))?
    .map_err(|error| format!("cannot scan project {}: {error}", project_id))?;

    Ok(scan_report_to_dto(project_id, report, &profile))
}

/// Lists all available profiles (built-in and custom) and the profile assigned
/// to a project.
#[tauri::command]
pub async fn list_profiles(
    state: tauri::State<'_, AppState>,
    project_id: i64,
) -> Result<ListProfilesResponseDto, String> {
    let storage = state.storage()?.clone();
    list_profiles_for(&storage, project_id)
}

/// Lists the profiles and the raw project assignment against an explicit handle.
///
/// The assignment is reported exactly as stored: `None` means no profile was
/// chosen for the project, while any identifier — including `neutral` and
/// `agentundo-default` — is an explicit choice the screen must show as such.
/// The neutral fallback used by [`standards_scan`] is deliberately not applied
/// here, because it would make an untouched project look like an explicit
/// selection.
fn list_profiles_for(
    storage: &Storage,
    project_id: i64,
) -> Result<ListProfilesResponseDto, String> {
    let profiles_repo = SqliteStandardsProfileRepository::new(storage.database().clone());

    let profiles = profiles_repo
        .list()
        .map_err(|e| format!("cannot list profiles: {e}"))?;
    let selected_profile_id = profiles_repo
        .project_profile_id(project_id)
        .map_err(|e| format!("cannot get project profile: {e}"))?;

    Ok(ListProfilesResponseDto {
        profiles: profiles.iter().map(profile_to_dto).collect(),
        selected_profile_id,
    })
}

/// Creates a new custom profile.
#[tauri::command]
pub async fn create_profile(
    state: tauri::State<'_, AppState>,
    request: CreateProfileRequestDto,
) -> Result<StandardsProfileDto, String> {
    let storage = state.storage()?.clone();
    create_profile_for(&storage, request)
}

/// Creates a custom profile against an explicit storage handle.
///
/// Kept separate from the command so the validation can be exercised with a
/// real database without constructing a Tauri application.
fn create_profile_for(
    storage: &Storage,
    request: CreateProfileRequestDto,
) -> Result<StandardsProfileDto, String> {
    let profiles_repo = SqliteStandardsProfileRepository::new(storage.database().clone());

    let profile_id = ProfileId::new(&request.id).map_err(|e| format!("invalid profile ID: {e}"))?;
    let profile_name =
        ProfileName::new(&request.name).map_err(|e| format!("invalid profile name: {e}"))?;
    let base_profile = request.base_profile.and_then(|bp| ProfileId::new(bp).ok());
    let rules = rules_from_dto(request.rules)?;

    let now = agentundo_core::Timestamp::now().as_millis();
    let profile = Profile {
        id: profile_id,
        name: profile_name,
        description: request.description,
        version: 1,
        base_profile,
        rules,
        is_builtin: false,
        created_at: now,
        updated_at: now,
    };

    profiles_repo
        .create(&profile)
        .map_err(|e| format!("cannot create profile: {e}"))?;

    Ok(profile_to_dto(&profile))
}

/// Copies a profile, including its rules, into a new custom profile.
///
/// Duplicating is the supported way to derive a custom profile from a built-in
/// one: the copy is always custom and therefore editable, while the source —
/// built-in or custom — is never written. The copy keeps the source's
/// description and rule order, starts again at version 1 so it has its own
/// history, and takes the requested name when one is supplied.
#[tauri::command]
pub async fn duplicate_profile(
    state: tauri::State<'_, AppState>,
    request: DuplicateProfileRequestDto,
) -> Result<StandardsProfileDto, String> {
    let storage = state.storage()?.clone();
    duplicate_profile_for(
        &storage,
        &request.profile_id,
        &request.new_id,
        request.name.as_deref(),
    )
}

/// Duplicates a profile against an explicit storage handle.
///
/// A source that does not exist, a target identifier that is already taken and
/// an unusable override name are all rejected; a rejected duplicate writes
/// nothing.
fn duplicate_profile_for(
    storage: &Storage,
    source_id: &str,
    new_id: &str,
    name: Option<&str>,
) -> Result<StandardsProfileDto, String> {
    let new_profile_id = ProfileId::new(new_id).map_err(|e| format!("invalid profile ID: {e}"))?;
    let profiles_repo = SqliteStandardsProfileRepository::new(storage.database().clone());

    // The override is validated before anything is read or written, so an
    // unusable name fails fast and leaves no trace.
    let name_override = match name {
        Some(name) => {
            Some(ProfileName::new(name).map_err(|e| format!("invalid profile name: {e}"))?)
        }
        None => None,
    };

    let source = profiles_repo
        .get(source_id)
        .map_err(|e| format!("cannot read profile '{source_id}': {e}"))?
        .ok_or_else(|| format!("profile '{source_id}' not found"))?;

    // Checked before the insert so the caller gets a readable conflict instead
    // of a raw constraint failure.
    if profiles_repo
        .get(new_profile_id.as_str())
        .map_err(|e| format!("cannot check profile '{new_id}': {e}"))?
        .is_some()
    {
        return Err(format!("profile '{new_id}' already exists"));
    }

    // An explicit name wins; otherwise the copy keeps the source's name, which
    // is always valid because it was validated when the source was created.
    let name = name_override.unwrap_or_else(|| source.name.clone());

    let now = agentundo_core::Timestamp::now().as_millis();
    let copy = Profile {
        id: new_profile_id,
        name,
        description: source.description.clone(),
        version: 1,
        base_profile: source.base_profile.clone(),
        rules: source.rules.clone(),
        is_builtin: false,
        created_at: now,
        updated_at: now,
    };

    profiles_repo
        .create(&copy)
        .map_err(|e| format!("cannot duplicate profile '{source_id}': {e}"))?;

    Ok(profile_to_dto(&copy))
}

/// Updates an existing custom profile.
#[tauri::command]
pub async fn update_profile(
    state: tauri::State<'_, AppState>,
    profile_id: String,
    request: UpdateProfileRequestDto,
) -> Result<StandardsProfileDto, String> {
    let storage = state.storage()?.clone();
    update_profile_for(&storage, &profile_id, request)
}

/// Updates a custom profile against an explicit storage handle.
///
/// Built-in profiles are rejected by the repository, so this helper never has
/// to duplicate that rule.
fn update_profile_for(
    storage: &Storage,
    profile_id: &str,
    request: UpdateProfileRequestDto,
) -> Result<StandardsProfileDto, String> {
    let profiles_repo = SqliteStandardsProfileRepository::new(storage.database().clone());

    let profile_name =
        ProfileName::new(&request.name).map_err(|e| format!("invalid profile name: {e}"))?;
    let base_profile = request.base_profile.and_then(|bp| ProfileId::new(bp).ok());
    let rules = rules_from_dto(request.rules)?;

    let now = agentundo_core::Timestamp::now().as_millis();
    let profile = Profile {
        id: ProfileId::new(profile_id).map_err(|e| format!("invalid profile ID: {e}"))?,
        name: profile_name,
        description: request.description,
        version: 2, // Increment version on update
        base_profile,
        rules,
        is_builtin: false,
        created_at: 0, // Not used for update
        updated_at: now,
    };

    profiles_repo
        .update(profile_id, &profile)
        .map_err(|e| format!("cannot update profile: {e}"))?;

    let updated = profiles_repo
        .get(profile_id)
        .map_err(|e| format!("cannot get updated profile: {e}"))?
        .ok_or_else(|| "profile not found after update".to_string())?;

    Ok(profile_to_dto(&updated))
}

/// Deletes a custom profile.
#[tauri::command]
pub async fn delete_profile(
    state: tauri::State<'_, AppState>,
    profile_id: String,
) -> Result<DeleteProfileResponseDto, String> {
    let storage = state.storage()?.clone();
    delete_profile_for(&storage, &profile_id)
}

/// Deletes a custom profile against an explicit storage handle.
fn delete_profile_for(
    storage: &Storage,
    profile_id: &str,
) -> Result<DeleteProfileResponseDto, String> {
    let profiles_repo = SqliteStandardsProfileRepository::new(storage.database().clone());

    let deleted = profiles_repo
        .delete(profile_id)
        .map_err(|e| format!("cannot delete profile: {e}"))?;

    Ok(DeleteProfileResponseDto {
        id: profile_id.to_owned(),
        deleted,
    })
}

/// Sets the active profile for a project.
#[tauri::command]
pub async fn set_project_profile(
    state: tauri::State<'_, AppState>,
    request: SetProjectProfileRequestDto,
) -> Result<SetProjectProfileResponseDto, String> {
    let storage = state.storage()?.clone();
    set_project_profile_for(&storage, request)
}

/// Sets the active profile against an explicit storage handle.
///
/// The project must exist in the active registry: an assignment for an unknown
/// or removed project would be unreachable data, so it is rejected with the
/// same wording the Projects screen shows for other registry errors.
fn set_project_profile_for(
    storage: &Storage,
    request: SetProjectProfileRequestDto,
) -> Result<SetProjectProfileResponseDto, String> {
    let project_id = agentundo_core::ProjectId::new(request.project_id)
        .map_err(|e| format!("invalid project id: {e}"))?;
    if storage
        .projects()
        .get(project_id)
        .map_err(|e| format!("cannot verify project: {e}"))?
        .is_none()
    {
        return Err(format!("project {} does not exist", request.project_id));
    }

    let profiles_repo = SqliteStandardsProfileRepository::new(storage.database().clone());

    profiles_repo
        .set_project_profile(request.project_id, request.profile_id.as_deref())
        .map_err(|e| format!("cannot set project profile: {e}"))?;

    Ok(SetProjectProfileResponseDto {
        project_id: request.project_id,
        profile_id: request.profile_id,
    })
}

/// Validates and converts the request rules into core domain rules.
///
/// The order of the incoming list is preserved, which is what the repository
/// turns into `rule_order`.
fn rules_from_dto(rules: Vec<ProfileRuleDto>) -> Result<Vec<Rule>, String> {
    let mut converted = Vec::with_capacity(rules.len());
    for r in rules {
        let severity = match r.severity.as_str() {
            "error" => agentundo_core::standards::Severity::Error,
            "warning" => agentundo_core::standards::Severity::Warning,
            _ => return Err("invalid severity".to_string()),
        };
        let category = match r.category.as_str() {
            "file-header" => RuleCategory::FileHeader,
            "repository" => RuleCategory::Repository,
            "commit-message" => RuleCategory::CommitMessage,
            "language" => RuleCategory::Language,
            "security" => RuleCategory::Security,
            "custom" => RuleCategory::Custom,
            _ => return Err("invalid category".to_string()),
        };
        converted.push(Rule {
            id: r.id,
            severity,
            enabled: r.enabled,
            title: r.title,
            description: r.description,
            category,
            params: r.params,
        });
    }

    Ok(converted)
}

/// Converts a core Profile to the IPC DTO.
fn profile_to_dto(profile: &Profile) -> StandardsProfileDto {
    StandardsProfileDto {
        id: profile.id.as_str().to_owned(),
        name: profile.name.as_str().to_owned(),
        description: profile.description.clone(),
        version: profile.version,
        base_profile: profile.base_profile.as_ref().map(|p| p.as_str().to_owned()),
        is_builtin: profile.is_builtin,
        created_at: profile.created_at,
        updated_at: profile.updated_at,
        rules: profile
            .rules
            .iter()
            .map(|r| ProfileRuleDto {
                id: r.id.clone(),
                severity: r.severity.as_str().to_owned(),
                enabled: r.enabled,
                title: r.title.clone(),
                description: r.description.clone(),
                category: r.category.as_str().to_owned(),
                params: r.params.clone(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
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

        // An absolute path that does not exist. It is derived from the fixture
        // root instead of a hard-coded POSIX path, because `/does/not/exist` is
        // not an absolute path on Windows and would be rejected for the wrong
        // reason before the existence check runs.
        let missing_path = PathBuf::from(&root).join("does-not-exist");
        let missing = register_for(&storage, missing_path.to_str().expect("utf-8"), None)
            .expect_err("missing path");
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

    /// Returns an absolute path for the demo project used by the serialisation
    /// tests.
    ///
    /// The path must be absolute on the host: `Project::new` refuses a relative
    /// root, and `/work/demo` is *not* absolute on Windows, where an absolute
    /// path also needs a drive prefix. The value is only serialised, never
    /// touched on disk.
    fn demo_root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\work\demo")
        } else {
            PathBuf::from("/work/demo")
        }
    }

    fn project() -> Project {
        Project::new(
            ProjectId::new(7).expect("positive id"),
            ProjectName::new("demo").expect("valid name"),
            demo_root(),
            Timestamp::from_millis(1_000).expect("valid timestamp"),
        )
        .expect("absolute root")
    }

    #[test]
    fn project_summaries_use_the_frontend_field_names() {
        let root = demo_root();
        let json = serde_json::to_value(ProjectSummary::from(&project())).expect("serialises");

        assert_eq!(json["id"], 7);
        assert_eq!(json["name"], "demo");
        assert_eq!(json["root"], root.to_string_lossy().as_ref());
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
                    agentundo_core::standards::Severity::Error,
                    "src/main.rs",
                    Some(1),
                    "missing Copyright",
                ),
                Finding::new(
                    RuleId::LicenseFile,
                    agentundo_core::standards::Severity::Error,
                    "LICENSE",
                    None,
                    "no LICENSE file",
                ),
            ],
            counts: ScanCounts {
                errors: 2,
                warnings: 0,
            },
            truncated: false,
        };

        // Use default profile for test
        let default_profile = agentundo_ai::standards::default_profile();
        let dto = scan_report_to_dto(42, report, &default_profile);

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

    /// Registers a project folder with the fixture storage and returns its id.
    fn register_project_for_test(storage: &Storage, root: &Path) -> i64 {
        register_for(storage, root.to_str().expect("utf-8 root"), None)
            .expect("registers the project")
            .id
    }

    /// Repository view over the fixture storage.
    fn profiles_repo(storage: &Storage) -> SqliteStandardsProfileRepository {
        SqliteStandardsProfileRepository::new(storage.database().clone())
    }

    /// Builds one enabled rule for a request payload.
    fn rule_dto(id: &str, severity: &str, category: &str) -> ProfileRuleDto {
        ProfileRuleDto {
            id: id.to_owned(),
            severity: severity.to_owned(),
            enabled: true,
            title: format!("{id} title"),
            description: format!("{id} description"),
            category: category.to_owned(),
            params: serde_json::Value::Null,
        }
    }

    /// Request payload that creates a profile with the given rules.
    fn create_request(id: &str, rules: Vec<ProfileRuleDto>) -> CreateProfileRequestDto {
        CreateProfileRequestDto {
            id: id.to_owned(),
            name: format!("{id} name"),
            description: format!("{id} description"),
            base_profile: None,
            rules,
        }
    }

    /// Assigns a profile to a project through the command helper.
    fn assign(storage: &Storage, project_id: i64, profile_id: Option<&str>) {
        set_project_profile_for(
            storage,
            SetProjectProfileRequestDto {
                project_id,
                profile_id: profile_id.map(str::to_owned),
            },
        )
        .expect("assigns the profile");
    }

    #[test]
    fn profile_listing_reports_the_raw_assignment() {
        let (_temp, storage, root) = fixture("raw-assignment");
        let project_id = register_project_for_test(&storage, &root);

        // No row at all: the project has made no choice, which is `null` on the
        // wire and must not be confused with the neutral fallback.
        let unassigned = list_profiles_for(&storage, project_id).expect("lists profiles");
        assert_eq!(unassigned.selected_profile_id, None);
        assert!(
            unassigned
                .profiles
                .iter()
                .any(|profile| profile.id == "neutral"),
            "the neutral profile is still offered in the catalogue"
        );

        // An explicit assignment to the built-in default is a choice.
        assign(&storage, project_id, Some("agentundo-default"));
        assert_eq!(
            list_profiles_for(&storage, project_id)
                .expect("lists profiles")
                .selected_profile_id,
            Some("agentundo-default".to_owned())
        );

        // So is an explicit assignment to the neutral profile, which used to be
        // indistinguishable from "no selection".
        assign(&storage, project_id, Some("neutral"));
        assert_eq!(
            list_profiles_for(&storage, project_id)
                .expect("lists profiles")
                .selected_profile_id,
            Some("neutral".to_owned())
        );

        // Clearing the assignment returns to `null`.
        assign(&storage, project_id, None);
        assert_eq!(
            list_profiles_for(&storage, project_id)
                .expect("lists profiles")
                .selected_profile_id,
            None
        );
    }

    /// Asserts that two rule lists are identical field by field.
    ///
    /// Comparing ids and order alone would let a copy that silently drops the
    /// severity, enabled flag, params, category, title or description pass, so
    /// every field is compared explicitly.
    fn assert_rules_match(expected: &[Rule], actual: &[Rule]) {
        assert_eq!(actual.len(), expected.len(), "rule count differs");
        for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
            assert_eq!(actual.id, expected.id, "rule {index}: id differs");
            assert_eq!(
                actual.severity, expected.severity,
                "rule {index} ({}): severity differs",
                expected.id
            );
            assert_eq!(
                actual.enabled, expected.enabled,
                "rule {index} ({}): enabled differs",
                expected.id
            );
            assert_eq!(
                actual.title, expected.title,
                "rule {index} ({}): title differs",
                expected.id
            );
            assert_eq!(
                actual.description, expected.description,
                "rule {index} ({}): description differs",
                expected.id
            );
            assert_eq!(
                actual.category, expected.category,
                "rule {index} ({}): category differs",
                expected.id
            );
            assert_eq!(
                actual.params, expected.params,
                "rule {index} ({}): params differs",
                expected.id
            );
        }
    }

    #[test]
    fn duplicating_a_custom_profile_copies_its_rules_in_order() {
        let (_temp, storage, _root) = fixture("duplicate-custom");
        create_profile_for(
            &storage,
            CreateProfileRequestDto {
                base_profile: Some("agentundo-default".to_owned()),
                ..create_request(
                    "team-rules",
                    vec![
                        rule_dto("AU-HDR-001", "error", "file-header"),
                        // A parametric rule proves `params` is copied, not just
                        // that two nulls compare equal.
                        ProfileRuleDto {
                            params: serde_json::json!({ "maxLines": 120 }),
                            ..rule_dto("TEAM-001", "warning", "custom")
                        },
                    ],
                )
            },
        )
        .expect("creates the source profile");

        let copy = duplicate_profile_for(&storage, "team-rules", "team-rules-copy", None)
            .expect("duplicates the profile");

        assert_eq!(copy.id, "team-rules-copy");
        assert_eq!(copy.name, "team-rules name");
        assert_eq!(copy.description, "team-rules description");
        assert_eq!(copy.base_profile, Some("agentundo-default".to_owned()));
        assert_eq!(copy.version, 1);
        assert!(!copy.is_builtin);
        assert_eq!(copy.created_at, copy.updated_at);
        assert!(copy.created_at > 0);
        let copied_ids: Vec<&str> = copy.rules.iter().map(|rule| rule.id.as_str()).collect();
        assert_eq!(copied_ids, ["AU-HDR-001", "TEAM-001"]);

        // The source is untouched: the copy above never wrote to it.
        let original = profiles_repo(&storage)
            .get("team-rules")
            .expect("reads the source")
            .expect("the source exists");
        assert_eq!(original.name.as_str(), "team-rules name");
        assert_eq!(original.description, "team-rules description");
        assert_eq!(original.rules.len(), 2);
        assert_eq!(original.version, 1);

        // Every rule field survived both the copy and the round trip through
        // SQLite: id, severity, enabled, title, description, category, params.
        let stored = profiles_repo(&storage)
            .get("team-rules-copy")
            .expect("reads the copy")
            .expect("the copy exists");
        assert_rules_match(&original.rules, &stored.rules);
        assert_eq!(stored.base_profile, original.base_profile);
        assert_eq!(stored.description, original.description);
        // The parametrised rule really carried its params through the copy.
        assert_eq!(
            stored.rules[1].params,
            serde_json::json!({ "maxLines": 120 })
        );

        // The copy is part of the catalogue the screen lists.
        let listed = list_profiles_for(&storage, 0).expect("lists profiles");
        assert!(
            listed
                .profiles
                .iter()
                .any(|profile| profile.id == "team-rules-copy"),
            "a successful duplicate must be visible in the profile list"
        );

        // The copy is ordinary custom data: it can be deleted again.
        let deleted = delete_profile_for(&storage, "team-rules-copy").expect("deletes the copy");
        assert!(deleted.deleted);
        assert!(profiles_repo(&storage)
            .get("team-rules-copy")
            .expect("reads the copy")
            .is_none());
        assert!(
            profiles_repo(&storage)
                .get("team-rules")
                .expect("reads the source")
                .is_some(),
            "deleting the copy must never remove the source"
        );
    }

    #[test]
    fn duplicating_a_builtin_profile_yields_an_editable_custom_copy() {
        let (_temp, storage, _root) = fixture("duplicate-builtin");

        let copy = duplicate_profile_for(&storage, "agentundo-default", "my-default", None)
            .expect("duplicates the built-in profile");

        assert_eq!(copy.id, "my-default");
        assert!(!copy.is_builtin);
        let copied_ids: Vec<&str> = copy.rules.iter().map(|rule| rule.id.as_str()).collect();
        assert_eq!(
            copied_ids,
            ["AU-HDR-001", "AU-HDR-002", "AU-REPO-001", "AU-REPO-002"]
        );

        // The copy carries the source's full rule payload, not just its ids.
        let builtin = profiles_repo(&storage)
            .get("agentundo-default")
            .expect("reads the built-in profile")
            .expect("the built-in profile exists");
        let stored_copy = profiles_repo(&storage)
            .get("my-default")
            .expect("reads the copy")
            .expect("the copy exists");
        assert_rules_match(&builtin.rules, &stored_copy.rules);
        assert_eq!(stored_copy.base_profile, builtin.base_profile);
        assert_eq!(stored_copy.name.as_str(), builtin.name.as_str());
        assert_eq!(stored_copy.description, builtin.description);

        // The copy is editable …
        let updated = update_profile_for(
            &storage,
            "my-default",
            UpdateProfileRequestDto {
                name: "My Default".to_owned(),
                description: "House rules".to_owned(),
                base_profile: None,
                rules: vec![rule_dto("AU-HDR-001", "error", "file-header")],
            },
        )
        .expect("updates the copy");
        assert_eq!(updated.name, "My Default");
        assert_eq!(updated.rules.len(), 1);

        // … while the built-in source keeps its four rules and its flag.
        let builtin_after = profiles_repo(&storage)
            .get("agentundo-default")
            .expect("reads the built-in profile")
            .expect("the built-in profile exists");
        assert!(builtin_after.is_builtin);
        assert_eq!(builtin_after.rules.len(), 4);
        assert_eq!(builtin_after.name.as_str(), "AgentUndo Default");
        assert_rules_match(&builtin.rules, &builtin_after.rules);
    }

    #[test]
    fn duplicating_rejects_bad_sources_targets_and_ids() {
        let (_temp, storage, _root) = fixture("duplicate-errors");
        create_profile_for(&storage, create_request("source-rules", vec![]))
            .expect("creates the source profile");

        let conflict = duplicate_profile_for(&storage, "source-rules", "source-rules", None)
            .expect_err("an existing target must be rejected");
        assert!(conflict.contains("already exists"), "{conflict}");

        let builtin_target = duplicate_profile_for(&storage, "source-rules", "neutral", None)
            .expect_err("built-in identifiers are taken too");
        assert!(
            builtin_target.contains("already exists"),
            "{builtin_target}"
        );

        let missing = duplicate_profile_for(&storage, "missing-profile", "some-copy", None)
            .expect_err("an unknown source must be rejected");
        assert!(missing.contains("not found"), "{missing}");

        let invalid = duplicate_profile_for(&storage, "source-rules", "Bad Id", None)
            .expect_err("an invalid target identifier must be rejected");
        assert!(invalid.contains("invalid profile ID"), "{invalid}");

        // Nothing was written by the rejected calls.
        assert!(profiles_repo(&storage)
            .get("some-copy")
            .expect("reads the target")
            .is_none());
    }

    #[test]
    fn duplicating_honours_an_optional_name_override() {
        let (_temp, storage, _root) = fixture("duplicate-name");
        create_profile_for(&storage, create_request("named-source", vec![]))
            .expect("creates the source profile");

        // A supplied name is applied to the copy, and only to the copy.
        let named = duplicate_profile_for(
            &storage,
            "named-source",
            "named-copy",
            Some("House Standards"),
        )
        .expect("duplicates with an explicit name");
        assert_eq!(named.name, "House Standards");
        assert_eq!(named.id, "named-copy");
        assert_eq!(
            profiles_repo(&storage)
                .get("named-copy")
                .expect("reads the copy")
                .expect("the copy exists")
                .name
                .as_str(),
            "House Standards"
        );
        assert_eq!(
            profiles_repo(&storage)
                .get("named-source")
                .expect("reads the source")
                .expect("the source exists")
                .name
                .as_str(),
            "named-source name",
            "the source keeps its own name"
        );

        // No override keeps the source name, which is the historical behaviour.
        let unnamed = duplicate_profile_for(&storage, "named-source", "unnamed-copy", None)
            .expect("duplicates without an explicit name");
        assert_eq!(unnamed.name, "named-source name");

        // The DTO accepts the field as optional on the wire: an older client
        // that sends only the two identifiers still deserialises.
        let legacy: DuplicateProfileRequestDto = serde_json::from_value(serde_json::json!({
            "profileId": "named-source",
            "newId": "wire-copy",
        }))
        .expect("a payload without a name deserialises");
        assert!(legacy.name.is_none());
        let camel: DuplicateProfileRequestDto = serde_json::from_value(serde_json::json!({
            "profileId": "named-source",
            "newId": "wire-named-copy",
            "name": "Wire Name",
        }))
        .expect("a payload with a name deserialises");
        assert_eq!(camel.name.as_deref(), Some("Wire Name"));

        // An unusable override is rejected before anything is written.
        let empty = duplicate_profile_for(&storage, "named-source", "rejected-copy", Some("   "))
            .expect_err("an empty name must be rejected");
        assert!(empty.contains("invalid profile name"), "{empty}");
        let too_long = duplicate_profile_for(
            &storage,
            "named-source",
            "rejected-copy",
            Some(&"n".repeat(200)),
        )
        .expect_err("an oversized name must be rejected");
        assert!(too_long.contains("invalid profile name"), "{too_long}");
        assert!(
            profiles_repo(&storage)
                .get("rejected-copy")
                .expect("reads the rejected target")
                .is_none(),
            "a rejected duplicate must write nothing"
        );
    }

    #[test]
    fn profile_assignment_drives_the_standards_scan() {
        let (_temp, storage, root) = fixture("scan-assignment");
        // A source file without the header block, and neither LICENSE nor
        // README, so both header and repository rules would fire.
        fs::write(root.join("main.rs"), b"fn main() {}\n").expect("writes a source file");
        let project_id = register_project_for_test(&storage, &root);
        let repo = profiles_repo(&storage);

        // Unassigned project: the neutral fallback carries no rules.
        let neutral = repo.get_for_project(project_id).expect("neutral profile");
        assert_eq!(neutral.id.as_str(), "neutral");
        let report = agentundo_ai::standards::scan_project(&root, &ScanLimits::default(), &neutral)
            .expect("scans the project");
        assert!(
            report.findings.is_empty(),
            "an unassigned project must not be scanned with AgentUndo conventions"
        );

        // One enabled custom rule: only that rule may produce findings.
        create_profile_for(
            &storage,
            create_request(
                "readme-only",
                vec![rule_dto("AU-REPO-002", "warning", "repository")],
            ),
        )
        .expect("creates the single-rule profile");
        assign(&storage, project_id, Some("readme-only"));
        let custom = repo.get_for_project(project_id).expect("custom profile");
        let report = agentundo_ai::standards::scan_project(&root, &ScanLimits::default(), &custom)
            .expect("scans the project");
        assert!(!report.findings.is_empty(), "the README rule must fire");
        assert!(
            report
                .findings
                .iter()
                .all(|finding| finding.rule.as_str() == "AU-REPO-002"),
            "only the enabled rule may produce findings"
        );

        // An explicit assignment to the built-in default applies its rules.
        assign(&storage, project_id, Some("agentundo-default"));
        let builtin = repo.get_for_project(project_id).expect("built-in profile");
        let report = agentundo_ai::standards::scan_project(&root, &ScanLimits::default(), &builtin)
            .expect("scans the project");
        let rule_ids: Vec<&str> = report
            .findings
            .iter()
            .map(|finding| finding.rule.as_str())
            .collect();
        assert!(rule_ids.contains(&"AU-HDR-001"), "{rule_ids:?}");
        assert!(rule_ids.contains(&"AU-REPO-001"), "{rule_ids:?}");
    }

    #[test]
    fn profile_helpers_validate_create_update_delete_and_assignment() {
        let (_temp, storage, root) = fixture("profile-validation");
        let project_id = register_project_for_test(&storage, &root);

        // Create rejects identifiers the core domain refuses.
        let invalid_id = create_profile_for(&storage, create_request("Bad Id", vec![]))
            .expect_err("an invalid id must be rejected");
        assert!(invalid_id.contains("invalid profile ID"), "{invalid_id}");

        // Create → update → get keeps the rule order the caller sent.
        create_profile_for(
            &storage,
            create_request(
                "ordered-rules",
                vec![
                    rule_dto("ZZ-9", "error", "custom"),
                    rule_dto("AA-1", "warning", "custom"),
                ],
            ),
        )
        .expect("creates the profile");
        update_profile_for(
            &storage,
            "ordered-rules",
            UpdateProfileRequestDto {
                name: "Ordered".to_owned(),
                description: "Ordered rules".to_owned(),
                base_profile: None,
                rules: vec![
                    rule_dto("ZZ-9", "error", "custom"),
                    rule_dto("MM-5", "warning", "custom"),
                    rule_dto("AA-1", "warning", "custom"),
                ],
            },
        )
        .expect("updates the profile");
        let fetched = list_profiles_for(&storage, project_id)
            .expect("lists profiles")
            .profiles
            .into_iter()
            .find(|profile| profile.id == "ordered-rules")
            .expect("the profile is listed");
        let ids: Vec<&str> = fetched.rules.iter().map(|rule| rule.id.as_str()).collect();
        assert_eq!(ids, ["ZZ-9", "MM-5", "AA-1"]);
        assert_eq!(fetched.version, 2);

        // Built-in profiles are protected from update and delete.
        let builtin_update = update_profile_for(
            &storage,
            "agentundo-default",
            UpdateProfileRequestDto {
                name: "Renamed".to_owned(),
                description: String::new(),
                base_profile: None,
                rules: vec![],
            },
        )
        .expect_err("a built-in profile cannot be updated");
        assert!(builtin_update.contains("built-in"), "{builtin_update}");

        let builtin_delete = delete_profile_for(&storage, "agentundo-default")
            .expect_err("a built-in profile cannot be deleted");
        assert!(builtin_delete.contains("built-in"), "{builtin_delete}");

        // Assignment rejects a project that is not in the registry.
        let unknown_project = set_project_profile_for(
            &storage,
            SetProjectProfileRequestDto {
                project_id: 999,
                profile_id: Some("neutral".to_owned()),
            },
        )
        .expect_err("an unknown project must be rejected");
        assert!(
            unknown_project.contains("does not exist"),
            "{unknown_project}"
        );

        // Assigning an unknown profile is rejected as well, without a row.
        let unknown_profile = set_project_profile_for(
            &storage,
            SetProjectProfileRequestDto {
                project_id,
                profile_id: Some("no-such-profile".to_owned()),
            },
        )
        .expect_err("an unknown profile must be rejected");
        assert!(
            unknown_profile.contains("cannot set project profile"),
            "{unknown_profile}"
        );
        assert_eq!(
            list_profiles_for(&storage, project_id)
                .expect("lists profiles")
                .selected_profile_id,
            None
        );
    }
}
