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

import { BROWSER_PREVIEW_VERSION, IpcError, ipc, isTauriRuntime } from './client';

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
