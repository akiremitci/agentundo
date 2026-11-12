// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: commands.rs
// Author: Ahmet Kiremitci
// Description: Tauri IPC commands exposed to the React frontend

use agentundo_core::{Project, ProjectRepository};
use serde::Serialize;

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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use agentundo_core::{ProjectId, ProjectName, Timestamp};

    use super::*;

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
}
