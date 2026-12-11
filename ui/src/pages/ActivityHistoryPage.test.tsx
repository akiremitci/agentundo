/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ActivityHistoryPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the activity history screen against a mocked IPC layer
 */

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../i18n';
import type {
    ActivityChangeSetDto,
    ActivityEntryDto,
    ActivityPageDto,
    ActivityRequestDto,
    ProjectSummary,
} from '../ipc/types';
import { ACTIVITY_FILE_DEBOUNCE_MS } from './activityModel';
import { ActivityHistoryPage } from './ActivityHistoryPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        activityPage: vi.fn(),
        activityDetail: vi.fn(),
        activityAgents: vi.fn(),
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

/** Detail payload with one created, one modified and one deleted file. */
function detail(changeSetId = 10, overrides: Partial<ActivityChangeSetDto> = {}): ActivityChangeSetDto {
    return {
        changeSetId,
        projectId: PROJECT.id,
        sessionId: 7,
        operationId: 8,
        createdAt: '2026-01-02T00:00:00.000Z',
        files: [
            {
                path: 'src/new.rs',
                kind: 'created',
                beforeMode: null,
                beforeSize: null,
                afterMode: 420,
                afterSize: 12,
            },
            {
                path: 'src/lib.rs',
                kind: 'modified',
                beforeMode: 384,
                beforeSize: 4,
                afterMode: 420,
                afterSize: 12,
            },
            {
                path: 'docs/old.md',
                kind: 'deleted',
                beforeMode: 420,
                beforeSize: 5,
                afterMode: null,
                afterSize: null,
            },
        ],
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

/** Renders the current recovery location, so navigation can be asserted. */
function RecoveryLocation() {
    const location = useLocation();
    return <p data-testid="recovery-location">{`${location.pathname}${location.search}`}</p>;
}

function renderPage() {
    return render(
        <I18nProvider initialLocale="en">
            <MemoryRouter initialEntries={['/activity']}>
                <Routes>
                    <Route path="/activity" element={<ActivityHistoryPage />} />
                    <Route path="/recovery" element={<RecoveryLocation />} />
                </Routes>
            </MemoryRouter>
        </I18nProvider>,
    );
}

/** Selects the row at `index` of the loaded history. */
async function selectEntry(user: ReturnType<typeof userEvent.setup>, index = 0) {
    const buttons = screen
        .getAllByRole('button')
        .filter((button) => button.hasAttribute('aria-pressed'));
    const target = buttons[index];
    if (!target) {
        throw new Error(`no activity row at index ${index}`);
    }
    await user.click(target);
}

beforeEach(() => {
    ipcMock.listProjects.mockResolvedValue([PROJECT, SECOND_PROJECT]);
    ipcMock.activityAgents.mockResolvedValue(['claude', 'codex']);
    ipcMock.activityPage.mockResolvedValue(page([entry()]));
    ipcMock.activityDetail.mockResolvedValue(detail());
});

describe('ActivityHistoryPage', () => {
    it('renders the recorded operations with their context and counts', async () => {
        renderPage();

        const list = await screen.findByRole('list', { name: 'Recorded operations' });
        const rows = within(list).getAllByRole('listitem');
        expect(rows).toHaveLength(1);
        const text = rows[0]?.textContent ?? '';
        expect(text).toContain('demo');
        expect(text).toContain('codex');
        expect(text).toContain('Session #7');
        expect(text).toContain('Operation #8');
        // The compact breakdown mirrors the recorded counts.
        expect(text).toContain('+1');
        expect(text).toContain('~2');
        expect(text).toContain('−1');
        expect(within(list).getByTitle('1 created')).toBeInTheDocument();
        expect(
            within(list).getByText(new Date('2026-01-02T00:00:00.000Z').toLocaleString('en')),
        ).toBeInTheDocument();
    });

    it('shows how many entries are loaded out of the total', async () => {
        ipcMock.activityPage.mockResolvedValue(
            page([entry(), entry({ changeSetId: 11 })], 60),
        );

        renderPage();

        expect(await screen.findByText('Showing 1–2 of 60')).toBeInTheDocument();
    });

    it('filters by project and resets the list to the first page', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByRole('list', { name: 'Recorded operations' });

        await user.selectOptions(screen.getByLabelText('Project'), String(SECOND_PROJECT.id));

        await waitFor(() => {
            expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
                expect.objectContaining({
                    projectId: SECOND_PROJECT.id,
                    agent: null,
                    filePath: null,
                    offset: 0,
                }),
            );
        });
        // The agent options are rescoped to the selected project.
        expect(ipcMock.activityAgents).toHaveBeenLastCalledWith(SECOND_PROJECT.id);
    });

    it('filters by agent through the scoped dropdown', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByRole('list', { name: 'Recorded operations' });

        await user.selectOptions(screen.getByLabelText('Agent'), 'claude');

        await waitFor(() => {
            expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
                expect.objectContaining({ agent: 'claude', offset: 0 }),
            );
        });
    });

    it('shows the recorded provider, model and task reference on a row', async () => {
        ipcMock.activityPage.mockResolvedValue(
            page([entry({ provider: 'openai', model: 'gpt-5', taskRef: 'AG-1' })]),
        );

        renderPage();

        const list = await screen.findByRole('list', { name: 'Recorded operations' });
        const text = within(list).getAllByRole('listitem')[0]?.textContent ?? '';
        expect(text).toContain('Provider: openai');
        expect(text).toContain('Model: gpt-5');
        expect(text).toContain('Task: AG-1');
    });

    it('keeps the tracking line quiet for an operation recorded without it', async () => {
        renderPage();

        const list = await screen.findByRole('list', { name: 'Recorded operations' });
        const text = within(list).getAllByRole('listitem')[0]?.textContent ?? '';
        expect(text).not.toContain('Provider:');
        expect(text).not.toContain('Model:');
        expect(text).not.toContain('Task:');
    });

    it('applies the provider, model and task filters after the debounce delay', async () => {
        vi.useFakeTimers();
        try {
            const { getByLabelText } = renderPage();
            await act(async () => {});
            expect(ipcMock.activityPage).toHaveBeenCalledTimes(1);

            for (const [label, value] of [
                ['Provider', ' openai '],
                ['Model', ' gpt-5 '],
                ['Task reference', ' AG-1 '],
            ] as const) {
                fireEvent.change(getByLabelText(label), { target: { value } });
            }
            // Typing alone must not issue a query, however many fields change.
            expect(ipcMock.activityPage).toHaveBeenCalledTimes(1);

            await act(async () => {
                await vi.advanceTimersByTimeAsync(ACTIVITY_FILE_DEBOUNCE_MS);
            });

            expect(ipcMock.activityPage).toHaveBeenCalledTimes(2);
            expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
                expect.objectContaining({
                    provider: 'openai',
                    model: 'gpt-5',
                    taskRef: 'AG-1',
                    offset: 0,
                }),
            );
        } finally {
            vi.useRealTimers();
        }
    });

    it('clears the tracking filters with the reset button', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByRole('list', { name: 'Recorded operations' });

        await user.selectOptions(screen.getByLabelText('Project'), String(SECOND_PROJECT.id));
        await user.click(screen.getByRole('button', { name: 'Reset filters' }));

        await waitFor(() => {
            expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
                expect.objectContaining({
                    projectId: null,
                    agent: null,
                    provider: null,
                    model: null,
                    taskRef: null,
                    filePath: null,
                }),
            );
        });
    });

    it('applies the trimmed file filter only after the debounce delay', async () => {
        // The delay is the point of this test, so it must be driven explicitly:
        // with real timers the assertion would pass even without a debounce.
        vi.useFakeTimers();
        try {
            const input = renderPage().getByLabelText('File') as HTMLInputElement;
            // The initial page resolves while the fake clock stands still.
            await act(async () => {});
            expect(ipcMock.activityPage).toHaveBeenCalledTimes(1);

            // One change event per keystroke, exactly as typing fires them.
            for (const value of [' ', '  ', '  l', '  li', '  lib', '  lib ', '  lib  ']) {
                fireEvent.change(input, { target: { value } });
            }
            expect(input).toHaveValue('  lib  ');
            // Typing alone must not issue a query, however many keystrokes.
            expect(ipcMock.activityPage).toHaveBeenCalledTimes(1);

            await act(async () => {
                await vi.advanceTimersByTimeAsync(ACTIVITY_FILE_DEBOUNCE_MS - 1);
            });
            expect(ipcMock.activityPage).toHaveBeenCalledTimes(1);

            await act(async () => {
                await vi.advanceTimersByTimeAsync(1);
            });
            expect(ipcMock.activityPage).toHaveBeenCalledTimes(2);
            expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
                expect.objectContaining({ filePath: 'lib', offset: 0 }),
            );
        } finally {
            vi.useRealTimers();
        }
    });

    it('resets every filter and closes the detail panel', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByRole('list', { name: 'Recorded operations' });

        await user.selectOptions(screen.getByLabelText('Project'), String(SECOND_PROJECT.id));
        await selectEntry(user, 0);
        expect(screen.getByRole('link', { name: 'Open in Recovery' })).toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Reset filters' }));

        expect(screen.queryByText('Filters active')).not.toBeInTheDocument();
        expect(screen.queryByRole('link', { name: 'Open in Recovery' })).not.toBeInTheDocument();
        await waitFor(() => {
            expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
                expect.objectContaining({ projectId: null, agent: null, filePath: null }),
            );
        });
    });

    it('appends the next page without refetching the first one', async () => {
        const user = userEvent.setup();
        const firstPage = Array.from({ length: 50 }, (_, index) =>
            entry({ changeSetId: index + 1 }),
        );
        ipcMock.activityPage
            .mockResolvedValueOnce(page(firstPage, 60))
            .mockResolvedValueOnce(page([entry({ changeSetId: 51, agentName: 'claude' })], 60));

        renderPage();
        const list = await screen.findByRole('list', { name: 'Recorded operations' });
        expect(within(list).getAllByRole('listitem')).toHaveLength(50);
        expect(screen.getByText('Showing 1–50 of 60')).toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Load more' }));

        await waitFor(() => {
            expect(within(list).getAllByRole('listitem')).toHaveLength(51);
        });
        expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
            expect.objectContaining({ offset: 50 }),
        );
        expect(ipcMock.activityPage).toHaveBeenCalledTimes(2);
        expect(screen.getByText('Showing 1–51 of 60')).toBeInTheDocument();
        // The appended entry keeps the agent of the second page.
        expect(within(list).getAllByRole('listitem')[50]?.textContent).toContain('claude');
    });

    it('discards a page of a previous filter and keeps loading the new one', async () => {
        const user = userEvent.setup();
        const first = deferred<ActivityPageDto>();
        const second = deferred<ActivityPageDto>();
        ipcMock.activityPage
            .mockImplementationOnce(() => first.promise)
            .mockImplementationOnce(() => second.promise);

        renderPage();
        expect(await screen.findByText('Loading activity…')).toBeInTheDocument();

        // The user changes the filter while the first page is still in flight.
        await user.selectOptions(screen.getByLabelText('Project'), String(SECOND_PROJECT.id));
        await waitFor(() => expect(ipcMock.activityPage).toHaveBeenCalledTimes(2));

        await act(async () => {
            second.resolve(page([entry({ changeSetId: 21, agentName: 'claude' })]));
            await second.promise;
        });
        const list = await screen.findByRole('list', { name: 'Recorded operations' });
        expect(within(list).getAllByRole('listitem')).toHaveLength(1);

        // The older page arrives last and must not replace the newer results.
        await act(async () => {
            first.resolve(
                page([
                    entry({ changeSetId: 11, agentName: 'codex' }),
                    entry({ changeSetId: 12, agentName: 'codex' }),
                ]),
            );
            await first.promise;
        });

        expect(within(list).getAllByRole('listitem')).toHaveLength(1);
        expect(within(list).queryByText('codex')).not.toBeInTheDocument();
        expect(within(list).getByText('claude')).toBeInTheDocument();
        expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
            expect.objectContaining({ projectId: SECOND_PROJECT.id, offset: 0 }),
        );
    });

    it('clears the load-more state when the filter changes mid-append', async () => {
        const user = userEvent.setup();
        const firstPage = Array.from({ length: 50 }, (_, index) =>
            entry({ changeSetId: index + 1 }),
        );
        const staleAppend = deferred<ActivityPageDto>();
        const secondProjectPage = page([
            entry({ changeSetId: 101, projectId: SECOND_PROJECT.id, agentName: 'claude' }),
        ], 60);
        const freshAppend = page([
            entry({ changeSetId: 102, projectId: SECOND_PROJECT.id, agentName: 'claude' }),
        ], 60);

        ipcMock.activityPage.mockImplementation((request: ActivityRequestDto) => {
            if (request.projectId === null && request.offset === 0) {
                return Promise.resolve(page(firstPage, 60));
            }
            if (request.projectId === null) {
                return staleAppend.promise;
            }
            if (request.offset === 0) {
                return Promise.resolve(secondProjectPage);
            }
            return Promise.resolve(freshAppend);
        });

        renderPage();
        const firstList = await screen.findByRole('list', { name: 'Recorded operations' });
        expect(within(firstList).getAllByRole('listitem')).toHaveLength(50);

        await user.click(screen.getByRole('button', { name: 'Load more' }));
        expect(await screen.findByText('Loading more…')).toBeInTheDocument();

        // A new query supersedes the append while it is still in flight.
        await user.selectOptions(screen.getByLabelText('Project'), String(SECOND_PROJECT.id));
        const list = await screen.findByRole('list', { name: 'Recorded operations' });
        expect(within(list).getAllByRole('listitem')).toHaveLength(1);

        // The stale append must be dropped without stranding the loading flag.
        await act(async () => {
            staleAppend.resolve(
                page(
                    Array.from({ length: 10 }, (_, index) =>
                        entry({ changeSetId: 200 + index }),
                    ),
                    60,
                ),
            );
            await staleAppend.promise;
        });

        expect(within(list).getAllByRole('listitem')).toHaveLength(1);
        expect(screen.queryByText('Loading more…')).not.toBeInTheDocument();

        // The rest of the history stays reachable for the new query.
        await user.click(screen.getByRole('button', { name: 'Load more' }));
        await waitFor(() => {
            expect(within(list).getAllByRole('listitem')).toHaveLength(2);
        });
        expect(ipcMock.activityPage).toHaveBeenLastCalledWith(
            expect.objectContaining({ projectId: SECOND_PROJECT.id, offset: 1 }),
        );
    });

    it('opens the detail with every change kind and its recorded state', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByRole('list', { name: 'Recorded operations' });

        await selectEntry(user, 0);

        const files = await screen.findByRole('list', { name: 'Changed files' });
        const rows = within(files).getAllByRole('listitem');
        expect(rows).toHaveLength(3);
        expect(rows[0]?.textContent).toContain('src/new.rs');
        expect(rows[0]?.textContent).toContain('created');
        expect(rows[0]?.textContent).toContain('absent');
        expect(rows[1]?.textContent).toContain('src/lib.rs');
        expect(rows[1]?.textContent).toContain('modified');
        expect(rows[1]?.textContent).toContain('0600 · 4 B → 0644 · 12 B');
        expect(rows[2]?.textContent).toContain('docs/old.md');
        expect(rows[2]?.textContent).toContain('deleted');
        expect(ipcMock.activityDetail).toHaveBeenCalledWith(10);
    });

    it('never renders a detail response for a previous selection', async () => {
        const user = userEvent.setup();
        const first = deferred<ActivityChangeSetDto>();
        const second = deferred<ActivityChangeSetDto>();
        ipcMock.activityPage.mockResolvedValue(
            page([entry({ changeSetId: 10 }), entry({ changeSetId: 11 })]),
        );
        ipcMock.activityDetail.mockImplementation((changeSetId: number) =>
            changeSetId === 10 ? first.promise : second.promise,
        );

        renderPage();
        await screen.findByRole('list', { name: 'Recorded operations' });

        await selectEntry(user, 0);
        await selectEntry(user, 1);
        await waitFor(() => expect(ipcMock.activityDetail).toHaveBeenCalledWith(11));

        second.resolve(detail(11, { files: [] }));
        await screen.findByText('This change set recorded no file changes.');

        // The late response of the first change set must be discarded.
        await act(async () => {
            first.resolve(detail(10));
            await first.promise;
        });

        expect(screen.queryByText('src/lib.rs')).not.toBeInTheDocument();
        expect(screen.getByText('This change set recorded no file changes.')).toBeInTheDocument();
    });

    it('navigates to Recovery with the project and change set of the selected entry', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByRole('list', { name: 'Recorded operations' });

        await selectEntry(user, 0);
        await user.click(await screen.findByRole('link', { name: 'Open in Recovery' }));

        expect(screen.getByTestId('recovery-location')).toHaveTextContent(
            '/recovery?project=1&scope=change_set&value=10',
        );
    });

    it('shows a loading state before the first page arrives', async () => {
        const pending = deferred<ActivityPageDto>();
        ipcMock.activityPage.mockReturnValue(pending.promise);

        renderPage();

        expect(await screen.findByText('Loading activity…')).toBeInTheDocument();

        await act(async () => {
            pending.resolve(page([entry()]));
            await pending.promise;
        });

        expect(
            await screen.findByRole('list', { name: 'Recorded operations' }),
        ).toBeInTheDocument();
    });

    it('shows a readable failure instead of an empty history', async () => {
        ipcMock.activityPage.mockRejectedValue(
            new Error('cannot read the activity history: database is locked'),
        );

        renderPage();

        expect(await screen.findByText(/database is locked/)).toBeInTheDocument();
        expect(
            screen.getByText('The activity history could not be read, so no operations are shown.'),
        ).toBeInTheDocument();
        expect(screen.queryByText('No agent operation has been recorded yet.')).not.toBeInTheDocument();
    });

    it('shows the empty state with guidance when nothing was recorded', async () => {
        ipcMock.activityPage.mockResolvedValue(page([], 0));

        renderPage();

        expect(
            await screen.findByText('No agent operation has been recorded yet.'),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                'Agent operations appear here once they change files inside a registered project.',
            ),
        ).toBeInTheDocument();
        expect(screen.queryByRole('button', { name: 'Load more' })).not.toBeInTheDocument();
    });

    it('renders the recorded operations over time trend from the loaded entries', async () => {
        renderPage();

        expect(await screen.findByText('Recorded operations over time')).toBeInTheDocument();

        const legend = screen.getByRole('list', { name: 'Chart series' });
        expect(within(legend).getByText('Change sets')).toBeInTheDocument();
        expect(within(legend).getByText('Files changed')).toBeInTheDocument();
        // The footer keeps a partial page from being read as a complete history.
        expect(
            screen.getByText('Only loaded entries are charted. Use Load more to extend the range.'),
        ).toBeInTheDocument();
        expect(screen.getByText('Last recorded')).toBeInTheDocument();
    });

    it('keeps the trend card in a loading state while the first page is read', async () => {
        const pending = deferred<ActivityPageDto>();
        ipcMock.activityPage.mockReturnValue(pending.promise);

        renderPage();

        expect(await screen.findByText('Loading activity…')).toBeInTheDocument();
        expect(screen.getByText('Loading chart…')).toBeInTheDocument();

        await act(async () => {
            pending.resolve(page([entry()]));
            await pending.promise;
        });

        expect(
            await screen.findByText('Recorded operations over time'),
        ).toBeInTheDocument();
    });

    it('switches row density without refetching the history', async () => {
        const user = userEvent.setup();
        const { container } = renderPage();
        await screen.findByRole('list', { name: 'Recorded operations' });

        const callsBefore = ipcMock.activityPage.mock.calls.length;

        await user.selectOptions(screen.getByLabelText('Row density'), 'compact');

        // The compact rows only restyle the loaded rows.
        expect(container.querySelector('.activity--compact')).not.toBeNull();
        expect(
            screen.getByRole('list', { name: 'Recorded operations' }),
        ).toBeInTheDocument();
        expect(ipcMock.activityPage.mock.calls.length).toBe(callsBefore);
    });

    it('announces an unavailable history through the status pill', async () => {
        ipcMock.activityPage.mockRejectedValue(new Error('database is locked'));

        renderPage();

        expect(await screen.findByText('History unavailable')).toBeInTheDocument();
    });
});
