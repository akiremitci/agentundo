/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProjectsPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the project registry screen against a mocked IPC layer
 */

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { installChartTestEnv } from '../components/charts/testing';
import { en, I18nProvider, tr } from '../i18n';
import type {
    ProjectSummary,
    RecoveryOperationDto,
    RecoveryStatusDto,
} from '../ipc/types';
import { ProjectsPage } from './ProjectsPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        registerProject: vi.fn(),
        removeProject: vi.fn(),
        recoveryStatus: vi.fn(),
        recoveryHistory: vi.fn(),
    },
}));

vi.mock('../ipc/client', () => ({
    ipc: ipcMock,
    isTauriRuntime: () => true,
}));

// The readiness donut needs a measurable container to draw its real geometry.
const restoreChartEnv = installChartTestEnv();
afterAll(() => restoreChartEnv());

const PROJECT: ProjectSummary = {
    id: 1,
    name: 'demo',
    root: '/work/demo',
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
};

const SECOND_PROJECT: ProjectSummary = {
    id: 2,
    name: 'second',
    root: '/work/second',
    createdAt: '2026-02-01T00:00:00.000Z',
    updatedAt: '2026-02-01T00:00:00.000Z',
};

/** Recovery readiness with every counter at zero unless a test says otherwise. */
function status(projectId: number, overrides: Partial<RecoveryStatusDto> = {}): RecoveryStatusDto {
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
        ...overrides,
    };
}

/** One journaled recovery operation. */
function operation(
    id: number,
    overrides: Partial<RecoveryOperationDto> = {},
): RecoveryOperationDto {
    return {
        id,
        projectId: PROJECT.id,
        kind: 'undo',
        status: 'applied',
        scopeJson: '{"kind":"project"}',
        fingerprint: 'sha256:0123456789abcdef',
        targetChangeSetId: null,
        redoOf: null,
        createdAt: '2026-01-02T00:00:00.000Z',
        startedAt: '2026-01-02T00:00:01.000Z',
        finishedAt: '2026-01-02T00:00:02.000Z',
        errorMessage: null,
        fileCount: 1,
        fileActions: [],
        ...overrides,
    };
}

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

/** Returns the row button of a project, selected or not. */
function projectRow(name: string): HTMLElement {
    const row = screen
        .getAllByRole('button')
        .find(
            (candidate) =>
                candidate.hasAttribute('aria-pressed') &&
                candidate.textContent?.includes(name) === true,
        );
    if (!row) {
        throw new Error(`no project row named ${name}`);
    }
    return row;
}

/** Reads the value shown next to a status label in the detail panel. */
function metric(label: string): string {
    const term = screen.getByText(label, { selector: 'dt' });
    return term.nextElementSibling?.textContent ?? '';
}

