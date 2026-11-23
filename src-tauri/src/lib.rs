// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Tauri application builder and IPC command registration

//! Desktop shell of AgentUndo.
//!
//! This crate owns the window, the IPC surface and the glue that calls the
//! public APIs of `agentundo-core`, `agentundo-storage` and `agentundo-recovery`.
//! It contains no business rules and no SQL: persistence stays in the storage
//! crate and recovery planning stays in the recovery crate.

mod activity;
mod commands;
mod recovery;
mod state;

pub use activity::{
    activity_agents, activity_detail, activity_page, ActivityChangeSetDto, ActivityEntryDto,
    ActivityFileDto, ActivityPageDto, ActivityRequestDto,
};
pub use commands::{
    app_version, create_profile, delete_profile, duplicate_profile, list_profiles, list_projects,
    register_project, remove_project, set_project_profile, standards_scan, storage_info,
    update_profile, AppVersionInfo, CreateProfileRequestDto, DeleteProfileResponseDto,
    DuplicateProfileRequestDto, ListProfilesResponseDto, ProfileRuleDto, ProjectRemovalSummary,
    ProjectSummary, SetProjectProfileRequestDto, SetProjectProfileResponseDto, StandardsCountsDto,
    StandardsFindingDto, StandardsProfileDto, StandardsRuleDto, StandardsScanReportDto,
    StorageInfoDto, UpdateProfileRequestDto,
};
pub use recovery::{
    list_sessions, recovery_apply, recovery_crash_recover, recovery_history, recovery_plan,
    recovery_status, RecoveryApplyOutcomeDto, RecoveryApplyRequestDto, RecoveryDirection,
    RecoveryFileActionDto, RecoveryOperationDto, RecoveryPlanConflictDto, RecoveryPlanDto,
    RecoveryPlanRequestDto, RecoveryPlannedFileDto, RecoveryScopeDto, RecoveryScopeRequestDto,
    RecoveryScopeValueDto, RecoverySessionDto, RecoveryStatusDto,
};
pub use state::AppState;

/// Starts the desktop application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::app_version,
            commands::storage_info,
            commands::list_projects,
            commands::register_project,
            commands::remove_project,
            commands::standards_scan,
            commands::list_profiles,
            commands::create_profile,
            commands::duplicate_profile,
            commands::update_profile,
            commands::delete_profile,
            commands::set_project_profile,
            activity::activity_page,
            activity::activity_detail,
            activity::activity_agents,
            recovery::recovery_status,
            recovery::recovery_history,
            recovery::list_sessions,
            recovery::recovery_plan,
            recovery::recovery_apply,
            recovery::recovery_crash_recover
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the AgentUndo desktop shell");
}
