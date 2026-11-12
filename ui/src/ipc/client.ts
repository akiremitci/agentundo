/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: client.ts
 * Author: Ahmet Kiremitci
 * Description: Tauri IPC client with a browser preview fallback
 */

import { invoke } from '@tauri-apps/api/core';

import { IPC_COMMANDS, type AppVersionInfo, type IpcCommand, type ProjectSummary } from './types';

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

async function invokeCommand<T>(command: IpcCommand, fallback: () => T): Promise<T> {
    if (!isTauriRuntime()) {
        return fallback();
    }

    try {
        return await invoke<T>(command);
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
};