/** Selects a project row and waits for its readiness panel. */
async function selectProject(user: ReturnType<typeof userEvent.setup>, name: string) {
    await user.click(projectRow(name));
    await screen.findByText('Recovery readiness');
}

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
    ipcMock.recoveryStatus.mockResolvedValue(status(PROJECT.id));
    ipcMock.recoveryHistory.mockResolvedValue([]);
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

    it('keeps the dialog open when Escape is pressed during a pending removal', async () => {
        const user = userEvent.setup();
        const removal = deferred<{ id: number; removed: boolean }>();
        ipcMock.removeProject.mockReturnValue(removal.promise);

        renderPage();
        await screen.findByText('demo');

        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.click(
            within(screen.getByRole('dialog')).getByRole('button', {
                name: 'Remove from registry',
            }),
        );

        // Escape is ignored while the request is in flight, exactly like the
        // disabled cancel button, so the outcome of the removal stays visible.
        await user.keyboard('{Escape}');
        expect(screen.getByRole('dialog')).toBeInTheDocument();

        await act(async () => {
            removal.reject(
                new Error('cannot remove the project from the registry: database is locked'),
            );
        });

        expect(await screen.findByText(/database is locked/)).toBeInTheDocument();
        expect(screen.getByRole('dialog')).toBeInTheDocument();
    });

    it('closes the dialog on Escape once no removal is pending', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.keyboard('{Escape}');

        expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
        expect(ipcMock.removeProject).not.toHaveBeenCalled();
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

    it('asks the user to select a project and reads no recovery data beforehand', async () => {
        renderPage();
        await screen.findByText('demo');

        expect(screen.getByText('Project details')).toBeInTheDocument();
        expect(screen.getByText(/Select a project in the list/)).toBeInTheDocument();
        // Selecting is the only trigger for a readiness read.
        expect(ipcMock.recoveryStatus).not.toHaveBeenCalled();
        expect(ipcMock.recoveryHistory).not.toHaveBeenCalled();
    });

    it('selects a project and renders the recovery readiness of that id', async () => {
        const user = userEvent.setup();
        ipcMock.recoveryStatus.mockResolvedValue(
            status(PROJECT.id, { total: 4, applied: 2, failed: 1, rolledBack: 1 }),
        );

        renderPage();
        await screen.findByText('demo');
        await selectProject(user, 'demo');

        expect(projectRow('demo')).toHaveAttribute('aria-pressed', 'true');
        expect(projectRow('demo').textContent).toMatch(/Selected/);
        expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(PROJECT.id);
        expect(ipcMock.recoveryHistory).toHaveBeenCalledWith(PROJECT.id, 5);
        expect(metric('Total')).toBe('4');
        expect(metric('Applied')).toBe('2');
        expect(metric('Failed')).toBe('1');
        expect(metric('Rolled back')).toBe('1');
        expect(metric('Applying')).toBe('0');
        expect(metric('Planned')).toBe('0');
    });

    it('fetches for the new project and never renders a response for the old one', async () => {
        const user = userEvent.setup();
        const first = deferred<RecoveryStatusDto>();
        const second = deferred<RecoveryStatusDto>();
        ipcMock.listProjects.mockResolvedValue([PROJECT, SECOND_PROJECT]);
        ipcMock.recoveryStatus.mockImplementation((projectId: number) =>
            projectId === PROJECT.id ? first.promise : second.promise,
        );

        renderPage();
        await screen.findByText('second');

        await user.click(projectRow('demo'));
        // The second selection starts while the first read is still in flight.
        await user.click(projectRow('second'));
        await waitFor(() => {
            expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(SECOND_PROJECT.id);
        });

        second.resolve(status(SECOND_PROJECT.id, { total: 33, applied: 33 }));
        await waitFor(() => expect(metric('Total')).toBe('33'));

        // The late response of the first project must be discarded, not rendered.
        await act(async () => {
            first.resolve(status(PROJECT.id, { total: 77, applied: 77 }));
            await first.promise;
        });

        expect(screen.queryByText('77')).not.toBeInTheDocument();
        expect(metric('Total')).toBe('33');
        expect(projectRow('second')).toHaveAttribute('aria-pressed', 'true');
        expect(projectRow('demo')).toHaveAttribute('aria-pressed', 'false');
    });

    it('renders the recent recovery history of the selected project', async () => {
        const user = userEvent.setup();
        ipcMock.recoveryStatus.mockResolvedValue(status(PROJECT.id, { total: 1, applied: 1 }));
        ipcMock.recoveryHistory.mockResolvedValue([
            operation(9, { createdAt: '2026-01-02T00:00:00.000Z' }),
            operation(8, { kind: 'redo', status: 'failed', createdAt: '2026-01-01T00:00:00.000Z' }),
        ]);

        renderPage();
        await screen.findByText('demo');
        await selectProject(user, 'demo');

        const history = await screen.findByRole('list', {
            name: 'Recent recovery operations',
        });
        const rows = within(history).getAllByRole('listitem');
        expect(rows).toHaveLength(2);
        expect(rows[0]?.textContent).toMatch(/#9/);
        expect(rows[0]?.textContent).toMatch(/Undo/);
        expect(rows[0]?.textContent).toMatch(/Applied/);
        expect(rows[1]?.textContent).toMatch(/Redo/);
        expect(rows[1]?.textContent).toMatch(/Failed/);
    });

    it('shows the empty readiness hint when the project has no operations', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');
        await selectProject(user, 'demo');

        expect(
            screen.getByText('No recovery operations have been recorded for this project yet.'),
        ).toBeInTheDocument();
        expect(
            screen.queryByRole('list', { name: 'Recent recovery operations' }),
        ).not.toBeInTheDocument();
    });

    it('warns when another recovery run holds the project lock', async () => {
        const user = userEvent.setup();
        ipcMock.recoveryStatus.mockResolvedValue(
            status(PROJECT.id, {
                total: 1,
                applying: 1,
                lockHeld: true,
                lockHolderPid: 4242,
                lockHolderAgeMs: 1500,
                lockHolderLiveness: 'alive',
            }),
        );

        renderPage();
        await screen.findByText('demo');
        await selectProject(user, 'demo');

        expect(screen.getByText('Project locked')).toBeInTheDocument();
        expect(screen.getByText(/Another recovery run holds this project lock/)).toBeInTheDocument();
        expect(screen.getByText(/pid 4242/)).toBeInTheDocument();
    });

    it('shows a readable status failure with a retry that reads the same project', async () => {
        const user = userEvent.setup();
        ipcMock.recoveryStatus.mockRejectedValueOnce(
            new Error('cannot read recovery status: database is locked'),
        );

        renderPage();
        await screen.findByText('demo');
        await user.click(projectRow('demo'));

        expect(await screen.findByText(/database is locked/)).toBeInTheDocument();

        ipcMock.recoveryStatus.mockResolvedValue(status(PROJECT.id, { total: 5, applied: 5 }));
        await user.click(screen.getByRole('button', { name: 'Retry' }));

        await waitFor(() => expect(metric('Total')).toBe('5'));
        expect(ipcMock.recoveryStatus).toHaveBeenLastCalledWith(PROJECT.id);
    });

    it('selects a project with Enter and keeps it on Space', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        const row = projectRow('demo');
        row.focus();
        await user.keyboard('{Enter}');

        expect(row).toHaveAttribute('aria-pressed', 'true');
        await waitFor(() => {
            expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(PROJECT.id);
        });

        // Activating the selected row again keeps it selected instead of
        // closing the panel the user is reading.
        await user.keyboard(' ');
        expect(row).toHaveAttribute('aria-pressed', 'true');
        expect(screen.getByText('Recovery readiness')).toBeInTheDocument();
    });

    it('clears the panel when the selected project is removed', async () => {
        const user = userEvent.setup();
        ipcMock.recoveryStatus.mockResolvedValue(status(PROJECT.id, { total: 2, applied: 2 }));

        renderPage();
        await screen.findByText('demo');
        await selectProject(user, 'demo');

        ipcMock.listProjects.mockResolvedValue([]);
        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.click(
            within(screen.getByRole('dialog')).getByRole('button', {
                name: 'Remove from registry',
            }),
        );

        expect(await screen.findByText('No projects are registered yet.')).toBeInTheDocument();
        expect(screen.queryByText('Recovery readiness')).not.toBeInTheDocument();
        expect(screen.queryByText('Project details')).not.toBeInTheDocument();
    });

    it('does not select a project again when a removed folder is re-registered', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');
        await selectProject(user, 'demo');

        ipcMock.listProjects.mockResolvedValue([]);
        await user.click(screen.getByRole('button', { name: 'Remove from registry: demo' }));
        await user.click(
            within(screen.getByRole('dialog')).getByRole('button', {
                name: 'Remove from registry',
            }),
        );
        await screen.findByText('No projects are registered yet.');
        const callsAfterRemoval = ipcMock.recoveryStatus.mock.calls.length;

        // The backend reactivates the same id, but the user must choose to
        // inspect it again.
        ipcMock.listProjects.mockResolvedValue([PROJECT]);
        await typeRoot('/work/demo');
        await user.click(screen.getByRole('button', { name: 'Register project' }));

        expect(await screen.findByText('demo')).toBeInTheDocument();
        expect(screen.getByText(/Select a project in the list/)).toBeInTheDocument();
        expect(ipcMock.recoveryStatus.mock.calls.length).toBe(callsAfterRemoval);
    });

    it('clears the selection when a refresh no longer lists the selected project', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');
        await selectProject(user, 'demo');

        ipcMock.listProjects.mockResolvedValue([]);
        await user.click(screen.getByRole('button', { name: 'Refresh' }));

        expect(await screen.findByText('No projects are registered yet.')).toBeInTheDocument();
        expect(screen.queryByText('Recovery readiness')).not.toBeInTheDocument();
    });

    it('shows registry overview stats and filters visible rows by name', async () => {
        const user = userEvent.setup();
        ipcMock.listProjects.mockResolvedValue([PROJECT, SECOND_PROJECT]);

        renderPage();
        await screen.findByText('second');

        const overview = screen.getByRole('region', { name: 'At a glance' });
        expect(within(overview).getByText('Registered projects').parentElement).toHaveTextContent(
            '2',
        );
        // Both registered rows report when the registry last changed.
        expect(screen.getAllByText('Registry updated')).toHaveLength(2);

        await user.type(screen.getByLabelText('Search projects'), 'second');
        expect(screen.queryByText('demo')).not.toBeInTheDocument();
        expect(screen.getByText('second')).toBeInTheDocument();
        expect(screen.getByText(/Matching 1 \/ 2/)).toBeInTheDocument();
    });

    it('finds a project by its folder path and clears the search again', async () => {
        const user = userEvent.setup();
        ipcMock.listProjects.mockResolvedValue([PROJECT, SECOND_PROJECT]);

        renderPage();
        await screen.findByText('second');

        await user.type(screen.getByLabelText('Search projects'), '/work/demo');
        expect(screen.getByText('demo')).toBeInTheDocument();
        expect(screen.queryByText('second')).not.toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Clear search' }));
        expect(screen.getByLabelText('Search projects')).toHaveValue('');
        expect(screen.getByText('second')).toBeInTheDocument();
    });

    it('shows an explicit empty state when no registered project matches the search', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('demo');

        await user.type(screen.getByLabelText('Search projects'), 'missing');

        expect(
            await screen.findByText('No registered project matches this search.'),
        ).toBeInTheDocument();
        expect(screen.queryByText('demo')).not.toBeInTheDocument();
        // Searching the loaded list must not read any recovery data.
        expect(ipcMock.recoveryStatus).not.toHaveBeenCalled();
    });

    it('renders the readiness donut from real counters and stays unknown before a read', async () => {
        const user = userEvent.setup();
        ipcMock.recoveryStatus.mockResolvedValue(
            status(PROJECT.id, { total: 3, applied: 2, failed: 1 }),
        );

        renderPage();
        await screen.findByText('demo');

        expect(screen.getByText('No journal was read for the selected project.')).toBeInTheDocument();
        expect(screen.getByText('Recovery journal breakdown')).toBeInTheDocument();

        await selectProject(user, 'demo');
        expect(await screen.findByText('Recovery journal breakdown')).toBeInTheDocument();

        const legend = screen.getByRole('list', { name: 'Chart series' });
        expect(within(legend).getByText('Applied')).toBeInTheDocument();
        expect(within(legend).getByText('Failed')).toBeInTheDocument();
        expect(within(legend).queryByText('Rolled back')).not.toBeInTheDocument();
        expect(screen.getByRole('img', { name: /Breakdown chart/ })).toBeInTheDocument();
        // The readiness panel of the overview reports the same selected journal.
        const overview = screen.getByRole('region', { name: 'At a glance' });
        expect(within(overview).getByText('2/3')).toBeInTheDocument();
    });

    it('keeps the English and Turkish projects dictionaries aligned and translated', async () => {
        expect(Object.keys(en.projects).sort()).toEqual(Object.keys(tr.projects).sort());

        render(
            <I18nProvider initialLocale="tr">
                <ProjectsPage />
            </I18nProvider>,
        );

        expect(await screen.findByText('Bir bakışta')).toBeInTheDocument();
        expect(screen.getByLabelText('Projelerde ara')).toBeInTheDocument();
        expect(screen.getByText('Geri yükleme günlüğü dağılımı')).toBeInTheDocument();
        expect(screen.getByText(/Eşleşen 1 \/ 1/)).toBeInTheDocument();
    });
});
