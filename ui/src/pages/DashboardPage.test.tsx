/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: DashboardPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the dashboard overview against a mocked IPC layer
 */

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { afterAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { installChartTestEnv } from '../components/charts/testing';
import { I18nProvider, type Locale } from '../i18n';
import type {
    ActivityEntryDto,
    ActivityPageDto,
    ProjectSummary,
    RecoveryOperationDto,
    RecoverySessionDto,
    RecoveryStatusDto,
} from '../ipc/types';
import {
    DASHBOARD_ACTIVITY_LIMIT,
    DASHBOARD_HISTORY_LIMIT,
} from './dashboardModel';
import { DashboardPage } from './DashboardPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        activityPage: vi.fn(),
        activityAgents: vi.fn(),
        recoveryStatus: vi.fn(),
        recoveryHistory: vi.fn(),
        recoverySessions: vi.fn(),
        recoveryPlan: vi.fn(),
        recoveryApply: vi.fn(),
        recoveryCrashRecover: vi.fn(),
    },
}));

vi.mock('../ipc/client', () => ({
    ipc: ipcMock,
    isTauriRuntime: () => true,
}));

// recharts measures its container, which jsdom cannot do; the shim gives every
// chart a stable box so the page test asserts real geometry.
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

/** One activity row with deterministic identifiers. */
function entry(overrides: Partial<ActivityEntryDto> = {}): ActivityEntryDto {
    return {
        changeSetId: 10,
        projectId: PROJECT.id,
        sessionId: 7,
        operationId: 8,
        agentName: 'codex',
        createdAt: '2026-01-02T00:00:00.000Z',
        fileCount: 4,
        createdCount: 1,
        modifiedCount: 2,
        deletedCount: 1,
        ...overrides,
    };
}

/** One page of the mocked backend. */
function page(entries: ActivityEntryDto[], total = entries.length): ActivityPageDto {
    return { entries, total };
}

/** Journal summary with every counter at zero unless a test says otherwise. */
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
        createdAt: '2026-01-03T00:00:00.000Z',
        startedAt: '2026-01-03T00:00:01.000Z',
        finishedAt: '2026-01-03T00:00:02.000Z',
        errorMessage: null,
        fileCount: 2,
        fileActions: [],
        ...overrides,
    };
}

