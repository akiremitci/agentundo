// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Tauri application builder and IPC command registration

//! Desktop shell of AgentUndo.
//!
//! This crate owns the window, the tray icon, the IPC surface and the glue that
//! calls the public APIs of `agentundo-core`, `agentundo-storage` and
//! `agentundo-recovery`. It contains no business rules and no SQL: persistence
//! stays in the storage crate and recovery planning stays in the recovery crate.
//!
//! The window is a view, not the application. Closing it hides it; the tray and
//! the background monitor keep working until the user explicitly quits.

mod activity;
mod commands;
mod desktop;
mod improvement;
mod integration_runtime;
mod live;
mod monitor;
mod recovery;
mod review;
mod state;
mod tray;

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
pub use desktop::{
    desktop_set_locale, monitor_set_paused, monitor_set_watcher, monitor_status,
    startup_set_autostart, startup_status, DesktopState, StartupStatusDto,
};
pub use improvement::{
    improvement_apply, improvement_apply_preview, improvement_cancel, improvement_change_apply,
    improvement_change_plan, improvement_detail, improvement_history, improvement_preview,
    improvement_proposal_status, improvement_start, ImprovementApplicationDto,
    ImprovementApplyOutcomeDto, ImprovementApplyPreviewDto, ImprovementApplyPreviewFileDto,
    ImprovementApplyRequestDto, ImprovementApplySelectionDto, ImprovementChangeApplyRequestDto,
    ImprovementChangeFileDto, ImprovementChangeOutcomeDto, ImprovementChangePlanDto,
    ImprovementChangePlanRequestDto, ImprovementDetailDto, ImprovementEstimateDto,
    ImprovementEventDto, ImprovementFindingDto, ImprovementOmittedDto, ImprovementPreviewDto,
    ImprovementPreviewFileDto, ImprovementProposalDto, ImprovementRequestDto, ImprovementSecretDto,
    ImprovementService, ImprovementSessionDto, ImprovementStartRequestDto, ImprovementStartedDto,
    ProposalStatusRequestDto,
};
pub use integration_runtime::{
    integration_set_enabled, integration_status, IntegrationAdapterDto,
    IntegrationCapabilityRowDto, IntegrationLiveEvent, IntegrationService,
};
pub use live::{
    live_events, live_snapshot, LiveAdapterHealthDto, LiveAgentDto, LiveBucketDto,
    LiveCapabilityDto, LiveCountsDto, LiveDistributionDto, LiveEventDto, LiveEventsPageDto,
    LiveEventsRequestDto, LiveFilterDto, LiveHealthDto, LiveModelSwitchDto, LiveService,
    LiveSnapshotDto, LiveSnapshotRequestDto, LiveTokenUsageDto,
};
pub use monitor::{Monitor, MonitorStatus};
pub use recovery::{
    list_sessions, recovery_apply, recovery_crash_recover, recovery_history, recovery_plan,
    recovery_status, recovery_tree, RecoveryApplyOutcomeDto, RecoveryApplyRequestDto,
    RecoveryDirection, RecoveryFileActionDto, RecoveryOperationDto, RecoveryPlanConflictDto,
    RecoveryPlanDto, RecoveryPlanRequestDto, RecoveryPlannedFileDto, RecoveryScopeDto,
    RecoveryScopeRequestDto, RecoveryScopeValueDto, RecoverySessionDto, RecoveryStatusDto,
    RecoveryTreeNodeDto, RecoveryTreePageDto, RecoveryTreeRequestDto,
};
pub use review::{
    ai_finding_history, ai_finding_status, ai_provider_delete, ai_provider_list,
    ai_provider_models_save, ai_provider_refresh_models, ai_provider_save, ai_review_cancel,
    ai_review_categories, ai_review_detail, ai_review_history, ai_review_preview, ai_review_start,
    AiProviderDto, AiProviderModelsSaveRequestDto, AiProviderSaveRequestDto, FindingStatusEventDto,
    FindingStatusRequestDto, ProviderModelDto, ReviewCoveredFileDto, ReviewDetailDto,
    ReviewEstimateDto, ReviewEventDto, ReviewFileDiffDto, ReviewFindingDto,
    ReviewHistoryRequestDto, ReviewOmittedDto, ReviewPreviewDto, ReviewPreviewFileDto,
    ReviewPreviewRequestDto, ReviewScopeDto, ReviewSecretWarningDto, ReviewService,
    ReviewStartRequestDto, ReviewStartedDto, ReviewSummaryDto,
};
pub use state::AppState;

use tauri::Manager;

/// Starts the desktop application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    // The single-instance guard must be the first plugin: a second launch must
    // focus the running window instead of starting a second watcher and a
    // second writer against the same database.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        desktop::show_main_window(app);
    }));

    let builder = builder.plugin(tauri_plugin_autostart::init(
        tauri_plugin_autostart::MacosLauncher::LaunchAgent,
        Some(vec!["--background"]),
    ));

    builder
        .manage(AppState::new())
        .manage(Monitor::new())
        .manage(DesktopState::new())
        .manage(IntegrationService::new())
        .manage(LiveService::new())
        .manage(ReviewService::new())
        .manage(ImprovementService::new())
        .setup(|app| {
            tray::setup(app.handle())?;
            desktop::initialise(app.handle());
            integration_runtime::initialise(app.handle());
            review::initialise(app.handle());
            improvement::initialise(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window hides it; only the explicit quit path may
            // really close it. This keeps the tray and the monitor alive.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                if !app.state::<DesktopState>().is_quitting() {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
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
            recovery::recovery_crash_recover,
            recovery::recovery_tree,
            desktop::monitor_status,
            desktop::monitor_set_paused,
            desktop::monitor_set_watcher,
            desktop::startup_status,
            desktop::startup_set_autostart,
            desktop::desktop_set_locale,
            integration_runtime::integration_status,
            integration_runtime::integration_set_enabled,
            live::live_snapshot,
            live::live_events,
            review::ai_review_categories,
            review::ai_review_preview,
            review::ai_review_start,
            review::ai_review_cancel,
            review::ai_review_history,
            review::ai_review_detail,
            review::ai_review_file_diff,
            review::ai_finding_status,
            review::ai_finding_history,
            review::ai_provider_list,
            review::ai_provider_save,
            review::ai_provider_delete,
            review::ai_provider_models_save,
            review::ai_provider_refresh_models,
            improvement::improvement_preview,
            improvement::improvement_start,
            improvement::improvement_cancel,
            improvement::improvement_history,
            improvement::improvement_detail,
            improvement::improvement_proposal_status,
            improvement::improvement_apply_preview,
            improvement::improvement_apply,
            improvement::improvement_change_plan,
            improvement::improvement_change_apply
        ])
        .build(tauri::generate_context!())
        .expect("failed to build the AgentUndo desktop shell")
        .run(|app, event| match event {
            // Every exit path ends here: Cmd+Q, the OS quit, the tray menu and
            // `app.exit`. The watcher is stopped and joined first, so a batch
            // that is being recorded is finished instead of cut in half. An
            // apply that is still running defers the exit instead.
            tauri::RunEvent::ExitRequested { api, .. } => {
                let state = app.state::<DesktopState>();
                if state.defer_exit_if_recovery_running() {
                    api.prevent_exit();
                    return;
                }
                state.begin_quit();
                app.state::<IntegrationService>().shutdown();
                app.state::<Monitor>().shutdown();
            }
            tauri::RunEvent::Exit => {
                app.state::<IntegrationService>().shutdown();
                app.state::<Monitor>().shutdown();
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => desktop::show_main_window(app),
            _ => {}
        });
}
