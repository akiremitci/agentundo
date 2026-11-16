/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProjectsPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the project registry screen against a mocked IPC layer
 */

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../i18n';
import type { ProjectSummary } from '../ipc/types';
import { ProjectsPage } from './ProjectsPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        registerProject: vi.fn(),
        removeProject: vi.fn(),
    },
}));

vi.mock('../ipc/client', () => ({
    ipc: ipcMock,
    isTauriRuntime: () => true,
}));

const PROJECT: ProjectSummary = {
    id: 1,
    name: 'demo',
    root: '/work/demo',
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
};

function renderPage() {
    return render(
        <I18nProvider initialLocale="en">
            <ProjectsPage />
        </I18nProvider>,
    );
}

/** Types a folder path into the register form. */
async function typeRoot(value: string): Promise<void> {
    const user = userEvent.setup();
    const input = screen.getByLabelText('Project folder');
    await user.clear(input);
    if (value !== '') {
        await user.type(input, value);
    }
}

beforeEach(() => {
    ipcMock.listProjects.mockResolvedValue([PROJECT]);
    ipcMock.registerProject.mockResolvedValue(PROJECT);
    ipcMock.removeProject.mockResolvedValue({ id: PROJECT.id, removed: true });
});

describe('ProjectsPage', () => {
    it('renders the registered projects returned by the backend', async () => {
        renderPage();

        expect(await screen.findByText('demo')).toBeInTheDocument();
        expect(screen.getByText('/work/demo')).toBeInTheDocument();
        // The registration date is formatted with the shared timestamp helper.
        expect(
            screen.getByText(
                `Registered: ${new Date(PROJECT.createdAt).toLocaleString('en')}`,
            ),
        ).toBeInTheDocument();
    });

    it('registers the typed folder and name through the IPC client', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        await typeRoot('/work/new-project');
        await user.type(screen.getByLabelText('Display name (optional)'), 'New Project');
        await user.click(screen.getByRole('button', { name: 'Register project' }));

        await waitFor(() => {
            expect(ipcMock.registerProject).toHaveBeenCalledWith(
                '/work/new-project',
                'New Project',
            );
        });
        // The registry is re-read after a successful registration.
        expect(ipcMock.listProjects).toHaveBeenCalledTimes(2);
        expect(await screen.findByText('Project registered.')).toBeInTheDocument();
    });

    it('omits the optional name when the field is left empty', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        await typeRoot('  /work/new-project  ');
        await user.click(screen.getByRole('button', { name: 'Register project' }));

        await waitFor(() => {
            expect(ipcMock.registerProject).toHaveBeenCalledWith('/work/new-project', undefined);
        });
    });

    it('validates the folder locally before calling the backend', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        // An empty folder is reported as required...
        await user.click(screen.getByRole('button', { name: 'Register project' }));
        expect(
            screen.getByText('Enter the absolute path of the project folder.'),
        ).toBeInTheDocument();

        // ...and a relative one as not absolute; neither reaches the backend.
        await typeRoot('relative/path');
        await user.click(screen.getByRole('button', { name: 'Register project' }));
        expect(screen.getByText(/must be an absolute path/)).toBeInTheDocument();
        expect(ipcMock.registerProject).not.toHaveBeenCalled();
    });

    it('shows the backend message when a registration fails', async () => {
        const user = userEvent.setup();
        ipcMock.registerProject.mockRejectedValue(
            new Error('cannot register the project: project root /work/demo is already registered'),
        );

        renderPage();
        await screen.findByText('demo');

        await typeRoot('/work/demo');
        await user.click(screen.getByRole('button', { name: 'Register project' }));

        expect(
            await screen.findByText(/is already registered/),
        ).toBeInTheDocument();
    });

    it('explains that removing only clears the registry entry and keeps every file', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));

        const dialog = screen.getByRole('dialog');
        expect(within(dialog).getByText(/Only the AgentUndo registry entry is removed/)).toBeInTheDocument();
        // The guarantee the user asked for: files untouched, history preserved,
        // and re-adding the folder restores the project.
        expect(dialog.textContent).toMatch(/nothing is deleted, moved or changed/i);
        expect(dialog.textContent).toMatch(/history .* is preserved/i);
        expect(dialog.textContent).toMatch(/Adding the same folder again restores this project/);
        // Opening the dialog must not remove anything yet.
        expect(ipcMock.removeProject).not.toHaveBeenCalled();
    });

    it('closes the confirmation dialog without removing anything on cancel', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Keep project' }));

        expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
        expect(ipcMock.removeProject).not.toHaveBeenCalled();
        expect(screen.getByText('demo')).toBeInTheDocument();
    });

    it('removes the project after confirmation and refreshes the registry', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        ipcMock.listProjects.mockResolvedValue([]);

        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.click(
            within(screen.getByRole('dialog')).getByRole('button', {
                name: 'Remove from registry',
            }),
        );

        await waitFor(() => {
            expect(ipcMock.removeProject).toHaveBeenCalledWith(PROJECT.id);
        });
        expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
        expect(
            await screen.findByText(/Project removed from the registry/),
        ).toBeInTheDocument();
        expect(await screen.findByText('No projects are registered yet.')).toBeInTheDocument();
    });

    it('reports a removal that changed nothing instead of claiming success', async () => {
        const user = userEvent.setup();
        ipcMock.removeProject.mockResolvedValue({ id: PROJECT.id, removed: false });

        renderPage();
        await screen.findByText('demo');

        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.click(
            within(screen.getByRole('dialog')).getByRole('button', {
                name: 'Remove from registry',
            }),
        );

        expect(
            await screen.findByText(/already removed from the registry; nothing was changed/),
        ).toBeInTheDocument();
    });

    it('surfaces a removal failure inside the dialog and keeps it open', async () => {
        const user = userEvent.setup();
        ipcMock.removeProject.mockRejectedValue(
            new Error('cannot remove the project from the registry: database is locked'),
        );

        renderPage();
        await screen.findByText('demo');

        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.click(
            within(screen.getByRole('dialog')).getByRole('button', {
                name: 'Remove from registry',
            }),
        );

        expect(await screen.findByText(/database is locked/)).toBeInTheDocument();
        expect(screen.getByRole('dialog')).toBeInTheDocument();
    });

    it('hints that re-adding a removed folder restores its history', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        ipcMock.listProjects.mockResolvedValue([]);
        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.click(
            within(screen.getByRole('dialog')).getByRole('button', {
                name: 'Remove from registry',
            }),
        );
        await screen.findByText('No projects are registered yet.');

        // The backend reactivates the removed row, so the returned id matches the
        // identifier that was just removed: this is a restoration, not a new row.
        ipcMock.listProjects.mockResolvedValue([PROJECT]);
        await typeRoot('/work/demo');
        await user.click(screen.getByRole('button', { name: 'Register project' }));

        expect(
            await screen.findByText('Project restored with its existing identifier and history.'),
        ).toBeInTheDocument();
        expect(await screen.findByText('demo')).toBeInTheDocument();
    });

    it('renders the empty state with guidance when nothing is registered', async () => {
        ipcMock.listProjects.mockResolvedValue([]);

        renderPage();

        expect(await screen.findByText('No projects are registered yet.')).toBeInTheDocument();
        expect(screen.getByText(/Register a folder above to start protecting it/)).toBeInTheDocument();
    });

    it('shows the load failure instead of an empty registry', async () => {
        ipcMock.listProjects.mockRejectedValue(
            new Error('cannot list projects: database is locked'),
        );

        renderPage();

        expect(await screen.findByText(/cannot list projects: database is locked/)).toBeInTheDocument();
        expect(screen.queryByText('No projects are registered yet.')).not.toBeInTheDocument();
    });
});
