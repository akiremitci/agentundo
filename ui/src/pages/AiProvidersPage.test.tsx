/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AiProvidersPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the AI provider configuration screen
 */

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../i18n';
import type { AiProviderDto } from '../ipc/types';
import { AiProvidersPage } from './AiProvidersPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        providerList: vi.fn(),
        providerSave: vi.fn(),
        providerDelete: vi.fn(),
        providerModelsSave: vi.fn(),
        providerRefreshModels: vi.fn(),
    },
}));

vi.mock('../ipc/client', () => ({
    ipc: ipcMock,
    isTauriRuntime: () => false,
}));

const PROVIDER: AiProviderDto = {
    id: 4,
    kind: 'ollama',
    label: 'Local Ollama',
    baseUrl: 'http://127.0.0.1:11434',
    defaultModel: 'model-a',
    enabled: true,
    isLocal: true,
    requiresKey: false,
    hasApiKey: false,
    models: [{ model: 'model-a', verifiedFree: true, contextWindow: 8192 }],
};

function renderPage() {
    return render(
        <I18nProvider initialLocale="en">
            <AiProvidersPage />
        </I18nProvider>,
    );
}

function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
    });
    return { promise, resolve, reject };
}

beforeEach(() => {
    vi.clearAllMocks();
    ipcMock.providerList.mockResolvedValue([]);
    ipcMock.providerSave.mockResolvedValue(PROVIDER);
    ipcMock.providerDelete.mockResolvedValue(true);
    ipcMock.providerModelsSave.mockResolvedValue(PROVIDER.models);
    ipcMock.providerRefreshModels.mockResolvedValue(PROVIDER.models);
});

