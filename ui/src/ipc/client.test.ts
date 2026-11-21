/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: client.test.ts
 * Author: Ahmet Kiremitci
 * Description: Tests for the IPC client browser fallback and error handling
 */

import { afterEach, describe, expect, it, vi } from 'vitest';

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

import {
    BROWSER_PREVIEW_APPLY_OUTCOME,
    BROWSER_PREVIEW_STORAGE_INFO,
    BROWSER_PREVIEW_VERSION,
    DEFAULT_RECOVERY_HISTORY_LIMIT,
    IpcError,
    browserPreviewPlan,
    browserPreviewStatus,
    ipc,
    isTauriRuntime,
} from './client';

const TAURI_INTERNALS_KEY = '__TAURI_INTERNALS__';

function enterTauriRuntime(): void {
    Object.defineProperty(window, TAURI_INTERNALS_KEY, {
        configurable: true,
        value: {},
    });
}

afterEach(() => {
    Reflect.deleteProperty(window, TAURI_INTERNALS_KEY);
    invokeMock.mockReset();
});

describe('ipc client', () => {
    it('detects a plain browser runtime', () => {
        expect(isTauriRuntime()).toBe(false);
    });

    it('serves placeholder data instead of failing outside the desktop shell', async () => {
        await expect(ipc.appVersion()).resolves.toEqual(BROWSER_PREVIEW_VERSION);
        await expect(ipc.listProjects()).resolves.toEqual([]);
        expect(invokeMock).not.toHaveBeenCalled();
    });

    it('marks the preview data directory as absent instead of inventing one', async () => {
        await expect(ipc.storageInfo()).resolves.toEqual(BROWSER_PREVIEW_STORAGE_INFO);
        expect(BROWSER_PREVIEW_STORAGE_INFO.exists).toBe(false);
        expect(BROWSER_PREVIEW_STORAGE_INFO.dataDir).toContain('browser-preview');
        expect(invokeMock).not.toHaveBeenCalled();
    });

    it('reads the data directory through the registered command name', async () => {
        enterTauriRuntime();
        invokeMock.mockResolvedValue({ dataDir: '/data/agentundo', exists: true });

        await expect(ipc.storageInfo()).resolves.toEqual({
            dataDir: '/data/agentundo',
            exists: true,
        });
        expect(invokeMock).toHaveBeenLastCalledWith('storage_info');
    });

    it('calls the registered command names inside the desktop shell', async () => {
        enterTauriRuntime();
        invokeMock.mockResolvedValue([
            {
                id: 1,
                name: 'demo',
                root: '/work/demo',
                createdAt: '2026-01-01T00:00:00.000Z',
                updatedAt: '2026-01-01T00:00:00.000Z',
            },
        ]);

        const projects = await ipc.listProjects();

        expect(invokeMock).toHaveBeenCalledWith('list_projects');
        expect(projects).toHaveLength(1);
        expect(projects[0]?.name).toBe('demo');
    });

    it('normalizes backend failures into an IpcError', async () => {
        enterTauriRuntime();
        invokeMock.mockRejectedValue('database is locked');

        await expect(ipc.appVersion()).rejects.toBeInstanceOf(IpcError);
        await expect(ipc.appVersion()).rejects.toMatchObject({
            command: 'app_version',
            message: 'database is locked',
        });
    });
});

describe('project registry IPC commands', () => {
    it('refuses registry writes outside the desktop shell', async () => {
        await expect(ipc.registerProject('/work/demo')).rejects.toMatchObject({
            command: 'register_project',
            message: expect.stringContaining('requires the desktop shell'),
        });
        await expect(ipc.removeProject(1)).rejects.toMatchObject({
            command: 'remove_project',
            message: expect.stringContaining('requires the desktop shell'),
        });
        expect(invokeMock).not.toHaveBeenCalled();
    });

    it('passes camelCase arguments to the registered command names', async () => {
        enterTauriRuntime();
        invokeMock.mockResolvedValueOnce({
            id: 1,
            name: 'demo',
            root: '/work/demo',
            createdAt: '2026-01-01T00:00:00.000Z',
            updatedAt: '2026-01-01T00:00:00.000Z',
        });

        await ipc.registerProject('/work/demo', 'Demo');
        expect(invokeMock).toHaveBeenLastCalledWith('register_project', {
            root: '/work/demo',
            name: 'Demo',
        });

        await ipc.registerProject('/work/demo');
        expect(invokeMock).toHaveBeenLastCalledWith('register_project', { root: '/work/demo' });

        invokeMock.mockResolvedValueOnce({ id: 1, removed: true });
        await expect(ipc.removeProject(1)).resolves.toEqual({ id: 1, removed: true });
        expect(invokeMock).toHaveBeenLastCalledWith('remove_project', { projectId: 1 });
    });
});

