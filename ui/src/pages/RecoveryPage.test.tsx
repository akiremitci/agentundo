/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: RecoveryPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the recovery screen against a mocked IPC layer
 */

import { StrictMode } from 'react';

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../i18n';
import type {
    ProjectSummary,
    RecoveryApplyOutcomeDto,
    RecoveryPlanDto,
    RecoveryPlannedFileDto,
    RecoveryStatusDto,
    RecoveryTreeNodeDto,
} from '../ipc/types';
import { RecoveryPage } from './RecoveryPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        recoveryStatus: vi.fn(),
        recoveryHistory: vi.fn(),
        recoverySessions: vi.fn(),
        recoveryPlan: vi.fn(),
        recoveryApply: vi.fn(),
        recoveryCrashRecover: vi.fn(),
        recoveryTree: vi.fn(),
    },
}));

vi.mock('../ipc/client', () => ({
    ipc: ipcMock,
    isTauriRuntime: () => false,
    DEFAULT_RECOVERY_HISTORY_LIMIT: 50,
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

/** A promise whose settlement the test controls. */
interface Deferred<T> {
    readonly promise: Promise<T>;
    resolve: (value: T) => void;
    reject: (cause: unknown) => void;
}

function deferred<T>(): Deferred<T> {
    let resolve: (value: T) => void = () => undefined;
    let reject: (cause: unknown) => void = () => undefined;
    const promise = new Promise<T>((resolvePromise, rejectPromise) => {
        resolve = resolvePromise;
        reject = rejectPromise;
    });
    return { promise, resolve, reject };
}

const FINGERPRINT = 'sha256:0123456789abcdef';

const HASH_A = 'a'.repeat(64);
const HASH_B = 'b'.repeat(64);
const HASH_C = 'c'.repeat(64);

function status(overrides: Partial<RecoveryStatusDto> = {}): RecoveryStatusDto {
    return {
        projectId: 1,
        planned: 1,
        applying: 0,
        applied: 0,
        failed: 0,
        rolledBack: 0,
        total: 1,
        latest: null,
        lockHeld: true,
        lockHolderPid: 4242,
        lockHolderAgeMs: 1500,
        lockHolderOwnsProcess: false,
        lockHolderLiveness: 'alive',
        lockStale: false,
        latestChangeSetId: 5,
        ...overrides,
    };
}

function plannedFile(
    overrides: Partial<RecoveryPlannedFileDto> = {},
): RecoveryPlannedFileDto {
    return {
        path: 'src/lib.rs',
        action: 'restore',
        isIdempotent: false,
        hasConflict: true,
        conflictReason: 'content modified outside AgentUndo',
        conflictOptions: ['keep_current', 'restore_anyway', 'abort'],
        diffPreview: '@@ -1,1 +1,1 @@\n-old\n+new\n',
        currentHash: HASH_A,
        targetHash: HASH_B,
        expectedHash: HASH_C,
        targetExecutable: false,
        targetMode: 420,
        merge: null,
        ...overrides,
    };
}

function plan(targetMode: number | null = 420): RecoveryPlanDto {
    return {
        direction: 'undo',
        isRedo: false,
        projectId: 1,
        requestedScope: { kind: 'project', value: null },
        resolvedScope: { kind: 'changeSet', value: '5' },
        changeSetIds: [5],
        summary: 'undo plan: 1 change set(s)',
        fingerprint: FINGERPRINT,
        files: [plannedFile({ targetMode })],
        conflicts: [
            {
                path: 'src/lib.rs',
                reason: 'content modified outside AgentUndo',
                options: ['keep_current', 'restore_anyway', 'abort'],
            },
        ],
        actionableCount: 1,
        idempotentCount: 0,
    };
}

/** Builds a plan whose files carry no conflicts (so no resolution UI appears). */
function planOf(files: RecoveryPlannedFileDto[]): RecoveryPlanDto {
    return { ...plan(), files, conflicts: [] };
}

function outcome(overrides: Partial<RecoveryApplyOutcomeDto> = {}): RecoveryApplyOutcomeDto {
    return {
        result: 'applied',
        operationId: 42,
        message: 'undo applied 1 file action(s)',
        fileResults: { 'src/lib.rs': 'applied' },
        conflicts: [],
        safetySnapshots: {},
        safetySnapshotCount: 0,
        ...overrides,
    };
}

function renderPage(entry = '/recovery') {
    return render(
        <I18nProvider initialLocale="en">
            <MemoryRouter initialEntries={[entry]}>
                <RecoveryPage />
            </MemoryRouter>
        </I18nProvider>,
    );
}

/**
 * Renders the screen the way the application mounts it.
 *
 * The real shell uses `StrictMode`, which deliberately runs every mount effect
 * twice. That is exactly the "mount + refresh" overlap the request-token guards
 * have to survive, so the race tests use the same wrapper instead of inventing
 * a state the application can never reach.
 */
function renderPageStrict() {
    return render(
        <StrictMode>
            <I18nProvider initialLocale="en">
                <MemoryRouter initialEntries={['/recovery']}>
                    <RecoveryPage />
                </MemoryRouter>
            </I18nProvider>
        </StrictMode>,
    );
}

beforeEach(() => {
    ipcMock.listProjects.mockResolvedValue([PROJECT]);
    ipcMock.recoveryStatus.mockResolvedValue(status());
    ipcMock.recoveryHistory.mockResolvedValue([]);
    ipcMock.recoverySessions.mockResolvedValue([]);
    ipcMock.recoveryPlan.mockResolvedValue(plan());
    ipcMock.recoveryApply.mockResolvedValue(outcome());
    ipcMock.recoveryCrashRecover.mockResolvedValue([]);
    ipcMock.recoveryTree.mockResolvedValue({ nodes: [], total: 0, truncated: false });
});

/** Previews the default project scope and waits for the plan panel. */
async function previewPlan(): Promise<void> {
    const user = userEvent.setup();
    const preview = await screen.findByRole('button', { name: 'Preview' });
    await user.click(preview);
    await screen.findByRole('heading', { name: 'Plan preview' });
}

describe('RecoveryPage', () => {
    it('renders an empty state without crashing when no project is registered', async () => {
        ipcMock.listProjects.mockResolvedValue([]);

        renderPage();

        expect(
            await screen.findByText(/No projects are registered yet/),
        ).toBeInTheDocument();
        // The empty state points at the in-app registry form, not the CLI.
        expect(screen.getByText(/Register a project in the Projects screen/)).toBeInTheDocument();
        expect(screen.queryByText(/AgentUndo CLI/)).not.toBeInTheDocument();
        expect(screen.queryByRole('button', { name: 'Preview' })).not.toBeInTheDocument();
    });

    it('keeps Apply disabled until the plan is confirmed and defaults to keep-current', async () => {
        const user = userEvent.setup();
        renderPage();
        await previewPlan();

        // Keeping the current content is the safe default for every conflict.
        expect(
            screen.getByRole('radio', { name: 'Keep current content (skip)' }),
        ).toBeChecked();

        const apply = screen.getByRole('button', { name: 'Apply plan' });
        expect(apply).toBeDisabled();

        await user.click(
            screen.getByRole('checkbox', {
                name: 'I reviewed this plan and want to apply it.',
            }),
        );
        expect(apply).toBeEnabled();

        await user.click(apply);

        // The apply is bound to the previewed fingerprint and carries one
        // resolution per conflicted path instead of a single global flag.
        await waitFor(() => {
            expect(ipcMock.recoveryApply).toHaveBeenCalledWith(1, {
                direction: 'undo',
                scope: { kind: 'project' },
                allowRestoreAnyway: false,
                fingerprint: FINGERPRINT,
                resolutions: [{ path: 'src/lib.rs', resolution: 'keep_current' }],
                confirm: true,
            });
        });
    });

    it('clears a stale plan and asks for a new preview', async () => {
        const user = userEvent.setup();
        ipcMock.recoveryApply.mockResolvedValue(
            outcome({
                result: 'conflict',
                operationId: null,
                message: 'the plan changed since it was reviewed; preview it again',
                fileResults: {},
            }),
        );

        renderPage();
        await previewPlan();

        await user.click(
            screen.getByRole('checkbox', {
                name: 'I reviewed this plan and want to apply it.',
            }),
        );
        await user.click(screen.getByRole('button', { name: 'Apply plan' }));

        expect(await screen.findByText('The reviewed plan is stale')).toBeInTheDocument();
        expect(screen.queryByRole('heading', { name: 'Plan preview' })).not.toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Preview' })).toBeInTheDocument();
    });

    it('shows the permission bits the apply step will write before confirming', async () => {
        renderPage();
        await previewPlan();

        const mode = screen.getByLabelText('Mode: 0644');
        expect(mode).toBeInTheDocument();
        // The recorded 0o644 (420) keeps its octal form and explains itself.
        expect(mode).toHaveAttribute(
            'title',
            expect.stringContaining('Setuid, setgid and sticky bits are not restored'),
        );

        // The apply button is still disabled: the mode is visible before confirm.
        expect(screen.getByRole('button', { name: 'Apply plan' })).toBeDisabled();
    });

    it('marks a legacy plan without recorded bits as such', async () => {
        ipcMock.recoveryPlan.mockResolvedValue(plan(null));

        renderPage();
        await previewPlan();

        const legacy = screen.getByLabelText('Mode: legacy');
        expect(legacy).toBeInTheDocument();
        expect(legacy).toHaveAttribute(
            'title',
            expect.stringContaining('keeps its current bits'),
        );
        expect(screen.queryByText('0644')).not.toBeInTheDocument();
    });

    it('shows no mode badge on rows whose action never writes permission bits', async () => {
        ipcMock.recoveryPlan.mockResolvedValue(
            planOf([
                plannedFile({
                    path: 'gone.rs',
                    action: 'delete',
                    hasConflict: false,
                    conflictReason: null,
                    conflictOptions: [],
                    targetMode: 420,
                }),
                plannedFile({
                    path: 'kept.rs',
                    action: 'keep_current',
                    targetMode: 384,
                }),
                plannedFile({
                    path: 'same.rs',
                    action: 'restore',
                    isIdempotent: true,
                    hasConflict: false,
                    conflictReason: null,
                    conflictOptions: [],
                    targetMode: 493,
                }),
            ]),
        );

        renderPage();
        await previewPlan();

        // No mode label and no fabricated octal text for any of those rows.
        expect(screen.queryByLabelText(/^Mode:/)).not.toBeInTheDocument();
        expect(screen.queryByText('0644')).not.toBeInTheDocument();
        expect(screen.queryByText('0600')).not.toBeInTheDocument();
        expect(screen.queryByText('0755')).not.toBeInTheDocument();
    });

    it('still shows the mode badge on a real restore row', async () => {
        ipcMock.recoveryPlan.mockResolvedValue(
            planOf([
                plannedFile({
                    path: 'src/applied.rs',
                    action: 'restore_anyway',
                    targetMode: 493,
                }),
            ]),
        );

        renderPage();
        await previewPlan();

        expect(screen.getByLabelText('Mode: 0755')).toBeInTheDocument();
    });

    it('renders no fabricated mode when the payload omits targetMode', async () => {
        const withoutMode = plannedFile();
        // Simulate a payload from a backend that omits the field entirely.
        delete (withoutMode as Partial<RecoveryPlannedFileDto>).targetMode;
        ipcMock.recoveryPlan.mockResolvedValue(planOf([withoutMode]));

        renderPage();
        await previewPlan();

        expect(screen.queryByLabelText(/^Mode:/)).not.toBeInTheDocument();
        expect(screen.queryByText('0000')).not.toBeInTheDocument();
    });

    it('names the lock holder instead of showing an anonymous lock', async () => {
        renderPage();

        expect(await screen.findByText('Project locked')).toBeInTheDocument();
        expect(screen.getByText(/Lock holder: pid 4242/)).toBeInTheDocument();
        expect(screen.getByText(/1\.5s/)).toBeInTheDocument();
    });

    it('explains a stale lock and that the next run will take it over', async () => {
        ipcMock.recoveryStatus.mockResolvedValue(
            status({ lockHolderLiveness: 'dead', lockStale: true }),
        );

        renderPage();

        expect(
            await screen.findByText(
                /The process holding the project lock is gone; the next recovery run will take the lock over\./,
            ),
        ).toBeInTheDocument();
    });

    it('keeps the status strip quiet for a healthy lock', async () => {
        renderPage();

        expect(await screen.findByText('Project locked')).toBeInTheDocument();
        expect(screen.queryByText(/lock is stale/i)).not.toBeInTheDocument();
        expect(screen.queryByText(/owning process is gone|holding the project lock is gone/i))
            .not.toBeInTheDocument();
    });

    it('prefills the project and session scope handed over by another screen', async () => {
        const second: ProjectSummary = {
            id: 2,
            name: 'second',
            root: '/work/second',
            createdAt: '2026-02-01T00:00:00.000Z',
            updatedAt: '2026-02-01T00:00:00.000Z',
        };
        ipcMock.listProjects.mockResolvedValue([PROJECT, second]);
        ipcMock.recoverySessions.mockResolvedValue([
            { id: 7, agent: 'codex', changeSetCount: 2, latestChangeAt: '2026-01-02T00:00:00.000Z' },
        ]);

        renderPage('/recovery?project=2&scope=session&value=7');

        await screen.findByRole('option', { name: 'second' });
        expect(screen.getByLabelText('Project')).toHaveValue('2');
        expect(screen.getByLabelText('Scope')).toHaveValue('session');
        await waitFor(() => expect(screen.getByLabelText('Session')).toHaveValue('7'));

        // A registered project keeps the hand-over, so no degradation is reported.
        expect(
            screen.queryByText(/not registered here, so the hand-over was cleared/),
        ).not.toBeInTheDocument();

        // The hand-over is navigation state only: nothing is planned or written.
        expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(2);
        expect(ipcMock.recoveryPlan).not.toHaveBeenCalled();
        expect(ipcMock.recoveryApply).not.toHaveBeenCalled();
    });

    it('offers the session tree and task scopes and plans with them', async () => {
        const user = userEvent.setup();
        ipcMock.recoverySessions.mockResolvedValue([
            { id: 7, agent: 'codex', changeSetCount: 2, latestChangeAt: '2026-01-02T00:00:00.000Z' },
        ]);

        renderPage();
        const scopeSelect = await screen.findByLabelText('Scope');
        const options = within(scopeSelect)
            .getAllByRole('option')
            .map((option) => option.textContent);
        expect(options).toContain('Session tree');
        expect(options).toContain('Task');

        // Task scope: a free-text reference is sent as the backend's `task` tag.
        await user.selectOptions(scopeSelect, 'task');
        await user.type(screen.getByLabelText('Task reference'), ' AG-7 ');
        await user.click(screen.getByRole('button', { name: 'Preview' }));
        await waitFor(() => {
            expect(ipcMock.recoveryPlan).toHaveBeenLastCalledWith(1, {
                direction: 'undo',
                scope: { kind: 'task', value: 'AG-7' },
            });
        });

        // Session tree scope: the selected root session is sent as the
        // snake_case `session_tree` tag, never as the camelCase UI spelling.
        await user.selectOptions(scopeSelect, 'sessionTree');
        await user.selectOptions(screen.getByLabelText('Root session'), '7');
        await user.click(screen.getByRole('button', { name: 'Preview' }));
        await waitFor(() => {
            expect(ipcMock.recoveryPlan).toHaveBeenLastCalledWith(1, {
                direction: 'undo',
                scope: { kind: 'session_tree', value: 7 },
            });
        });
    });

    it('ignores malformed hand-over parameters instead of failing', async () => {
        renderPage('/recovery?project=abc&scope=unknown&value=7');

        await screen.findByLabelText('Project');
        expect(screen.getByLabelText('Project')).toHaveValue(String(PROJECT.id));
        expect(screen.getByLabelText('Scope')).toHaveValue('project');
        expect(ipcMock.recoveryPlan).not.toHaveBeenCalled();
    });

    it('drops a hand-over whose project is not registered', async () => {
        // The activity history hands over project 99, which this registry does
        // not know. A kept session scope would be resolved by the backend
        // without any project, so the whole hand-over is dropped.
        renderPage('/recovery?project=99&scope=session&value=7');

        await screen.findByLabelText('Project');
        expect(screen.getByLabelText('Project')).toHaveValue(String(PROJECT.id));
        expect(screen.getByLabelText('Scope')).toHaveValue('project');
        expect(screen.queryByLabelText('Session')).not.toBeInTheDocument();
        expect(
            screen.getByText(/not registered here, so the hand-over was cleared/),
        ).toBeInTheDocument();
        // Nothing is planned or written from a hand-over alone.
        expect(ipcMock.recoveryPlan).not.toHaveBeenCalled();
        expect(ipcMock.recoveryApply).not.toHaveBeenCalled();
    });

    it('keeps the newest registry response when two reads overlap', async () => {
        // `StrictMode` mounts the effects twice, exactly like the desktop shell,
        // so both registry reads are in flight at the same time.
        const older = deferred<readonly ProjectSummary[]>();
        const newer = deferred<readonly ProjectSummary[]>();
        ipcMock.listProjects
            .mockReturnValueOnce(older.promise)
            .mockReturnValueOnce(newer.promise);

        renderPageStrict();

        await waitFor(() => expect(ipcMock.listProjects).toHaveBeenCalledTimes(2));

        // The newest read settles first and wins.
        newer.resolve([SECOND_PROJECT]);
        await screen.findByRole('option', { name: 'second' });

        // The older read settles last with a superseded list; it must be dropped.
        older.resolve([PROJECT]);

        await waitFor(() => expect(screen.getByLabelText('Project')).toHaveValue('2'));
        expect(screen.queryByRole('option', { name: 'demo' })).not.toBeInTheDocument();
    });

    it('never renders a late journal response under another project', async () => {
        ipcMock.listProjects.mockResolvedValue([PROJECT, SECOND_PROJECT]);
        const firstProject = deferred<RecoveryStatusDto>();
        const secondProject = deferred<RecoveryStatusDto>();
        ipcMock.recoveryStatus
            .mockReturnValueOnce(firstProject.promise)
            .mockReturnValueOnce(secondProject.promise);

        const user = userEvent.setup();
        renderPage();
        await screen.findByLabelText('Project');
        await waitFor(() => expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(1));

        // Switching the project while the first read is still in flight.
        await user.selectOptions(screen.getByLabelText('Project'), '2');
        await waitFor(() => expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(2));

        secondProject.resolve(status({ projectId: 2, lockHolderPid: 2222 }));
        expect(await screen.findByText(/Lock holder: pid 2222/)).toBeInTheDocument();

        // The previous project's response arrives afterwards and must be dropped.
        firstProject.resolve(status({ projectId: 1, lockHolderPid: 1111 }));
        await waitFor(() =>
            expect(screen.queryByText(/Lock holder: pid 1111/)).not.toBeInTheDocument(),
        );
        expect(screen.getByText(/Lock holder: pid 2222/)).toBeInTheDocument();
        expect(screen.getByLabelText('Project')).toHaveValue('2');
    });

    it('lets only the newest overlapping journal read win and clears its spinner', async () => {
        ipcMock.listProjects.mockResolvedValue([PROJECT, SECOND_PROJECT]);
        const firstRead = deferred<RecoveryStatusDto>();
        const secondProjectRead = deferred<RecoveryStatusDto>();
        const newestRead = deferred<RecoveryStatusDto>();
        ipcMock.recoveryStatus
            .mockReturnValueOnce(firstRead.promise)
            .mockReturnValueOnce(secondProjectRead.promise)
            .mockReturnValueOnce(newestRead.promise);

        const user = userEvent.setup();
        renderPage();
        await screen.findByLabelText('Project');
        await waitFor(() => expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(1));

        // Two more reads for project 1 and 2 while the first one is still open:
        // every response except the newest belongs to a selection that is gone.
        await user.selectOptions(screen.getByLabelText('Project'), '2');
        await waitFor(() => expect(ipcMock.recoveryStatus).toHaveBeenCalledWith(2));
        await user.selectOptions(screen.getByLabelText('Project'), '1');
        await waitFor(() => expect(ipcMock.recoveryStatus).toHaveBeenCalledTimes(3));

        newestRead.resolve(status({ projectId: 1, lockHolderPid: 3333 }));
        expect(await screen.findByText(/Lock holder: pid 3333/)).toBeInTheDocument();

        firstRead.resolve(status({ projectId: 1, lockHolderPid: 1111 }));
        secondProjectRead.resolve(status({ projectId: 2, lockHolderPid: 2222 }));

        await waitFor(() =>
            expect(screen.queryByText(/Lock holder: pid 1111/)).not.toBeInTheDocument(),
        );
        expect(screen.queryByText(/Lock holder: pid 2222/)).not.toBeInTheDocument();
        expect(screen.getByText(/Lock holder: pid 3333/)).toBeInTheDocument();
        // The stale reads must not keep the button busy or leave a spinner behind.
        expect(screen.getByRole('button', { name: 'Refresh' })).toBeEnabled();
        expect(screen.queryByText('Loading…')).not.toBeInTheDocument();
    });

    it('clears the dropped hand-over note once a project and scope are chosen', async () => {
        ipcMock.listProjects.mockResolvedValue([PROJECT, SECOND_PROJECT]);
        const user = userEvent.setup();

        renderPage('/recovery?project=99&scope=session&value=7');

        // The degraded state is reported while it is still true.
        const note = await screen.findByText(/not registered here, so the hand-over was cleared/);
        expect(note).toBeInTheDocument();

        await user.selectOptions(screen.getByLabelText('Project'), '2');

        // A project is selected and the cleared project scope is ready to plan.
        await waitFor(() =>
            expect(
                screen.queryByText(/not registered here, so the hand-over was cleared/),
            ).not.toBeInTheDocument(),
        );
    });

    it('disables Preview while the registry is being read', async () => {
        const user = userEvent.setup();
        renderPage();
        await screen.findByLabelText('Project');

        const reload = deferred<readonly ProjectSummary[]>();
        ipcMock.listProjects.mockReturnValueOnce(reload.promise);

        // Refresh also re-reads the registry, so a stale project list cannot
        // stay on screen after a project was registered elsewhere.
        await user.click(screen.getByRole('button', { name: 'Refresh' }));
        await waitFor(() => expect(ipcMock.listProjects).toHaveBeenCalledTimes(2));

        const preview = screen.getByRole('button', { name: 'Preview' });
        expect(preview).toBeDisabled();
        // The already read project stays listed: the refresh must not blank it.
        expect(screen.getByLabelText('Project')).toHaveValue('1');

        reload.resolve([PROJECT]);
        await waitFor(() => expect(preview).toBeEnabled());
    });

    it('reports a failed journal read instead of an empty history', async () => {
        ipcMock.recoveryStatus.mockRejectedValue(new Error('journal unavailable'));

        renderPage();

        await screen.findByLabelText('Project');
        expect(
            await screen.findByText('Project recovery data could not be read'),
        ).toBeInTheDocument();
        expect(screen.getByText('journal unavailable')).toBeInTheDocument();
        // A failed read must not masquerade as an empty journal.
        expect(
            screen.queryByText(/No recovery operations have been journaled/),
        ).not.toBeInTheDocument();
        expect(screen.getByText(/The recovery history could not be read/)).toBeInTheDocument();
        // The status panel has no payload, so it does not claim a healthy lock.
        expect(screen.queryByText('Journal status')).not.toBeInTheDocument();
    });

    it('reports a failed registry read instead of an empty registry', async () => {
        ipcMock.listProjects.mockRejectedValue(new Error('registry offline'));

        renderPage();

        expect(await screen.findByText('Project list could not be read')).toBeInTheDocument();
        expect(screen.getByText('registry offline')).toBeInTheDocument();
        // A failed read must not masquerade as an empty registry.
        expect(screen.queryByText(/No projects are registered yet/)).not.toBeInTheDocument();
        expect(screen.queryByRole('button', { name: 'Preview' })).not.toBeInTheDocument();
    });

    it('drops a plan that resolves after the direction changed', async () => {
        const pendingPlan = deferred<RecoveryPlanDto>();
        ipcMock.recoveryPlan.mockReturnValueOnce(pendingPlan.promise);

        const user = userEvent.setup();
        renderPage();
        await screen.findByLabelText('Project');

        await user.click(screen.getByRole('button', { name: 'Preview' }));
        // The preview is in flight; the user changes the direction meanwhile.
        await user.click(screen.getByRole('radio', { name: 'Redo' }));
        expect(screen.getByRole('button', { name: 'Preview' })).toBeEnabled();

        pendingPlan.resolve(plan());

        // Flush the preview's continuation before asserting the panel is gone.
        await act(async () => {
            await pendingPlan.promise;
        });

        // The late plan belongs to the direction the user already left.
        expect(screen.queryByRole('heading', { name: 'Plan preview' })).not.toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Preview' })).toBeEnabled();
    });

    it('renders loading and empty project states', async () => {
        const loadingProjects = deferred<readonly ProjectSummary[]>();
        ipcMock.listProjects.mockReturnValueOnce(loadingProjects.promise);
        renderPage();
        expect(screen.getByText('Loading projects…')).toBeInTheDocument();
        loadingProjects.resolve([]);
        expect(await screen.findByText(/No projects are registered yet/)).toBeInTheDocument();
    });

    it('navigates hierarchy lazily, searches and wires multi-select to diff view', async () => {
        const user = userEvent.setup();
        const rootNode: RecoveryTreeNodeDto = {
            key: 'tool:codex',
            level: 'tool',
            label: 'codex',
            tool: 'codex',
            toolDisplay: 'Codex',
            instance: null,
            agentId: null,
            agentName: null,
            agentKind: null,
            parentAgentId: null,
            provider: null,
            model: null,
            router: null,
            segmentId: null,
            ordinal: null,
            sessionId: null,
            taskRef: null,
            changeSetId: null,
            sessionCount: 1,
            segmentCount: 0,
            operationCount: 1,
            changeSetCount: 1,
            fileCount: 2,
            insertions: 3,
            deletions: 1,
            lineStatsComplete: true,
            firstAt: 1,
            lastAt: 2,
            undoable: true,
            redoable: false,
            partiallyUndone: false,
            unknownAttribution: false,
        };
        const childNode: RecoveryTreeNodeDto = {
            ...rootNode,
            key: 'agent:7',
            level: 'agent',
            label: 'agent-7',
            tool: 'codex',
            agentId: 7,
            unknownAttribution: false,
        };
        ipcMock.recoveryTree.mockImplementation(async (_projectId: number, req: Record<string, unknown>) => {
            if (!req || req.level === undefined) {
                const search = typeof req?.search === 'string' ? req.search : '';
                if (search === 'none') return { nodes: [], total: 0, truncated: false };
                return { nodes: [rootNode], total: 1, truncated: false };
            }
            if (req.level === 'tool') {
                return { nodes: [childNode], total: 1, truncated: false };
            }
            return { nodes: [], total: 0, truncated: false };
        });

        renderPage();
        await screen.findByLabelText('Project');

        // Lazy root load
        expect(await screen.findByText('codex')).toBeInTheDocument();
        expect(ipcMock.recoveryTree).toHaveBeenCalled();

        // Expand loads children on demand
        await user.click(screen.getByRole('button', { name: 'Expand' }));
        expect(await screen.findByText('agent-7')).toBeInTheDocument();

        // Multi-select drives selection callback by checking node
        const agentCheckbox = screen.getByRole('checkbox', { name: 'agent-7' });
        await user.click(agentCheckbox);
        expect(agentCheckbox).toBeChecked();

        // Search/filter in tree
        const searchInputs = screen.getAllByLabelText('Search files, tools, agents or models');
        await user.type(searchInputs[0]!, 'none');
        await user.click(screen.getByRole('button', { name: 'Search' }));
        await waitFor(() => {
            expect(ipcMock.recoveryTree).toHaveBeenCalledWith(
                1,
                expect.objectContaining({ search: 'none' }),
            );
        });
    });

    it('wires plan file multi-select to diff view and supports view mode switching', async () => {
        const user = userEvent.setup();
        ipcMock.recoveryPlan.mockResolvedValue(
            planOf([
                plannedFile({ path: 'src/a.rs', diffPreview: '@@ -1,1 +1,1 @@\n-old\n+new\n', hasConflict: false, conflictReason: null, conflictOptions: [] }),
                plannedFile({ path: 'src/b.rs', diffPreview: '@@ -1,1 +1,1 @@\n-a\n+b\n', hasConflict: false, conflictReason: null, conflictOptions: [] }),
            ]),
        );

        renderPage();
        await previewPlan();

        // Both files listed
        expect(screen.getByRole('button', { name: /src\/a\.rs/ })).toBeInTheDocument();
        expect(screen.getByRole('button', { name: /src\/b\.rs/ })).toBeInTheDocument();

        // Multi-select: select second file via checkbox
        const bCheckbox = screen.getByRole('checkbox', { name: 'src/b.rs' });
        await user.click(bCheckbox);
        expect(bCheckbox).toBeChecked();

        // Diff view shows comparison region
        expect(screen.getByLabelText('Code comparison')).toBeInTheDocument();

        // View mode switching
        const split = screen.getByRole('button', { name: 'Side by side' });
        await user.click(split);
        expect(split).toHaveAttribute('aria-pressed', 'true');
    });

    it('supports hunk selection and dirty preview flow', async () => {
        const user = userEvent.setup();
        const hunkPlan = planOf([
            plannedFile({
                path: 'src/lib.rs',
                hasConflict: false,
                conflictReason: null,
                conflictOptions: [],
                merge: {
                    expectedSnapshot: 'snap-a',
                    targetSnapshot: 'snap-b',
                    hunks: [
                        { index: 0, header: '@@ -1,1 +1,1 @@', diff: '-old\n+new\n', safe: true, selected: true, reason: null },
                        { index: 1, header: '@@ -5,1 +5,1 @@', diff: '-a\n+b\n', safe: true, selected: true, reason: null },
                    ],
                },
            }),
        ]);
        ipcMock.recoveryPlan.mockResolvedValue(hunkPlan);

        renderPage();
        await previewPlan();

        // Hunk controls visible
        expect(screen.getByText('Hunk selection')).toBeInTheDocument();
        const checkboxes = screen.getAllByRole('checkbox');
        const hunkCheckbox = checkboxes.find((cb) => cb.closest('.recovery-hunk'));
        expect(hunkCheckbox).toBeDefined();
        await user.click(hunkCheckbox!);

        expect(await screen.findByText(/The selection changed/)).toBeInTheDocument();
        const previewSelection = screen.getByRole('button', { name: 'Preview selection' });
        await user.click(previewSelection);
        await waitFor(() => expect(ipcMock.recoveryPlan).toHaveBeenCalledTimes(2));
    });

    it('renders i18n strings in Turkish', async () => {
        render(
            <I18nProvider initialLocale="tr">
                <MemoryRouter initialEntries={['/recovery']}>
                    <RecoveryPage />
                </MemoryRouter>
            </I18nProvider>,
        );
        expect(await screen.findByRole('button', { name: 'Önizle' })).toBeInTheDocument();
        expect(screen.getByRole('heading', { name: 'Geri Yükleme' })).toBeInTheDocument();
    });

});
