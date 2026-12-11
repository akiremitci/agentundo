/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: SettingsPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the settings screen against a mocked IPC layer
 */

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { AppHeader } from '../components/AppHeader';
import { I18nProvider } from '../i18n';
import type { AppVersionInfo, StorageInfoDto } from '../ipc/types';
import { ThemeProvider } from '../theme/ThemeProvider';
import { SettingsPage } from './SettingsPage';

/**
 * Every command the page could reach. The mutating ones are mocked so a stray
 * call would be recorded instead of failing on a missing property.
 */
const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        appVersion: vi.fn(),
        storageInfo: vi.fn(),
        listProjects: vi.fn(),
        registerProject: vi.fn(),
        removeProject: vi.fn(),
        activityPage: vi.fn(),
        activityDetail: vi.fn(),
        activityAgents: vi.fn(),
        recoveryStatus: vi.fn(),
        recoveryHistory: vi.fn(),
        recoverySessions: vi.fn(),
        recoveryPlan: vi.fn(),
        recoveryApply: vi.fn(),
        recoveryCrashRecover: vi.fn(),
        monitorStatus: vi.fn(),
        monitorSetPaused: vi.fn(),
        monitorSetWatcher: vi.fn(),
        startupStatus: vi.fn(),
        startupSetAutostart: vi.fn(),
        desktopSetLocale: vi.fn(),
        integrationStatus: vi.fn(),
        integrationSetEnabled: vi.fn(),
    },
}));

vi.mock('../ipc/client', () => ({
    ipc: ipcMock,
    isTauriRuntime: () => true,
}));

const VERSION: AppVersionInfo = {
    name: 'AgentUndo',
    version: '0.1.0-alpha',
    tauriVersion: '2.12.5',
};

const STORAGE: StorageInfoDto = {
    dataDir: '/Users/me/.local/share/agentundo',
    exists: true,
};

/** A promise whose settling a test controls, to reproduce out-of-order reads. */
function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((settle, fail) => {
        resolve = settle;
        reject = fail;
    });
    return { promise, resolve, reject };
}

/**
 * Renders the screen with the real header controls, so the tests prove the
 * settings panels and the shell share the theme and locale providers.
 */
function renderPage() {
    return render(
        <ThemeProvider>
            <I18nProvider initialLocale="en">
                <MemoryRouter initialEntries={['/settings']}>
                    <AppHeader />
                    <SettingsPage />
                </MemoryRouter>
            </I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    ipcMock.appVersion.mockResolvedValue(VERSION);
    ipcMock.storageInfo.mockResolvedValue(STORAGE);
    ipcMock.monitorStatus.mockResolvedValue({
        state: 'active',
        watcherEnabled: false,
        watcherRunning: false,
        watchedProjects: 0,
        lastRecordedAt: null,
        lastError: null,
    });
    ipcMock.startupStatus.mockResolvedValue({
        autostartEnabled: false,
        autostartSupported: true,
        message: null,
    });
    ipcMock.desktopSetLocale.mockResolvedValue(undefined);
    ipcMock.integrationStatus.mockResolvedValue([]);
    ipcMock.integrationSetEnabled.mockResolvedValue([]);
});