describe('recovery IPC commands', () => {
    const planRequest = { direction: 'undo' as const, scope: { kind: 'project' as const } };
    const applyRequest = {
        ...planRequest,
        allowRestoreAnyway: false,
        fingerprint: 'sha256:abc',
        resolutions: [
            { path: 'src/lib.rs', resolution: 'keep_current' as const },
            { path: 'docs/readme.md', resolution: 'restore_anyway' as const },
        ],
        confirm: true,
    };

    it('serves deterministic fallbacks outside the desktop shell', async () => {
        await expect(ipc.recoveryStatus(3)).resolves.toEqual(browserPreviewStatus(3));
        await expect(ipc.recoveryHistory(3)).resolves.toEqual([]);
        await expect(ipc.recoverySessions(3)).resolves.toEqual([]);
        await expect(ipc.recoveryPlan(3, planRequest)).resolves.toEqual(
            browserPreviewPlan(3, planRequest),
        );
        await expect(ipc.recoveryApply(3, applyRequest)).resolves.toEqual(
            BROWSER_PREVIEW_APPLY_OUTCOME,
        );
        await expect(ipc.recoveryCrashRecover(3)).resolves.toEqual([]);
        expect(invokeMock).not.toHaveBeenCalled();
    });

    it('passes camelCase arguments to the registered command names', async () => {
        enterTauriRuntime();
        invokeMock.mockResolvedValue(BROWSER_PREVIEW_APPLY_OUTCOME);

        await ipc.recoveryStatus(3);
        expect(invokeMock).toHaveBeenLastCalledWith('recovery_status', { projectId: 3 });

        await ipc.recoveryHistory(3);
        expect(invokeMock).toHaveBeenLastCalledWith('recovery_history', {
            projectId: 3,
            limit: DEFAULT_RECOVERY_HISTORY_LIMIT,
        });

        await ipc.recoverySessions(3);
        expect(invokeMock).toHaveBeenLastCalledWith('list_sessions', { projectId: 3 });

        await ipc.recoveryPlan(3, planRequest);
        expect(invokeMock).toHaveBeenLastCalledWith('recovery_plan', {
            projectId: 3,
            request: planRequest,
        });

        await ipc.recoveryApply(3, applyRequest);
        expect(invokeMock).toHaveBeenLastCalledWith('recovery_apply', {
            projectId: 3,
            request: applyRequest,
        });
        // The resolve enum is snake_case on both sides; the field names stay camelCase.
        const forwarded = invokeMock.mock.calls.at(-1)?.[1] as {
            request: { fingerprint: string; resolutions: { path: string; resolution: string }[] };
        };
        expect(forwarded.request.fingerprint).toBe('sha256:abc');
        expect(forwarded.request.resolutions[0]).toEqual({
            path: 'src/lib.rs',
            resolution: 'keep_current',
        });

        await ipc.recoveryCrashRecover(3);
        expect(invokeMock).toHaveBeenLastCalledWith('recovery_crash_recover', { projectId: 3 });
    });

    it('surfaces recovery command failures with the command name', async () => {
        enterTauriRuntime();
        invokeMock.mockRejectedValue('project is not registered');

        await expect(ipc.recoveryApply(3, applyRequest)).rejects.toMatchObject({
            command: 'recovery_apply',
            message: 'project is not registered',
        });
    });
});
