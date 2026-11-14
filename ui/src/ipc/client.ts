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
    type AppVersionInfo,
    type IpcCommand,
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
} from './types';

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

/** Number of recovery history rows requested by the browser preview. */
export const DEFAULT_RECOVERY_HISTORY_LIMIT = 50;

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

type CommandArgs = Record<string, unknown> | undefined;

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
     * Lists registered projects.
     *
     * Storage wiring lands with the project screens in a later phase; until then
     * the browser preview returns an empty registry.
     */
    listProjects(): Promise<readonly ProjectSummary[]> {
        return invokeCommand<readonly ProjectSummary[]>(IPC_COMMANDS.listProjects, () => []);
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
};