describe('SettingsPage', () => {
    it('renders the application information and the data directory', async () => {
        renderPage();

        const app = await screen.findByRole('region', { name: 'Application information' });
        await waitFor(() => expect(within(app).getByText('0.1.0-alpha')).toBeInTheDocument());
        expect(within(app).getByText('AgentUndo')).toBeInTheDocument();
        expect(within(app).getByText('2.12.5')).toBeInTheDocument();

        const data = screen.getByRole('region', { name: 'Data directory' });
        expect(
            await within(data).findByText('/Users/me/.local/share/agentundo'),
        ).toBeInTheDocument();
        expect(within(data).getByRole('status')).toHaveTextContent('Present');
        expect(within(data).queryByText('Missing')).not.toBeInTheDocument();

        expect(ipcMock.appVersion).toHaveBeenCalledTimes(1);
        expect(ipcMock.storageInfo).toHaveBeenCalledTimes(1);
    });

    it('applies a theme from the screen, syncs the header toggle and persists it', async () => {
        const user = userEvent.setup();
        const first = renderPage();

        await user.click(screen.getByRole('radio', { name: 'Dark' }));

        expect(document.documentElement.dataset.theme).toBe('dark');
        const toggle = screen.getByRole('button', { name: /theme/i });
        expect(toggle).toHaveAttribute('aria-pressed', 'true');
        expect(toggle).toHaveTextContent('Theme: Dark');

        // The header control edits the same context, so it drives the screen too.
        await user.click(toggle);
        expect(document.documentElement.dataset.theme).toBe('light');
        expect(screen.getByRole('radio', { name: 'Light' })).toBeChecked();

        await user.click(screen.getByRole('radio', { name: 'Dark' }));
        // Persistence stays with the provider's own key; the screen adds none.
        expect(window.localStorage.getItem('agentundo.theme')).toBe('dark');

        first.unmount();
        renderPage();

        expect(document.documentElement.dataset.theme).toBe('dark');
        expect(screen.getByRole('radio', { name: 'Dark' })).toBeChecked();
    });

    it('switches the interface language from the screen and syncs the header switcher', async () => {
        const user = userEvent.setup();
        renderPage();

        await screen.findByRole('region', { name: 'Application information' });

        await user.click(screen.getByRole('radio', { name: 'Türkçe' }));

        expect(screen.getByRole('heading', { level: 1, name: 'Ayarlar' })).toBeInTheDocument();
        expect(screen.getByRole('combobox')).toHaveValue('tr');
        expect(document.documentElement.lang).toBe('tr');
        expect(window.localStorage.getItem('agentundo.locale')).toBe('tr');

        // And the same provider drives the screen from the header select.
        await user.selectOptions(screen.getByRole('combobox'), 'en');

        expect(screen.getByRole('heading', { level: 1, name: 'Settings' })).toBeInTheDocument();
        expect(screen.getByRole('radio', { name: 'English' })).toBeChecked();
        expect(window.localStorage.getItem('agentundo.locale')).toBe('en');
    });

    it('reports a failed data directory read and re-issues it on retry', async () => {
        const user = userEvent.setup();
        ipcMock.storageInfo
            .mockRejectedValueOnce('permission denied')
            .mockResolvedValueOnce({ dataDir: '/data/agentundo', exists: false });

        renderPage();

        const data = screen.getByRole('region', { name: 'Data directory' });
        const alert = await within(data).findByRole('alert');
        expect(within(alert).getByText('The data directory could not be read')).toBeInTheDocument();
        expect(within(alert).getByText('permission denied')).toBeInTheDocument();
        // A failed read never masquerades as a missing directory.
        expect(within(data).queryByRole('status')).not.toBeInTheDocument();

        await user.click(within(alert).getByRole('button', { name: 'Retry' }));

        expect(await within(data).findByText('/data/agentundo')).toBeInTheDocument();
        expect(within(data).getByRole('status')).toHaveTextContent('Missing');
        expect(ipcMock.storageInfo).toHaveBeenCalledTimes(2);
    });

    it('renders a missing data directory honestly', async () => {
        ipcMock.storageInfo.mockResolvedValue({ dataDir: '/data/agentundo', exists: false });

        renderPage();

        const data = screen.getByRole('region', { name: 'Data directory' });
        expect(await within(data).findByText('/data/agentundo')).toBeInTheDocument();
        expect(within(data).getByRole('status')).toHaveTextContent('Missing');
        expect(
            within(data).getByText(/The directory does not exist on disk/),
        ).toBeInTheDocument();
        expect(within(data).queryByText('Present')).not.toBeInTheDocument();
    });

    it('discards a slow data directory response that arrives after a refresh', async () => {
        const user = userEvent.setup();
        const older = deferred<StorageInfoDto>();
        const newer = deferred<StorageInfoDto>();
        ipcMock.storageInfo
            .mockImplementationOnce(() => older.promise)
            .mockImplementationOnce(() => newer.promise);

        renderPage();

        const data = screen.getByRole('region', { name: 'Data directory' });
        expect(await within(data).findByText('Resolving the data directory…')).toBeInTheDocument();

        // The first read is still open; the refresh must not wait for it.
        await user.click(screen.getByRole('button', { name: 'Refresh' }));
        await waitFor(() => expect(ipcMock.storageInfo).toHaveBeenCalledTimes(2));

        await act(async () => {
            newer.resolve({ dataDir: '/data/new', exists: true });
            await newer.promise;
        });
        expect(await within(data).findByText('/data/new')).toBeInTheDocument();
        expect(within(data).getByRole('status')).toHaveTextContent('Present');

        // The older response arrives last and must not replace the newer one.
        await act(async () => {
            older.resolve({ dataDir: '/data/old', exists: false });
            await older.promise;
        });

        expect(within(data).queryByText('/data/old')).not.toBeInTheDocument();
        expect(within(data).getByText('/data/new')).toBeInTheDocument();
        expect(within(data).getByRole('status')).toHaveTextContent('Present');
    });

    it('reads only; no mutating command is ever invoked', async () => {
        const user = userEvent.setup();
        renderPage();

        await screen.findByRole('region', { name: 'Application information' });
        await user.click(screen.getByRole('button', { name: 'Refresh' }));
        await waitFor(() => expect(ipcMock.storageInfo).toHaveBeenCalledTimes(2));

        expect(ipcMock.registerProject).not.toHaveBeenCalled();
        expect(ipcMock.removeProject).not.toHaveBeenCalled();
        expect(ipcMock.recoveryPlan).not.toHaveBeenCalled();
        expect(ipcMock.recoveryApply).not.toHaveBeenCalled();
        expect(ipcMock.recoveryCrashRecover).not.toHaveBeenCalled();
        expect(ipcMock.activityPage).not.toHaveBeenCalled();
        expect(ipcMock.recoveryStatus).not.toHaveBeenCalled();
    });

    it('pauses and resumes monitoring from the settings screen', async () => {
        const user = userEvent.setup();
        const monitor = {
            state: 'active' as const,
            watcherEnabled: false,
            watcherRunning: false,
            watchedProjects: 0,
            lastRecordedAt: null,
            lastError: null,
        };
        ipcMock.monitorStatus.mockResolvedValue(monitor);
        ipcMock.monitorSetPaused.mockResolvedValue({ ...monitor, state: 'paused' });
        renderPage();

        const card = await screen.findByRole('region', { name: 'Background monitoring' });
        await user.click(
            await within(card).findByRole('button', { name: 'Pause monitoring' }),
        );

        expect(ipcMock.monitorSetPaused).toHaveBeenCalledWith(true);
        expect(
            await within(card).findByRole('button', { name: 'Resume monitoring' }),
        ).toBeInTheDocument();
        expect(within(card).getByRole('status')).toHaveTextContent('Paused');
    });

    it('enables the experimental watcher and reports the running state', async () => {
        const user = userEvent.setup();
        const monitor = {
            state: 'active' as const,
            watcherEnabled: false,
            watcherRunning: false,
            watchedProjects: 0,
            lastRecordedAt: null,
            lastError: null,
        };
        ipcMock.monitorStatus.mockResolvedValue(monitor);
        ipcMock.monitorSetWatcher.mockResolvedValue({
            ...monitor,
            watcherEnabled: true,
            watcherRunning: true,
            watchedProjects: 2,
        });
        renderPage();

        const card = await screen.findByRole('region', { name: 'Background monitoring' });
        await user.click(
            await within(card).findByRole('checkbox', {
                name: 'Watch project files (experimental)',
            }),
        );

        expect(ipcMock.monitorSetWatcher).toHaveBeenCalledWith(true);
        expect(await within(card).findByText('Watched projects')).toBeInTheDocument();
        expect(within(card).getByText('2')).toBeInTheDocument();
    });

    it('enables auto-start and reports what the operating system says', async () => {
        const user = userEvent.setup();
        ipcMock.startupSetAutostart.mockResolvedValue({
            autostartEnabled: true,
            autostartSupported: true,
            message: null,
        });
        renderPage();

        const card = await screen.findByRole('region', { name: 'Start at login' });
        const toggle = await within(card).findByRole('checkbox', {
            name: 'Start AgentUndo at login',
        });
        await user.click(toggle);

        expect(ipcMock.startupSetAutostart).toHaveBeenCalledWith(true);
        expect(toggle).toBeChecked();
    });

    it('renders section structure and control labels for key settings groups', async () => {
        renderPage();

        await screen.findByRole('region', { name: 'Application information' });
        expect(screen.getByRole('region', { name: 'Color theme' })).toBeInTheDocument();
        expect(screen.getByRole('region', { name: 'Interface language' })).toBeInTheDocument();
        expect(screen.getByRole('region', { name: 'Background monitoring' })).toBeInTheDocument();
        expect(screen.getByRole('region', { name: 'Data directory' })).toBeInTheDocument();
        expect(screen.getByRole('region', { name: 'Start at login' })).toBeInTheDocument();
        expect(screen.getByRole('region', { name: 'Safety safeguards' })).toBeInTheDocument();
        expect(screen.getByRole('region', { name: 'AI tool integrations' })).toBeInTheDocument();

        expect(screen.getByRole('radio', { name: 'Light' })).toBeInTheDocument();
        expect(screen.getByRole('radio', { name: 'Dark' })).toBeInTheDocument();
        expect(screen.getByRole('radio', { name: 'English' })).toBeInTheDocument();
        expect(screen.getByRole('radio', { name: 'Türkçe' })).toBeInTheDocument();
    });

    it('shows loading states for application and data directory reads', async () => {
        ipcMock.appVersion.mockReturnValue(new Promise(() => {}));
        ipcMock.storageInfo.mockReturnValue(new Promise(() => {}));
        renderPage();

        const app = screen.getByRole('region', { name: 'Application information' });
        const data = screen.getByRole('region', { name: 'Data directory' });
        expect(within(app).getByText('Loading application information…')).toBeInTheDocument();
        expect(within(data).getByText('Resolving the data directory…')).toBeInTheDocument();
    });
});