/** One session that recorded changes in a project. */
function session(id: number): RecoverySessionDto {
    return {
        id,
        agent: 'codex',
        changeSetCount: 3,
        latestChangeAt: '2026-01-02T00:00:00.000Z',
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

function renderPage(locale: Locale = 'en') {
    return render(
        <I18nProvider initialLocale={locale}>
            <MemoryRouter initialEntries={['/']}>
                <DashboardPage />
            </MemoryRouter>
        </I18nProvider>,
    );
}

/** The metric tile whose label matches, so a shared digit stays unambiguous. */
function metricByLabel(region: HTMLElement, label: string): HTMLElement {
    const node = within(region).getByText(label);
    const tile = node.closest('.dashboard-metric');
    if (tile === null) {
        throw new Error(`metric tile "${label}" not found`);
    }
    return tile as HTMLElement;
}

/** Definition values of a panel, in document order. */
function definitionValues(panel: HTMLElement): string[] {
    return within(panel).getAllByRole('definition').map((node) => node.textContent ?? '');
}

beforeEach(() => {
    ipcMock.listProjects.mockResolvedValue([PROJECT, SECOND_PROJECT]);
    ipcMock.activityPage.mockResolvedValue(page([entry()], 120));
    ipcMock.activityAgents.mockResolvedValue(['claude', 'codex']);
    ipcMock.recoveryStatus.mockImplementation((projectId: number) =>
        Promise.resolve(
            projectId === PROJECT.id
                ? status(projectId, { applied: 3, failed: 1, total: 5, latestChangeSetId: 42 })
                : status(projectId),
        ),
    );
    ipcMock.recoveryHistory.mockImplementation((projectId: number) =>
        Promise.resolve(projectId === PROJECT.id ? [operation(21)] : []),
    );
    ipcMock.recoverySessions.mockImplementation((projectId: number) =>
        Promise.resolve(projectId === PROJECT.id ? [session(5)] : []),
    );
});

describe('DashboardPage', () => {
    it('renders the registered projects, recorded activity and recovery readiness', async () => {
        renderPage();

        const projects = await screen.findByRole('list', { name: 'Registered projects' });
        expect(within(projects).getAllByRole('listitem')).toHaveLength(2);
        expect(within(projects).getByText('demo')).toBeInTheDocument();
        expect(within(projects).getByText('/work/second')).toBeInTheDocument();
        expect(screen.getByText('2 registered')).toBeInTheDocument();

        const operations = await screen.findByRole('list', { name: 'Last operations' });
        const row = within(operations).getAllByRole('listitem')[0];
        const rowText = row?.textContent ?? '';
        expect(rowText).toContain('demo');
        expect(rowText).toContain('codex');
        expect(rowText).toContain('+1');
        expect(rowText).toContain('~2');
        expect(rowText).toContain('−1');
        expect(within(operations).getByTitle('1 created')).toBeInTheDocument();
        expect(
            within(operations).getByText(
                new Date('2026-01-02T00:00:00.000Z').toLocaleString('en'),
            ),
        ).toBeInTheDocument();
        expect(screen.getByText('120 recorded operations')).toBeInTheDocument();
        const agentsTerm = screen.getByText('Agents recorded');
        expect(
            within(agentsTerm.parentElement as HTMLElement).getByText('2'),
        ).toBeInTheDocument();

        const recovery = await screen.findByRole('region', { name: 'Recovery readiness' });
        expect(within(recovery).getByLabelText('Project context')).toHaveValue(String(PROJECT.id));
        // Root folder, session count and newest change set, then the six journal
        // counters, all copied verbatim from `recovery_status`/`list_sessions`.
        expect(definitionValues(recovery)).toEqual([
            '/work/demo',
            '1',
            '#42',
            '0',
            '0',
            '3',
            '1',
            '0',
            '5',
        ]);
        const history = within(recovery).getByRole('list', {
            name: 'Latest recovery operations',
        });
        const historyRow = within(history).getAllByRole('listitem')[0]?.textContent ?? '';
        expect(historyRow).toContain('#21');
        expect(historyRow).toContain('Undo');
        expect(historyRow).toContain('Applied');
        expect(
            within(recovery).getByText(
                'This screen only reads. Planning, applying and crash recovery stay on the ' +
                    'Recovery screen.',
            ),
        ).toBeInTheDocument();
    });

    it('reads the documented arguments and never invokes a mutating command', async () => {
        renderPage();

        await screen.findByText('120 recorded operations');

        expect(ipcMock.activityPage).toHaveBeenCalledWith({
            projectId: null,
            agent: null,
            filePath: null,
            offset: 0,
            limit: DASHBOARD_ACTIVITY_LIMIT,
        });
        expect(ipcMock.activityAgents).toHaveBeenCalledWith(null);
        expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(PROJECT.id);
        expect(ipcMock.recoveryHistory).toHaveBeenCalledWith(
            PROJECT.id,
            DASHBOARD_HISTORY_LIMIT,
        );
        expect(ipcMock.recoverySessions).toHaveBeenCalledWith(PROJECT.id);

        // The dashboard is a read-only overview.
        expect(ipcMock.recoveryPlan).not.toHaveBeenCalled();
        expect(ipcMock.recoveryApply).not.toHaveBeenCalled();
        expect(ipcMock.recoveryCrashRecover).not.toHaveBeenCalled();
    });

    it('re-reads every widget on refresh', async () => {
        const user = userEvent.setup();
        ipcMock.activityPage
            .mockResolvedValueOnce(page([entry()], 120))
            .mockResolvedValueOnce(page([entry({ changeSetId: 11 })], 130));

        renderPage();
        await screen.findByText('120 recorded operations');
        expect(ipcMock.listProjects).toHaveBeenCalledTimes(1);
        expect(ipcMock.recoveryStatus).toHaveBeenCalledTimes(1);

        await user.click(screen.getByRole('button', { name: 'Refresh' }));

        expect(await screen.findByText('130 recorded operations')).toBeInTheDocument();
        expect(ipcMock.listProjects).toHaveBeenCalledTimes(2);
        expect(ipcMock.activityPage).toHaveBeenCalledTimes(2);
        expect(ipcMock.activityAgents).toHaveBeenCalledTimes(2);
        expect(ipcMock.recoveryStatus).toHaveBeenCalledTimes(2);
        expect(ipcMock.recoveryHistory).toHaveBeenCalledTimes(2);
        expect(ipcMock.recoverySessions).toHaveBeenCalledTimes(2);
        expect(screen.queryByText('120 recorded operations')).not.toBeInTheDocument();
    });

    it('discards a slow activity response that arrives after a refresh', async () => {
        const user = userEvent.setup();
        const first = deferred<ActivityPageDto>();
        const second = deferred<ActivityPageDto>();
        ipcMock.activityPage
            .mockImplementationOnce(() => first.promise)
            .mockImplementationOnce(() => second.promise);

        renderPage();
        expect(await screen.findByText('Loading activity…')).toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Refresh' }));
        await waitFor(() => expect(ipcMock.activityPage).toHaveBeenCalledTimes(2));

        await act(async () => {
            second.resolve(page([entry({ changeSetId: 21, agentName: 'claude' })], 130));
            await second.promise;
        });
        const operations = await screen.findByRole('list', { name: 'Last operations' });
        expect(within(operations).getByText('claude')).toBeInTheDocument();
        expect(screen.getByText('130 recorded operations')).toBeInTheDocument();

        // The older page arrives last and must not replace the newer results.
        await act(async () => {
            first.resolve(page([entry({ changeSetId: 11, agentName: 'codex' })], 9));
            await first.promise;
        });

        expect(within(operations).queryByText('codex')).not.toBeInTheDocument();
        expect(screen.queryByText('9 recorded operations')).not.toBeInTheDocument();
        expect(screen.getByText('130 recorded operations')).toBeInTheDocument();
    });

    it('shows a loading state per widget before the first reads settle', async () => {
        ipcMock.listProjects.mockReturnValue(new Promise(() => undefined));
        ipcMock.activityPage.mockReturnValue(new Promise(() => undefined));
        ipcMock.activityAgents.mockReturnValue(new Promise(() => undefined));

        renderPage();

        expect(await screen.findByText('Loading projects…')).toBeInTheDocument();
        // Each widget settles on its own read; `findBy` waits for the render
        // instead of relying on the microtask flush of the assertion above.
        expect(await screen.findByText('Loading activity…')).toBeInTheDocument();
        expect(await screen.findByText('Loading recovery readiness…')).toBeInTheDocument();
    });

    it('keeps the other widgets readable when the activity read fails', async () => {
        ipcMock.activityPage.mockRejectedValue(
            new Error('cannot read the activity history: database is locked'),
        );

        renderPage();

        expect(await screen.findByText(/database is locked/)).toBeInTheDocument();
        expect(await screen.findByRole('alert')).toHaveTextContent(
            'Activity could not be read',
        );
        expect(
            await screen.findByRole('list', { name: 'Registered projects' }),
        ).toBeInTheDocument();
        const recovery = await screen.findByRole('region', { name: 'Recovery readiness' });
        // The journal read is independent of the failed activity read; wait for
        // its payload instead of assuming it landed with the previous render.
        await waitFor(() => expect(definitionValues(recovery)).toContain('3'));
        // A failed read never masquerades as an empty history.
        expect(
            screen.queryByText('No agent operation has been recorded yet.'),
        ).not.toBeInTheDocument();
    });

    it('keeps the other widgets readable when the recovery read fails', async () => {
        ipcMock.recoveryStatus.mockRejectedValue(new Error('the journal cannot be opened'));

        renderPage();

        expect(await screen.findByText(/the journal cannot be opened/)).toBeInTheDocument();
        expect(await screen.findByRole('alert')).toHaveTextContent(
            'Recovery readiness could not be read',
        );
        expect(await screen.findByText('120 recorded operations')).toBeInTheDocument();
        expect(
            await screen.findByRole('list', { name: 'Last operations' }),
        ).toBeInTheDocument();
    });

    it('points at the Projects screen when no project is registered', async () => {
        ipcMock.listProjects.mockResolvedValue([]);
        ipcMock.activityPage.mockResolvedValue(page([], 0));

        renderPage();

        expect(await screen.findByText('No projects are registered yet.')).toBeInTheDocument();
        const projectLinks = screen.getAllByRole('link', { name: 'Open Projects' });
        expect(projectLinks).toHaveLength(2);
        expect(projectLinks[0]).toHaveAttribute('href', '/projects');
        expect(
            screen.getByText('Register a project to read its recovery readiness.'),
        ).toBeInTheDocument();
        expect(
            await screen.findByText('No agent operation has been recorded yet.'),
        ).toBeInTheDocument();
        expect(screen.getByText('0 recorded operations')).toBeInTheDocument();

        // Without a project context nothing project-scoped is read.
        expect(ipcMock.recoveryStatus).not.toHaveBeenCalled();
        expect(ipcMock.recoveryHistory).not.toHaveBeenCalled();
        expect(ipcMock.recoverySessions).not.toHaveBeenCalled();
    });

    it('re-fetches the recovery data when the project context changes', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByText('120 recorded operations');

        await user.selectOptions(
            screen.getByLabelText('Project context'),
            String(SECOND_PROJECT.id),
        );

        await waitFor(() =>
            expect(ipcMock.recoveryStatus).toHaveBeenLastCalledWith(SECOND_PROJECT.id),
        );
        expect(ipcMock.recoveryHistory).toHaveBeenLastCalledWith(
            SECOND_PROJECT.id,
            DASHBOARD_HISTORY_LIMIT,
        );
        expect(ipcMock.recoverySessions).toHaveBeenLastCalledWith(SECOND_PROJECT.id);
        const recovery = screen.getByRole('region', { name: 'Recovery readiness' });
        expect(
            await within(recovery).findByText(
                'No recovery operation has been journaled for this project yet.',
            ),
        ).toBeInTheDocument();
        expect(definitionValues(recovery)).toContain('/work/second');
        expect(within(recovery).getByRole('link', { name: 'Open Recovery' })).toHaveAttribute(
            'href',
            `/recovery?project=${SECOND_PROJECT.id}`,
        );
    });

    it('never renders a recovery response for a previous project context', async () => {
        const user = userEvent.setup();
        const first = deferred<RecoveryStatusDto>();
        const second = deferred<RecoveryStatusDto>();
        ipcMock.recoveryStatus.mockImplementation((projectId: number) =>
            projectId === PROJECT.id ? first.promise : second.promise,
        );
        ipcMock.recoveryHistory.mockResolvedValue([]);

        renderPage();
        const recovery = await screen.findByRole('region', { name: 'Recovery readiness' });

        await user.selectOptions(
            screen.getByLabelText('Project context'),
            String(SECOND_PROJECT.id),
        );
        await waitFor(() => expect(ipcMock.recoveryStatus).toHaveBeenCalledTimes(2));

        await act(async () => {
            second.resolve(status(SECOND_PROJECT.id, { applied: 7, total: 8 }));
            await second.promise;
        });
        await waitFor(() => expect(definitionValues(recovery)).toContain('7'));

        // The late response of the first project must be discarded.
        await act(async () => {
            first.resolve(status(PROJECT.id, { applied: 3, total: 5 }));
            await first.promise;
        });

        expect(definitionValues(recovery)).toEqual([
            '/work/second',
            '0',
            '—',
            '0',
            '0',
            '7',
            '0',
            '0',
            '8',
        ]);
    });

    it('reports a failed registry read instead of an empty registry and reads recovery after the retry', async () => {
        const user = userEvent.setup();
        ipcMock.listProjects.mockRejectedValueOnce(new Error('the registry cannot be opened'));

        renderPage();

        expect(await screen.findByText(/the registry cannot be opened/)).toBeInTheDocument();
        expect(screen.getByRole('alert')).toHaveTextContent('Projects could not be read');
        const retry = screen.getByRole('button', { name: 'Retry' });
        // A failed read must not masquerade as an empty registry: neither panel
        // may offer the empty state or its call to action.
        expect(screen.queryByText('No projects are registered yet.')).not.toBeInTheDocument();
        expect(
            screen.queryByText('Register a project to read its recovery readiness.'),
        ).not.toBeInTheDocument();
        expect(screen.queryAllByRole('link', { name: 'Open Projects' })).toHaveLength(0);
        expect(ipcMock.recoveryStatus).not.toHaveBeenCalled();

        await user.click(retry);

        // The retry fills the registry, so a journal read must follow for the
        // project it selected instead of leaving the widget loading forever.
        await waitFor(() => expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(PROJECT.id));
        const recovery = screen.getByRole('region', { name: 'Recovery readiness' });
        await waitFor(() => expect(definitionValues(recovery)).toContain('/work/demo'));
        expect(
            within(recovery).queryByText('Loading recovery readiness…'),
        ).not.toBeInTheDocument();
        expect(
            screen.getByRole('list', { name: 'Registered projects' }),
        ).toBeInTheDocument();
    });

    it('starts the journal read as soon as the registry settles and keeps the newest selection', async () => {
        const user = userEvent.setup();
        const slowActivity = deferred<ActivityPageDto>();
        const staleStatus = deferred<RecoveryStatusDto>();
        let statusCalls = 0;
        ipcMock.activityPage
            .mockResolvedValueOnce(page([entry()], 120))
            .mockImplementationOnce(() => slowActivity.promise);
        ipcMock.recoveryStatus.mockImplementation((projectId: number) => {
            if (projectId !== PROJECT.id) {
                return Promise.resolve(status(projectId));
            }
            statusCalls += 1;
            // The first selection read succeeds; the read the refresh issues for
            // the same project stays open until the assertions need it.
            return statusCalls === 1
                ? Promise.resolve(
                      status(PROJECT.id, {
                          applied: 3,
                          failed: 1,
                          total: 5,
                          latestChangeSetId: 42,
                      }),
                  )
                : staleStatus.promise;
        });

        renderPage();
        const recovery = await screen.findByRole('region', { name: 'Recovery readiness' });
        await screen.findByText('120 recorded operations');
        await waitFor(() => expect(definitionValues(recovery)).toContain('/work/demo'));

        await user.click(screen.getByRole('button', { name: 'Refresh' }));

        // The journal read of the refresh is issued while the activity read is
        // still in flight: it must not be gated behind the activity response.
        await waitFor(() => expect(ipcMock.activityPage).toHaveBeenCalledTimes(2));
        await waitFor(() =>
            expect(
                ipcMock.recoveryStatus.mock.calls.filter(
                    ([id]) => id === PROJECT.id,
                ),
            ).toHaveLength(2),
        );

        // The user changes the selection while the refresh is still in flight.
        await user.selectOptions(
            screen.getByLabelText('Project context'),
            String(SECOND_PROJECT.id),
        );
        await waitFor(() =>
            expect(ipcMock.recoveryStatus).toHaveBeenLastCalledWith(SECOND_PROJECT.id),
        );

        await act(async () => {
            slowActivity.resolve(page([entry({ changeSetId: 31 })], 140));
            await slowActivity.promise;
        });
        expect(await screen.findByText('140 recorded operations')).toBeInTheDocument();

        // The late refresh response belongs to the previous selection and must
        // not replace the payload of the project the widget now shows.
        await act(async () => {
            staleStatus.resolve(
                status(PROJECT.id, { applied: 9, failed: 9, total: 9, latestChangeSetId: 99 }),
            );
            await staleStatus.promise;
        });

        expect(ipcMock.recoveryStatus.mock.calls.at(-1)).toEqual([SECOND_PROJECT.id]);
        expect(
            within(recovery).getByLabelText('Project context'),
        ).toHaveValue(String(SECOND_PROJECT.id));
        expect(definitionValues(recovery)).toEqual([
            '/work/second',
            '0',
            '—',
            '0',
            '0',
            '0',
            '0',
            '0',
            '0',
        ]);
        expect(
            within(recovery).queryByText('Loading recovery readiness…'),
        ).not.toBeInTheDocument();
    });

    it('discards a slow project list that arrives after a newer one', async () => {
        const user = userEvent.setup();
        const first = deferred<ProjectSummary[]>();
        const second = deferred<ProjectSummary[]>();
        ipcMock.listProjects
            .mockImplementationOnce(() => first.promise)
            .mockImplementationOnce(() => second.promise);

        renderPage();
        expect(await screen.findByText('Loading projects…')).toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Refresh' }));
        await waitFor(() => expect(ipcMock.listProjects).toHaveBeenCalledTimes(2));

        await act(async () => {
            second.resolve([SECOND_PROJECT]);
            await second.promise;
        });
        const projects = await screen.findByRole('list', { name: 'Registered projects' });
        expect(within(projects).getByText('second')).toBeInTheDocument();

        // The older response arrives last and must not repopulate the registry.
        await act(async () => {
            first.resolve([PROJECT]);
            await first.promise;
        });

        expect(within(projects).getAllByRole('listitem')).toHaveLength(1);
        expect(within(projects).queryByText('demo')).not.toBeInTheDocument();
        expect(
            screen.getByLabelText('Project context'),
        ).toHaveValue(String(SECOND_PROJECT.id));
        expect(ipcMock.recoveryStatus).toHaveBeenLastCalledWith(SECOND_PROJECT.id);
    });

    it('keeps the project selection across a refresh and re-reads its journal', async () => {
        const user = userEvent.setup();
        const registry = deferred<ProjectSummary[]>();
        ipcMock.listProjects
            .mockResolvedValueOnce([PROJECT, SECOND_PROJECT])
            .mockImplementationOnce(() => registry.promise);

        renderPage();
        await screen.findByText('120 recorded operations');

        await user.selectOptions(
            screen.getByLabelText('Project context'),
            String(SECOND_PROJECT.id),
        );
        await waitFor(() =>
            expect(ipcMock.recoveryStatus).toHaveBeenLastCalledWith(SECOND_PROJECT.id),
        );

        await user.click(screen.getByRole('button', { name: 'Refresh' }));
        await waitFor(() => expect(ipcMock.listProjects).toHaveBeenCalledTimes(2));

        await act(async () => {
            registry.resolve([PROJECT, SECOND_PROJECT]);
            await registry.promise;
        });

        // The refresh must compare against the current selection, not against
        // the value captured when the read started.
        const select = screen.getByLabelText('Project context');
        await waitFor(() => expect(select).toHaveValue(String(SECOND_PROJECT.id)));
        // One read for the selection change, one for the completed refresh.
        await waitFor(() =>
            expect(
                ipcMock.recoveryStatus.mock.calls.filter(
                    ([id]) => id === SECOND_PROJECT.id,
                ),
            ).toHaveLength(2),
        );
        expect(ipcMock.recoveryStatus).toHaveBeenLastCalledWith(SECOND_PROJECT.id);
        expect(ipcMock.recoveryHistory).toHaveBeenLastCalledWith(
            SECOND_PROJECT.id,
            DASHBOARD_HISTORY_LIMIT,
        );
    });

    it('clears the journal state when the selected project disappears', async () => {
        const user = userEvent.setup();
        const pending = deferred<RecoveryStatusDto>();
        ipcMock.listProjects.mockResolvedValueOnce([PROJECT]).mockResolvedValueOnce([]);
        ipcMock.recoveryStatus.mockImplementationOnce(() => pending.promise);

        renderPage();
        const recovery = await screen.findByRole('region', { name: 'Recovery readiness' });
        await waitFor(() => expect(ipcMock.recoveryStatus).toHaveBeenCalledTimes(1));
        expect(screen.getByText('Loading recovery readiness…')).toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Refresh' }));

        // The last project is gone, so the widget falls back to the empty state.
        expect(
            await screen.findByText('Register a project to read its recovery readiness.'),
        ).toBeInTheDocument();
        expect(screen.queryByText('Loading recovery readiness…')).not.toBeInTheDocument();

        // The late response of the removed project must not resurrect the
        // payload or the loader.
        await act(async () => {
            pending.resolve(status(PROJECT.id, { applied: 4, total: 4 }));
            await pending.promise;
        });

        expect(within(recovery).queryAllByRole('definition')).toHaveLength(0);
        expect(
            screen.getByText('Register a project to read its recovery readiness.'),
        ).toBeInTheDocument();
        expect(screen.queryByText('Loading recovery readiness…')).not.toBeInTheDocument();
        expect(ipcMock.recoveryStatus).toHaveBeenCalledTimes(1);
    });
});

describe('DashboardPage metrics and charts', () => {
    it('summarises the workspace in the hero metric row', async () => {
        renderPage();

        const metrics = await screen.findByRole('region', { name: 'Workspace metrics' });
        await waitFor(() =>
            expect(within(metrics).getByText('Recorded operations')).toBeInTheDocument(),
        );

        expect(within(metricByLabel(metrics, 'Registered projects')).getByText('2')).toBeInTheDocument();
        expect(within(metricByLabel(metrics, 'Recorded operations')).getByText('120')).toBeInTheDocument();
        expect(within(metricByLabel(metrics, 'Agents recorded')).getByText('2')).toBeInTheDocument();
        // The journal tile reports the verbatim `recovery_status` total. The
        // status read settles independently of the activity read, so wait for
        // it instead of relying on the previous `findBy`'s flush.
        await waitFor(() =>
            expect(within(metricByLabel(metrics, 'Recovery journal')).getByText('5')).toBeInTheDocument(),
        );
        expect(
            within(metricByLabel(metrics, 'Recovery journal')).getByText('3 applied'),
        ).toBeInTheDocument();
        expect(
            within(metricByLabel(metrics, 'Recorded operations')).getByText(
                `Latest operation: ${new Date('2026-01-02T00:00:00.000Z').toLocaleString('en')}`,
            ),
        ).toBeInTheDocument();
    });

    it('draws the loaded activity window with the shared chart kit', async () => {
        const { container } = renderPage();

        await screen.findByText('120 recorded operations');

        // The trend surface summarises its two series for assistive technology.
        const trend = await screen.findByRole('img', {
            name: 'Trend chart showing Operations, Changed files with a single data point.',
        });
        expect(trend).toBeInTheDocument();
        expect(
            screen.getByRole('img', { name: /^Breakdown chart/ }),
        ).toBeInTheDocument();

        // Every chart repeats its series as a real legend list.
        expect(screen.getAllByRole('list', { name: 'Chart series' }).length).toBeGreaterThan(0);
        expect(screen.getByText('Created')).toBeInTheDocument();
        expect(screen.getByText('Modified')).toBeInTheDocument();
        expect(screen.getByText('Deleted')).toBeInTheDocument();

        // The scope note states honestly which part of the history is plotted.
        expect(
            screen.getByText('Built from the newest 1 of 120 recorded operations.'),
        ).toBeInTheDocument();

        // The responsive grids are laid out by CSS and never by fixed positions.
        expect(container.querySelector('.dashboard__metrics')).not.toBeNull();
        expect(container.querySelector('.dashboard__charts')).not.toBeNull();
        expect(container.querySelector('.dashboard__panels')).not.toBeNull();
    });

    it('explains an empty activity window instead of drawing a flat line', async () => {
        ipcMock.activityPage.mockResolvedValue(page([], 0));
        ipcMock.activityAgents.mockResolvedValue([]);

        renderPage();

        // The trend has no point at all; the composition has categories but no
        // recorded file, so each chart states its own honest reason.
        expect(await screen.findByText('No data in this range')).toBeInTheDocument();
        expect(screen.getByText('All values are zero in this range.')).toBeInTheDocument();
        // A chart with no data is framed by the same empty-state copy, not a zero.
        expect(
            screen.queryByText('Built from the newest 0 of 0 recorded operations.'),
        ).not.toBeInTheDocument();
    });

    it('keeps the chart footprints while the reads are in flight', async () => {
        ipcMock.activityPage.mockReturnValue(new Promise(() => undefined));
        ipcMock.activityAgents.mockReturnValue(new Promise(() => undefined));

        const { container } = renderPage();

        const metrics = await screen.findByRole('region', { name: 'Workspace metrics' });
        expect(metrics.querySelectorAll('.au-skeleton').length).toBeGreaterThan(0);
        await waitFor(() =>
            expect(container.querySelector('.au-chart__skeleton')).not.toBeNull(),
        );
        expect(screen.getByText('Loading activity…')).toBeInTheDocument();
        expect(
            screen.getAllByText('Loading chart…', { selector: '.au-chart__status' }),
        ).toHaveLength(2);
    });

    it('renders the empty registry with an icon, its reason and one next step', async () => {
        ipcMock.listProjects.mockResolvedValue([]);
        ipcMock.activityPage.mockResolvedValue(page([], 0));

        const { container } = renderPage();

        expect(await screen.findByText('No projects are registered yet.')).toBeInTheDocument();
        const empty = container.querySelector('.au-empty');
        expect(empty).not.toBeNull();
        expect(empty?.querySelector('svg')).not.toBeNull();
    });

    it('translates the metric row and the panels for the Turkish locale', async () => {
        renderPage('tr');

        const metrics = await screen.findByRole('region', { name: 'Çalışma alanı metrikleri' });
        expect(within(metrics).getByText('Kayıtlı projeler')).toBeInTheDocument();
        expect(within(metrics).getByText('Kayıtlı işlemler')).toBeInTheDocument();
        expect(
            await screen.findByRole('region', { name: 'Geri yükleme hazırlığı' }),
        ).toBeInTheDocument();
        expect(screen.getByText('En yeni 1 / 120 kayıtlı işlemden oluşturuldu.')).toBeInTheDocument();
    });
});
