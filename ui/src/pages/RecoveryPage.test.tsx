/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: RecoveryPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the recovery screen against a mocked IPC layer
 */

import { render, screen, waitFor } from '@testing-library/react';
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

beforeEach(() => {
    ipcMock.listProjects.mockResolvedValue([PROJECT]);
    ipcMock.recoveryStatus.mockResolvedValue(status());
    ipcMock.recoveryHistory.mockResolvedValue([]);
    ipcMock.recoverySessions.mockResolvedValue([]);
    ipcMock.recoveryPlan.mockResolvedValue(plan());
    ipcMock.recoveryApply.mockResolvedValue(outcome());
    ipcMock.recoveryCrashRecover.mockResolvedValue([]);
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

        await screen.findByText('second');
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
});
