/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: client.ts
 * Author: Ahmet Kiremitci
 * Description: Tauri IPC client with a browser preview fallback
 */

import { invoke } from '@tauri-apps/api/core';

import {
    IPC_COMMANDS,
    type ActivityChangeSetDto,
    type ActivityPageDto,
    type ActivityRequestDto,
    type AiFindingStatusEventDto,
    type AiFindingStatusRequestDto,
    type AiProviderDto,
    type AiProviderModelDto,
    type AiProviderModelsSaveRequestDto,
    type AiProviderSaveRequestDto,
    type AiReviewDetailDto,
    type AiReviewFileDiffDto,
    type AiReviewHistoryRequestDto,
    type AiReviewPreviewDto,
    type AiReviewPreviewRequestDto,
    type AiReviewStartRequestDto,
    type AiReviewStartedDto,
    type AiReviewSummaryDto,
    type AppVersionInfo,
    type CreateProfileRequestDto,
    type DeleteProfileResponseDto,
    type DuplicateProfileRequestDto,
    type IpcCommand,
    type IntegrationAdapterDto,
    type LiveEventsPageDto,
    type LiveEventsRequestDto,
    type LiveSnapshotDto,
    type LiveSnapshotRequestDto,
    type ListProfilesResponseDto,
    type MonitorStatusDto,
    type ProjectRemovalSummary,
    type ProjectSummary,
    type RecoveryApplyOutcomeDto,
    type RecoveryApplyRequestDto,
    type RecoveryOperationDto,
    type RecoveryPlanDto,
    type RecoveryPlanRequestDto,
    type RecoveryScopeDto,
    type RecoveryScopeRequestDto,
    type RecoverySessionDto,
    type RecoveryStatusDto,
    type RecoveryTreePageDto,
    type RecoveryTreeRequestDto,
    type SetProjectProfileRequestDto,
    type SetProjectProfileResponseDto,
    type StandardsProfileDto,
    type StandardsScanReportDto,
    type StartupStatusDto,
    type StorageInfoDto,
    type UpdateProfileRequestDto,
} from './types';
import type {
    ImprovementApplyOutcomeDto,
    ImprovementApplyPreviewDto,
    ImprovementApplyRequestDto,
    ImprovementChangeApplyRequestDto,
    ImprovementChangeOutcomeDto,
    ImprovementChangePlanDto,
    ImprovementChangePlanRequestDto,
    ImprovementDetailDto,
    ImprovementPreviewDto,
    ImprovementProposalDto,
    ImprovementRequestDto,
    ImprovementSessionDto,
    ImprovementStartRequestDto,
    ImprovementStartedDto,
    ProposalStatusRequestDto,
} from './improvement';

/** Thrown when an IPC command fails inside the desktop shell. */
export class IpcError extends Error {
    readonly command: IpcCommand;

    constructor(command: IpcCommand, cause: unknown) {
        super(describeCause(cause));
        this.name = 'IpcError';
        this.command = command;
    }
}

function describeCause(cause: unknown): string {
    if (cause instanceof Error) {
        return cause.message;
    }
    if (typeof cause === 'string' && cause.trim() !== '') {
        return cause;
    }
    return 'The desktop backend did not return a usable response.';
}

/**
 * Detects the Tauri webview. Plain browsers (unit tests, `vite dev`) do not
 * expose the internal bridge, so the IPC layer serves read-only placeholder
 * data instead of failing.
 */