describe('AiProvidersPage', () => {
    it('shows the empty state and the browser preview note', async () => {
        renderPage();

        expect(
            await screen.findByText(
                'No provider is configured yet. Add a local Ollama endpoint or a compatible API.',
            ),
        ).toBeInTheDocument();
        expect(
            screen.getByText(/provider configuration can only be changed in the desktop shell/),
        ).toBeInTheDocument();
    });

    it('lists a configured provider and loads it into the form', async () => {
        ipcMock.providerList.mockResolvedValue([PROVIDER]);
        const user = userEvent.setup();
        renderPage();

        const row = await screen.findByRole('button', { name: /Local Ollama/ });
        await user.click(row);

        expect(screen.getByDisplayValue('Local Ollama')).toBeInTheDocument();
        expect(screen.getByDisplayValue('http://127.0.0.1:11434')).toBeInTheDocument();
        expect(screen.getAllByDisplayValue('model-a').length).toBeGreaterThan(0);
        expect(screen.queryByText('A key is stored in the keychain.')).not.toBeInTheDocument();
    });

    it('creates a provider from the form', async () => {
        const user = userEvent.setup();
        renderPage();

        await screen.findByText(
            'No provider is configured yet. Add a local Ollama endpoint or a compatible API.',
        );
        const form = screen.getByRole('region', { name: 'Provider' });
        await user.type(within(form).getByLabelText('Label'), 'My Ollama');
        await user.click(within(form).getByRole('button', { name: 'Add provider' }));

        await waitFor(() => expect(ipcMock.providerSave).toHaveBeenCalledTimes(1));
        expect(ipcMock.providerSave.mock.calls[0]![0]).toMatchObject({
            id: null,
            kind: 'ollama',
            label: 'My Ollama',
            baseUrl: 'http://127.0.0.1:11434',
            enabled: true,
            isLocal: true,
            requiresKey: false,
        });
    });

    it('writes an API key without ever reading it back', async () => {
        ipcMock.providerList.mockResolvedValue([PROVIDER]);
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /Local Ollama/ }));
        const form = screen.getByRole('region', { name: 'Provider' });
        await user.click(within(form).getByLabelText('Requires an API key'));
        await user.type(within(form).getByLabelText(/^API key/), 'sk-test');
        await user.click(within(form).getByRole('button', { name: 'Save provider' }));

        await waitFor(() => expect(ipcMock.providerSave).toHaveBeenCalledTimes(1));
        expect(ipcMock.providerSave.mock.calls[0]![0].apiKey).toBe('sk-test');
        expect(screen.queryByDisplayValue('sk-test')).not.toBeInTheDocument();
    });

    it('saves the editable model list', async () => {
        ipcMock.providerList.mockResolvedValue([PROVIDER]);
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /Local Ollama/ }));
        await user.click(screen.getByRole('button', { name: 'Add model' }));
        const models = screen.getAllByLabelText('Model');
        await user.type(models[models.length - 1]!, 'model-b');
        await user.click(screen.getByRole('button', { name: 'Save models' }));

        await waitFor(() => expect(ipcMock.providerModelsSave).toHaveBeenCalledTimes(1));
        expect(ipcMock.providerModelsSave.mock.calls[0]![0]).toMatchObject({
            providerId: 4,
            models: [
                { model: 'model-a', verifiedFree: true, contextWindow: 8192 },
                { model: 'model-b', verifiedFree: false, contextWindow: null },
            ],
        });
    });

    it('refreshes models from the provider', async () => {
        ipcMock.providerList.mockResolvedValue([PROVIDER]);
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /Local Ollama/ }));
        await user.click(screen.getByRole('button', { name: 'Refresh models' }));

        await waitFor(() => expect(ipcMock.providerRefreshModels).toHaveBeenCalledWith(4));
    });

    it('deletes a provider after confirmation', async () => {
        ipcMock.providerList.mockResolvedValue([PROVIDER]);
        const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true);
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /Local Ollama/ }));
        await user.click(screen.getByRole('button', { name: 'Delete provider' }));

        await waitFor(() => expect(ipcMock.providerDelete).toHaveBeenCalledWith(4));
        expect(confirm).toHaveBeenCalled();
        confirm.mockRestore();
    });

    it('shows a save error without losing the form', async () => {
        ipcMock.providerSave.mockRejectedValue(new Error('label is blank'));
        const user = userEvent.setup();
        renderPage();

        const form = screen.getByRole('region', { name: 'Provider' });
        await user.type(within(form).getByLabelText('Label'), 'Broken');
        await user.click(within(form).getByRole('button', { name: 'Add provider' }));

        expect(await screen.findByText(/label is blank/)).toBeInTheDocument();
        expect(screen.getByDisplayValue('Broken')).toBeInTheDocument();
    });

    it('shows honest unknown availability and never a confident connected state', async () => {
        ipcMock.providerList.mockResolvedValue([PROVIDER]);
        renderPage();

        await screen.findByRole('button', { name: /Local Ollama/ });
        expect(screen.getAllByText('Availability not verified').length).toBeGreaterThan(0);
        expect(screen.getAllByText('Unknown').length).toBeGreaterThan(0);
        expect(screen.queryByText('Connected')).not.toBeInTheDocument();
    });

    it('renders section structure and key control labels', async () => {
        ipcMock.providerList.mockResolvedValue([PROVIDER]);
        renderPage();

        await screen.findByRole('button', { name: /Local Ollama/ });
        expect(screen.getByRole('region', { name: 'Configured providers' })).toBeInTheDocument();
        expect(screen.getByRole('region', { name: 'Provider' })).toBeInTheDocument();
        expect(screen.getByRole('region', { name: 'Declared models' })).toBeInTheDocument();

        const form = screen.getByRole('region', { name: 'Provider' });
        expect(within(form).getByLabelText('Kind')).toBeInTheDocument();
        expect(within(form).getByLabelText('Label')).toBeInTheDocument();
        expect(within(form).getByLabelText('Base URL')).toBeInTheDocument();
        expect(within(form).getByLabelText('Default model')).toBeInTheDocument();
        expect(within(form).getByLabelText('Enabled')).toBeInTheDocument();
        expect(within(form).getByLabelText('Local endpoint')).toBeInTheDocument();
        expect(within(form).getByLabelText('Requires an API key')).toBeInTheDocument();
    });

    it('shows loading state while providers are being fetched', async () => {
        const pending = deferred<AiProviderDto[]>();
        ipcMock.providerList.mockReturnValue(pending.promise);
        renderPage();

        expect(screen.getByRole('heading', { name: 'AI Providers' })).toBeInTheDocument();
        // Loading skeletons are rendered inside the list card.
        expect(screen.getByRole('region', { name: 'Configured providers' })).toBeInTheDocument();

        pending.resolve([]);
        expect(
            await screen.findByText(
                'No provider is configured yet. Add a local Ollama endpoint or a compatible API.',
            ),
        ).toBeInTheDocument();
    });

    it('shows the keychain security note and free-model note', async () => {
        renderPage();

        await screen.findByText(
            'No provider is configured yet. Add a local Ollama endpoint or a compatible API.',
        );
        expect(
            screen.getByText(
                'API keys are kept in the operating system keychain and are never written to the database.',
            ),
        ).toBeInTheDocument();
        expect(
            screen.getByText(/Only mark a model free when you are sure it does not charge/),
        ).toBeInTheDocument();
    });
});