export function isTauriRuntime(): boolean {
    return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/**
 * Version information used when no desktop shell is attached.
 *
 * The desktop contract types `tauriVersion` as a string because the Rust
 * command always reports one. A plain browser has no Tauri runtime, so the
 * preview value is deliberately `null` and the constant is cast to keep the
 * strict IPC type meaningful for real backend responses.
 */
export const BROWSER_PREVIEW_VERSION = {
    name: 'AgentUndo',
    version: '0.0.0-browser',
    tauriVersion: null,
} as unknown as AppVersionInfo;

/**
 * Storage information used when no desktop shell is attached.
 *
 * A plain browser has no AgentUndo data directory at all, so the preview
 * reports a clearly marked placeholder path and `exists: false` instead of a
 * plausible-looking local path that would never be read or written.
 */
export const BROWSER_PREVIEW_STORAGE_INFO: StorageInfoDto = {
    dataDir: 'browser-preview://no-data-directory',
    exists: false,
};

/** Preview report served outside the desktop shell. */
export const BROWSER_PREVIEW_STANDARDS_REPORT: StandardsScanReportDto = {
    projectId: 0,
    root: 'browser-preview://no-project',
    scannedFiles: 0,
    skippedFiles: 0,
    findings: [],
    rules: [],
    counts: { errors: 0, warnings: 0 },
    truncated: false,
};

/** Number of recovery history rows requested by the browser preview. */
export const DEFAULT_RECOVERY_HISTORY_LIMIT = 50;

/** Deterministic empty activity page served outside the desktop shell. */
export const BROWSER_PREVIEW_ACTIVITY_PAGE: ActivityPageDto = { entries: [], total: 0 };

/** Deterministic status served outside the desktop shell. */
export function browserPreviewStatus(projectId: number): RecoveryStatusDto {
    return {
        projectId,
        planned: 0,
        applying: 0,
        applied: 0,
        failed: 0,
        rolledBack: 0,
        total: 0,
        latest: null,
        lockHeld: false,
        lockHolderPid: null,
        lockHolderAgeMs: null,
        lockHolderOwnsProcess: null,
        lockHolderLiveness: null,
        lockStale: false,
        latestChangeSetId: null,
    };
}

function previewScope(scope: RecoveryScopeRequestDto): RecoveryScopeDto {
    return {
        kind: scope.kind,
        value: scope.value === undefined ? null : String(scope.value),
    };
}

/** Deterministic, empty plan served outside the desktop shell. */
export function browserPreviewPlan(
    projectId: number,
    request: RecoveryPlanRequestDto,
): RecoveryPlanDto {
    return {
        direction: request.direction,
        isRedo: request.direction === 'redo',
        projectId,
        requestedScope: previewScope(request.scope),
        resolvedScope: previewScope(request.scope),
        changeSetIds: [],
        summary: '',
        fingerprint: 'sha256:browser-preview',
        files: [],
        conflicts: [],
        actionableCount: 0,
        idempotentCount: 0,
    };
}

/** Deterministic outcome served outside the desktop shell. */
export const BROWSER_PREVIEW_APPLY_OUTCOME: RecoveryApplyOutcomeDto = {
    result: 'conflict',
    operationId: null,
    message: '',
    fileResults: {},
    conflicts: [],
    safetySnapshots: {},
    safetySnapshotCount: 0,
};


/** Adapter list served outside the desktop shell: no adapters are attached. */
export const BROWSER_PREVIEW_INTEGRATIONS: readonly IntegrationAdapterDto[] = [];

/** Live snapshot served outside the desktop shell: no recorded telemetry. */
export const BROWSER_PREVIEW_LIVE: LiveSnapshotDto = {
    generatedAt: 0,
    fromMs: 0,
    toMs: 0,
    bucketMs: 60_000,
    counts: {
        monitoredProjects: 0,
        detectedTools: 0,
        connectedTools: 0,
        activeTools: 0,
        activeAgents: 0,
        activeSubagents: 0,
        activeModels: 0,
        activeSessions: 0,
        activeTasks: 0,
        changedFiles: 0,
        recordedOperations: 0,
        changeSets: 0,
        linesAdded: 0,
        linesRemoved: 0,
        incompleteLineStats: 0,
        modelSwitches: 0,
        recoveryConflicts: 0,
        recoveryApplied: 0,
        tokenUsage: { input: 0, output: 0, reportingSegments: 0, supported: false },
    },
    agents: [],
    series: [],
    tools: [],
    agentDistribution: [],
    modelDistribution: [],
    modelSwitches: [],
    health: {
        watcherState: 'active',
        watcherEnabled: false,
        watcherRunning: false,
        watchedProjects: 0,
        lastRecordedAt: null,
        lastError: null,
        monitoredProjects: 0,
        adapters: [],
        lastSuccessfulPoll: null,
        lastEventAt: null,
        pollingIntervalMs: 5_000,
        paused: false,
        pendingEvents: null,
        limitations: [],
    },
};

/** Monitor status served outside the desktop shell: nothing is monitored. */
export const BROWSER_PREVIEW_MONITOR: MonitorStatusDto = {
    state: 'active',
    watcherEnabled: false,
    watcherRunning: false,
    watchedProjects: 0,
    lastRecordedAt: null,
    lastError: null,
};

/** Auto-start status served outside the desktop shell: not supported. */
export const BROWSER_PREVIEW_STARTUP: StartupStatusDto = {
    autostartEnabled: false,
    autostartSupported: false,
    message: null,
};

type CommandArgs = Record<string, unknown> | undefined;

/**
 * Refuses a registry write outside the desktop shell.
 *
 * Registering or removing a project changes persistent state, so the browser
 * preview deliberately fails with a clear message instead of inventing a
 * result the real registry would never contain.
 */
function refuseRegistryWrite(command: IpcCommand): never {
    throw new IpcError(
        command,
        'This action requires the desktop shell; the project registry was not changed.',
    );
}

/**
 * Refuses a read that only the desktop shell can answer honestly.
 *
 * Returning a fabricated record would let the browser preview show data the
 * real backend never stored, so the call fails with a clear message instead.
 */
function refusePreviewRead(command: IpcCommand, message: string): never {
    throw new IpcError(command, message);
}

/**
 * Refuses a desktop lifecycle write outside the desktop shell.
 *
 * Monitoring state, the watcher and the login item only exist in the real
 * process, so the preview fails clearly instead of pretending to have changed
 * something the user would then believe.
 */
function refuseDesktopWrite(command: IpcCommand): never {
    throw new IpcError(
        command,
        'This action requires the desktop shell; no monitoring state was changed.',
    );
}

async function invokeCommand<T>(
    command: IpcCommand,
    fallback: () => T,
    args?: CommandArgs,
): Promise<T> {
    if (!isTauriRuntime()) {
        return fallback();
    }

    try {
        return args ? await invoke<T>(command, args) : await invoke<T>(command);
    } catch (cause) {
        throw new IpcError(command, cause);
    }
}

/** Typed wrapper around the commands exposed by the desktop shell. */
export const ipc = {
    /** Reads the application and Tauri versions. */
    appVersion(): Promise<AppVersionInfo> {
        return invokeCommand(IPC_COMMANDS.appVersion, () => BROWSER_PREVIEW_VERSION);
    },

    /**
     * Reads the resolved data directory and whether it exists on disk.
     *
     * The backend reports the path only; resolving it never creates the
     * directory and never opens the database.
     */
    storageInfo(): Promise<StorageInfoDto> {
        return invokeCommand(IPC_COMMANDS.storageInfo, () => BROWSER_PREVIEW_STORAGE_INFO);
    },

    /**
     * Scans a project against the standards profile assigned to it.
     *
     * The scan is read-only and bounded; the backend resolves which profile
     * applies to the project, so the caller only supplies the project id.
     */
    standardsScan(projectId: number): Promise<StandardsScanReportDto> {
        return invokeCommand(IPC_COMMANDS.standardsScan, () => BROWSER_PREVIEW_STANDARDS_REPORT, { projectId });
    },

    /** Lists the active projects of the registry. */
    listProjects(): Promise<readonly ProjectSummary[]> {
        return invokeCommand<readonly ProjectSummary[]>(IPC_COMMANDS.listProjects, () => []);
    },

    /**
     * Registers a project folder and returns the stored registry entry.
     *
     * Re-registering a folder that was previously removed reactivates the
     * original project, so the returned identifier and its history survive.
     */
    registerProject(root: string, name?: string): Promise<ProjectSummary> {
        const args: CommandArgs = name === undefined ? { root } : { root, name };
        return invokeCommand(
            IPC_COMMANDS.registerProject,
            () => refuseRegistryWrite(IPC_COMMANDS.registerProject),
            args,
        );
    },

    /**
     * Removes a project from the active registry.
     *
     * Registry-only: the project folder, its files and all recorded history are
     * preserved. `removed: false` means the id was unknown or already removed.
     */
    removeProject(projectId: number): Promise<ProjectRemovalSummary> {
        return invokeCommand(
            IPC_COMMANDS.removeProject,
            () => refuseRegistryWrite(IPC_COMMANDS.removeProject),
            { projectId },
        );
    },

    /**
     * Reads one page of the recorded activity history, newest first.
     *
     * The backend applies every filter and the pagination window; the total
     * count always describes the filters, not the page.
     */
    activityPage(request: ActivityRequestDto): Promise<ActivityPageDto> {
        return invokeCommand(
            IPC_COMMANDS.activityPage,
            () => BROWSER_PREVIEW_ACTIVITY_PAGE,
            { request },
        );
    },

    /**
     * Reads the context and changed files of one recorded change set.
     *
     * A detail read only follows a listed entry, which a browser preview never
     * provides, so the preview refuses instead of inventing a change set.
     */
    activityDetail(changeSetId: number): Promise<ActivityChangeSetDto> {
        return invokeCommand(
            IPC_COMMANDS.activityDetail,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.activityDetail,
                    'Reopen the screen in the desktop shell to read a change set.',
                ),
            { changeSetId },
        );
    },

    /** Lists the agent names recorded on sessions, for the filter dropdown. */
    activityAgents(projectId: number | null): Promise<readonly string[]> {
        return invokeCommand<readonly string[]>(
            IPC_COMMANDS.activityAgents,
            () => [],
            { projectId },
        );
    },

    /** Reads the recovery journal summary of a project. */
    recoveryStatus(projectId: number): Promise<RecoveryStatusDto> {
        return invokeCommand(
            IPC_COMMANDS.recoveryStatus,
            () => browserPreviewStatus(projectId),
            { projectId },
        );
    },

    /** Reads the newest recovery operations of a project, newest first. */
    recoveryHistory(
        projectId: number,
        limit: number = DEFAULT_RECOVERY_HISTORY_LIMIT,
    ): Promise<readonly RecoveryOperationDto[]> {
        return invokeCommand<readonly RecoveryOperationDto[]>(
            IPC_COMMANDS.recoveryHistory,
            () => [],
            { projectId, limit },
        );
    },

    /** Lists the sessions that recorded changes in a project. */
    recoverySessions(projectId: number): Promise<readonly RecoverySessionDto[]> {
        return invokeCommand<readonly RecoverySessionDto[]>(
            IPC_COMMANDS.listSessions,
            () => [],
            { projectId },
        );
    },

    /** Loads one level of the hierarchical tracking tree. */
    recoveryTree(
        projectId: number,
        request: RecoveryTreeRequestDto,
    ): Promise<RecoveryTreePageDto> {
        return invokeCommand(
            IPC_COMMANDS.recoveryTree,
            () => ({ nodes: [], total: 0 }),
            { projectId, request },
        );
    },

    /** Plans an undo or redo operation without writing anything. */
    recoveryPlan(
        projectId: number,
        request: RecoveryPlanRequestDto,
    ): Promise<RecoveryPlanDto> {
        return invokeCommand(
            IPC_COMMANDS.recoveryPlan,
            () => browserPreviewPlan(projectId, request),
            { projectId, request },
        );
    },

    /** Applies an undo or redo operation after explicit confirmation. */
    recoveryApply(
        projectId: number,
        request: RecoveryApplyRequestDto,
    ): Promise<RecoveryApplyOutcomeDto> {
        return invokeCommand(
            IPC_COMMANDS.recoveryApply,
            () => BROWSER_PREVIEW_APPLY_OUTCOME,
            { projectId, request },
        );
    },

    /** Reconciles journal operations interrupted by a crash. */
    recoveryCrashRecover(projectId: number): Promise<readonly RecoveryOperationDto[]> {
        return invokeCommand<readonly RecoveryOperationDto[]>(
            IPC_COMMANDS.recoveryCrashRecover,
            () => [],
            { projectId },
        );
    },

    /** Lists all available profiles and the selected one for a project. */
    listProfiles(projectId: number): Promise<ListProfilesResponseDto> {
        return invokeCommand<ListProfilesResponseDto>(
            IPC_COMMANDS.listProfiles,
            () => ({ profiles: [], selectedProfileId: null }),
            { projectId },
        );
    },

    /** Creates a new custom profile. */
    createProfile(request: CreateProfileRequestDto): Promise<StandardsProfileDto> {
        return invokeCommand<StandardsProfileDto>(
            IPC_COMMANDS.createProfile,
            () => refuseRegistryWrite(IPC_COMMANDS.createProfile),
            { request },
        );
    },

    /** Updates an existing custom profile. */
    updateProfile(profileId: string, request: UpdateProfileRequestDto): Promise<StandardsProfileDto> {
        return invokeCommand<StandardsProfileDto>(
            IPC_COMMANDS.updateProfile,
            () => refuseRegistryWrite(IPC_COMMANDS.updateProfile),
            { profileId, request },
        );
    },

    /** Deletes a custom profile. */
    deleteProfile(profileId: string): Promise<DeleteProfileResponseDto> {
        return invokeCommand<DeleteProfileResponseDto>(
            IPC_COMMANDS.deleteProfile,
            () => refuseRegistryWrite(IPC_COMMANDS.deleteProfile),
            { profileId },
        );
    },

    /**
     * Copies a profile (built-in or custom) into a new custom profile.
     *
     * The source profile is never modified; the backend rejects an invalid or
     * already taken target identifier before writing anything.
     */
    duplicateProfile(request: DuplicateProfileRequestDto): Promise<StandardsProfileDto> {
        return invokeCommand<StandardsProfileDto>(
            IPC_COMMANDS.duplicateProfile,
            () => refuseRegistryWrite(IPC_COMMANDS.duplicateProfile),
            { ...request },
        );
    },

    /** Sets the active profile for a project. */
    setProjectProfile(request: SetProjectProfileRequestDto): Promise<SetProjectProfileResponseDto> {
        return invokeCommand<SetProjectProfileResponseDto>(
            IPC_COMMANDS.setProjectProfile,
            () => refuseRegistryWrite(IPC_COMMANDS.setProjectProfile),
            { request },
        );
    },

    /** Reads the current monitoring status. */
    monitorStatus(): Promise<MonitorStatusDto> {
        return invokeCommand(
            IPC_COMMANDS.monitorStatus,
            () => BROWSER_PREVIEW_MONITOR,
        );
    },

    /** Pauses or resumes monitoring and returns the new status. */
    monitorSetPaused(paused: boolean): Promise<MonitorStatusDto> {
        return invokeCommand(
            IPC_COMMANDS.monitorSetPaused,
            () => refuseDesktopWrite(IPC_COMMANDS.monitorSetPaused),
            { paused },
        );
    },

    /** Enables or disables the experimental watcher and returns the new status. */
    monitorSetWatcher(enabled: boolean): Promise<MonitorStatusDto> {
        return invokeCommand(
            IPC_COMMANDS.monitorSetWatcher,
            () => refuseDesktopWrite(IPC_COMMANDS.monitorSetWatcher),
            { enabled },
        );
    },

    /** Reads the auto-start state from the operating system. */
    startupStatus(): Promise<StartupStatusDto> {
        return invokeCommand(
            IPC_COMMANDS.startupStatus,
            () => BROWSER_PREVIEW_STARTUP,
        );
    },

    /** Enables or disables auto-start and returns what the OS reports. */
    startupSetAutostart(enabled: boolean): Promise<StartupStatusDto> {
        return invokeCommand(
            IPC_COMMANDS.startupSetAutostart,
            () => refuseDesktopWrite(IPC_COMMANDS.startupSetAutostart),
            { enabled },
        );
    },


    /** Reads the honest status of every bundled tool adapter. */
    integrationStatus(): Promise<readonly IntegrationAdapterDto[]> {
        return invokeCommand(
            IPC_COMMANDS.integrationStatus,
            () => BROWSER_PREVIEW_INTEGRATIONS,
        );
    },

    /** Enables or disables one adapter and returns the refreshed list. */
    integrationSetEnabled(
        tool: string,
        enabled: boolean,
    ): Promise<readonly IntegrationAdapterDto[]> {
        return invokeCommand(
            IPC_COMMANDS.integrationSetEnabled,
            () => refuseDesktopWrite(IPC_COMMANDS.integrationSetEnabled),
            { tool, enabled },
        );
    },

    /** Reads one bounded live monitoring snapshot. */
    liveSnapshot(request: LiveSnapshotRequestDto): Promise<LiveSnapshotDto> {
        return invokeCommand(
            IPC_COMMANDS.liveSnapshot,
            () => BROWSER_PREVIEW_LIVE,
            { request },
        );
    },

    /** Reads the recent live event stream. */
    liveEvents(request: LiveEventsRequestDto): Promise<LiveEventsPageDto> {
        return invokeCommand(
            IPC_COMMANDS.liveEvents,
            () => ({ generatedAt: 0, events: [] }),
            { request },
        );
    },

    /** Lists the review categories the backend accepts. */
    reviewCategories(): Promise<readonly string[]> {
        return invokeCommand<readonly string[]>(
            IPC_COMMANDS.reviewCategories,
            () => [],
        );
    },

    /**
     * Builds a review preview without calling a model.
     *
     * The preview resolves the scope against recorded changes, so a browser
     * preview refuses instead of inventing a file list the backend never built.
     */
    reviewPreview(request: AiReviewPreviewRequestDto): Promise<AiReviewPreviewDto> {
        return invokeCommand(
            IPC_COMMANDS.reviewPreview,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.reviewPreview,
                    'Open the screen in the desktop shell to preview a review.',
                ),
            { request },
        );
    },

    /** Starts a review after the preview was confirmed. */
    reviewStart(request: AiReviewStartRequestDto): Promise<AiReviewStartedDto> {
        return invokeCommand(
            IPC_COMMANDS.reviewStart,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.reviewStart,
                    'Open the screen in the desktop shell to start a review.',
                ),
            { request },
        );
    },

    /** Cancels a running review and returns whether it was still running. */
    reviewCancel(reviewId: number): Promise<boolean> {
        return invokeCommand<boolean>(
            IPC_COMMANDS.reviewCancel,
            () => false,
            { reviewId },
        );
    },

    /** Reads the stored review history of one project. */
    reviewHistory(request: AiReviewHistoryRequestDto): Promise<readonly AiReviewSummaryDto[]> {
        return invokeCommand<readonly AiReviewSummaryDto[]>(
            IPC_COMMANDS.reviewHistory,
            () => [],
            { request },
        );
    },

    /** Reads one stored review with its covered files and findings. */
    reviewDetail(reviewId: number): Promise<AiReviewDetailDto> {
        return invokeCommand(
            IPC_COMMANDS.reviewDetail,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.reviewDetail,
                    'Open the screen in the desktop shell to read a review.',
                ),
            { reviewId },
        );
    },

    /** Rebuilds the recorded diff of one reviewed file. */
    reviewFileDiff(
        reviewId: number,
        changeSetId: number,
        path: string,
    ): Promise<AiReviewFileDiffDto> {
        return invokeCommand(
            IPC_COMMANDS.reviewFileDiff,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.reviewFileDiff,
                    'Open the screen in the desktop shell to read a review diff.',
                ),
            { reviewId, changeSetId, path },
        );
    },

    /** Changes the user visible status of a finding. */
    findingStatus(
        request: AiFindingStatusRequestDto,
    ): Promise<AiReviewDetailDto['findings'][number]> {
        return invokeCommand(
            IPC_COMMANDS.findingStatus,
            () => refuseRegistryWrite(IPC_COMMANDS.findingStatus),
            { request },
        );
    },

    /** Reads the append-only audit trail of a finding status. */
    findingHistory(findingId: number): Promise<readonly AiFindingStatusEventDto[]> {
        return invokeCommand<readonly AiFindingStatusEventDto[]>(
            IPC_COMMANDS.findingHistory,
            () => [],
            { findingId },
        );
    },

    /** Lists configured providers with their declared models. */
    providerList(): Promise<readonly AiProviderDto[]> {
        return invokeCommand<readonly AiProviderDto[]>(
            IPC_COMMANDS.providerList,
            () => [],
        );
    },

    /** Creates or updates a provider and optionally stores its key. */
    providerSave(request: AiProviderSaveRequestDto): Promise<AiProviderDto> {
        return invokeCommand(
            IPC_COMMANDS.providerSave,
            () => refuseRegistryWrite(IPC_COMMANDS.providerSave),
            { request },
        );
    },

    /** Deletes a provider and its stored key. */
    providerDelete(providerId: number): Promise<boolean> {
        return invokeCommand<boolean>(
            IPC_COMMANDS.providerDelete,
            () => refuseRegistryWrite(IPC_COMMANDS.providerDelete),
            { providerId },
        );
    },

    /** Replaces the declared model list of a provider. */
    providerModelsSave(
        request: AiProviderModelsSaveRequestDto,
    ): Promise<readonly AiProviderModelDto[]> {
        return invokeCommand(
            IPC_COMMANDS.providerModelsSave,
            () => refuseRegistryWrite(IPC_COMMANDS.providerModelsSave),
            { request },
        );
    },

    /** Asks the provider for its model list and stores it. */
    providerRefreshModels(
        providerId: number,
    ): Promise<readonly AiProviderModelDto[]> {
        return invokeCommand(
            IPC_COMMANDS.providerRefreshModels,
            () => refuseRegistryWrite(IPC_COMMANDS.providerRefreshModels),
            { providerId },
        );
    },

    /**
     * Builds an improvement preview without calling a model.
     *
     * The preview resolves the scope against recorded changes, so a browser
     * preview refuses instead of inventing a file list the backend never built.
     */
    improvementPreview(request: ImprovementRequestDto): Promise<ImprovementPreviewDto> {
        return invokeCommand(
            IPC_COMMANDS.improvementPreview,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.improvementPreview,
                    'Open the screen in the desktop shell to preview an improvement.',
                ),
            { request },
        );
    },

    /** Starts an improvement after the preview was confirmed. */
    improvementStart(
        request: ImprovementStartRequestDto,
    ): Promise<ImprovementStartedDto> {
        return invokeCommand(
            IPC_COMMANDS.improvementStart,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.improvementStart,
                    'Open the screen in the desktop shell to start an improvement.',
                ),
            { request },
        );
    },

    /** Cancels a running improvement and returns whether it was still running. */
    improvementCancel(sessionId: number): Promise<boolean> {
        return invokeCommand<boolean>(
            IPC_COMMANDS.improvementCancel,
            () => false,
            { sessionId },
        );
    },

    /** Reads the stored improvement history of one project. */
    improvementHistory(
        projectId: number,
        limit = 50,
    ): Promise<readonly ImprovementSessionDto[]> {
        return invokeCommand<readonly ImprovementSessionDto[]>(
            IPC_COMMANDS.improvementHistory,
            () => [],
            { projectId, limit },
        );
    },

    /** Reads one stored improvement with its proposals and applications. */
    improvementDetail(sessionId: number): Promise<ImprovementDetailDto> {
        return invokeCommand(
            IPC_COMMANDS.improvementDetail,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.improvementDetail,
                    'Open the screen in the desktop shell to read an improvement.',
                ),
            { sessionId },
        );
    },

    /** Records the user's decision on one proposal. */
    improvementProposalStatus(
        request: ProposalStatusRequestDto,
    ): Promise<ImprovementProposalDto> {
        return invokeCommand(
            IPC_COMMANDS.improvementProposalStatus,
            () => refuseRegistryWrite(IPC_COMMANDS.improvementProposalStatus),
            { request },
        );
    },

    /** Previews the exact files an apply selection writes; nothing is written. */
    improvementApplyPreview(
        request: ImprovementApplyRequestDto,
    ): Promise<ImprovementApplyPreviewDto> {
        return invokeCommand(
            IPC_COMMANDS.improvementApplyPreview,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.improvementApplyPreview,
                    'Open the screen in the desktop shell to preview an application.',
                ),
            { request },
        );
    },

    /** Applies a reviewed proposal selection. */
    improvementApply(
        request: ImprovementApplyRequestDto,
    ): Promise<ImprovementApplyOutcomeDto> {
        return invokeCommand(
            IPC_COMMANDS.improvementApply,
            () => refuseRegistryWrite(IPC_COMMANDS.improvementApply),
            { request },
        );
    },

    /** Plans an undo or redo of one applied improvement. */
    improvementChangePlan(
        request: ImprovementChangePlanRequestDto,
    ): Promise<ImprovementChangePlanDto> {
        return invokeCommand(
            IPC_COMMANDS.improvementChangePlan,
            () =>
                refusePreviewRead(
                    IPC_COMMANDS.improvementChangePlan,
                    'Open the screen in the desktop shell to plan an undo.',
                ),
            { request },
        );
    },

    /** Applies a reviewed improvement undo or redo. */
    improvementChangeApply(
        request: ImprovementChangeApplyRequestDto,
    ): Promise<ImprovementChangeOutcomeDto> {
        return invokeCommand(
            IPC_COMMANDS.improvementChangeApply,
            () => refuseRegistryWrite(IPC_COMMANDS.improvementChangeApply),
            { request },
        );
    },

    /** Stores the locale used by the native tray menu. */
    desktopSetLocale(locale: string): Promise<void> {
        return invokeCommand<void>(
            IPC_COMMANDS.desktopSetLocale,
            () => undefined,
            { locale },
        );
    },
};
