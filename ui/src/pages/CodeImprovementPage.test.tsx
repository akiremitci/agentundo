/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: CodeImprovementPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the code improvement screen against a mocked IPC layer
 */

import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../i18n';
import type {
    ImprovementDetailDto,
    ImprovementPreviewDto,
    ImprovementProposalDto,
    ImprovementSessionDto,
} from '../ipc/improvement';
import type { AiProviderDto, AiReviewDetailDto, ProjectSummary } from '../ipc/types';
import { CodeImprovementPage } from './CodeImprovementPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        listProfiles: vi.fn(),
        providerList: vi.fn(),
        improvementPreview: vi.fn(),
        improvementStart: vi.fn(),
        improvementCancel: vi.fn(),
        improvementHistory: vi.fn(),
        improvementDetail: vi.fn(),
        improvementProposalStatus: vi.fn(),
        improvementApplyPreview: vi.fn(),
        improvementApply: vi.fn(),
        improvementChangePlan: vi.fn(),
        improvementChangeApply: vi.fn(),
        reviewHistory: vi.fn(),
        reviewDetail: vi.fn(),
    },
}));

vi.mock('../ipc/client', () => ({
    ipc: ipcMock,
    isTauriRuntime: () => false,
}));

const PROJECT: ProjectSummary = {
    id: 1,
    name: 'demo',
    root: '/work/demo',
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
};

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

const EXTERNAL_PROVIDER: AiProviderDto = {
    ...PROVIDER,
    id: 5,
    kind: 'openrouter',
    label: 'OpenRouter',
    baseUrl: 'https://openrouter.ai/api/v1',
    isLocal: false,
    requiresKey: true,
    models: [{ model: 'paid-model', verifiedFree: false, contextWindow: null }],
};

const PREVIEW: ImprovementPreviewDto = {
    projectId: 1,
    mode: 'direct',
    scope: { kind: 'project', value: '' },
    changeSetIds: [10],
    files: [
        {
            path: 'src/a.rs',
            language: 'rust',
            baseHash: 'base',
            lineCount: 3,
            selectedHunks: [],
        },
    ],
    findings: [],
    categories: ['quality'],
    profileId: null,
    profileName: null,
    providerId: 4,
    providerLabel: 'Local Ollama',
    providerKind: 'ollama',
    providerIsLocal: true,
    model: 'model-a',
    modelVerifiedFree: true,
    requiresApproval: false,
    estimate: { inputTokens: 900, cost: null, currency: null, priceKnown: false },
    secrets: [],
    omitted: [],
    fingerprint: 'sha256:preview',
    batchCount: 1,
};

const SESSION: ImprovementSessionDto = {
    id: 7,
    projectId: 1,
    mode: 'direct',
    scope: { kind: 'project', value: '' },
    categories: ['quality'],
    customInstruction: null,
    profileId: null,
    providerLabel: 'Local Ollama',
    model: 'model-a',
    actualModel: null,
    status: 'completed',
    startedAt: 4_000,
    endedAt: 6_000,
    tokensInput: 100,
    tokensOutput: 50,
    estimatedCost: null,
    error: null,
    partial: false,
    proposalCount: 1,
};

function proposal(overrides: Partial<ImprovementProposalDto> = {}): ImprovementProposalDto {
    return {
        id: 11,
        sessionId: 7,
        category: 'quality',
        title: 'Use a constant',
        explanation: 'The literal is repeated.',
        expectedImprovement: 'One source of truth.',
        riskLevel: 'low',
        path: 'src/a.rs',
        baseHash: 'base',
        proposedHash: 'target',
        diffText: '--- a/src/a.rs\n+++ b/src/a.rs\n@@\n-let a = 1;\n+let a = 2;\n',
        hunks: [
            {
                removed: ['let a = 1;'],
                added: ['let a = 2;'],
                contextBefore: [],
                contextAfter: [],
            },
        ],
        validationStatus: 'valid',
        validationError: null,
        reviewModel: 'model-a',
        createdAt: 5_000,
        status: 'open',
        findingIds: [],
        ...overrides,
    };
}

const DETAIL: ImprovementDetailDto = {
    session: SESSION,
    proposals: [proposal()],
    applications: [],
};

const APPLIED_DETAIL: ImprovementDetailDto = {
    session: SESSION,
    proposals: [proposal({ status: 'accepted' })],
    applications: [
        {
            id: 21,
            sessionId: 7,
            status: 'applied',
            fingerprint: 'sha256:plan',
            changeSetId: 44,
            operationId: 55,
            startedAt: 6_000,
            appliedAt: 6_100,
            error: null,
        },
    ],
};

const REVIEW_DETAIL: AiReviewDetailDto = {
    review: {
        id: 30,
        projectId: 1,
        scope: { kind: 'project' },
        categories: ['bugs'],
        profileId: null,
        providerLabel: 'Local Ollama',
        model: 'model-a',
        actualModel: null,
        status: 'completed',
        startedAt: 4_000,
        endedAt: 6_000,
        tokensInput: 100,
        tokensOutput: 50,
        estimatedCost: null,
        error: null,
        partial: false,
        stale: false,
        severityCounts: { high: 1 },
    },
    files: [],
    findings: [
        {
            id: 21,
            reviewId: 30,
            severity: 'high',
            category: 'bugs',
            title: 'Integer overflow',
            description: 'The addition can overflow.',
            path: 'src/a.rs',
            lineStart: 4,
            lineEnd: 4,
            changeSetId: 10,
            hunkIndex: 0,
            evidence: null,
            explanation: null,
            suggestedFix: null,
            confidence: null,
            referenceStatus: 'verified',
            status: 'open',
            reviewModel: 'model-a',
            createdAt: 5_000,
        },
    ],
};

function renderPage(state?: unknown) {
    return render(
        <I18nProvider initialLocale="en">
            <MemoryRouter initialEntries={[{ pathname: '/improvement', state }]}>
                <CodeImprovementPage />
            </MemoryRouter>
        </I18nProvider>,
    );
}

beforeEach(() => {
    vi.clearAllMocks();
    ipcMock.listProjects.mockResolvedValue([PROJECT]);
    ipcMock.listProfiles.mockResolvedValue({ profiles: [], selectedProfileId: null });
    ipcMock.providerList.mockResolvedValue([PROVIDER]);
    ipcMock.improvementHistory.mockResolvedValue([]);
    ipcMock.improvementPreview.mockResolvedValue(PREVIEW);
    ipcMock.improvementStart.mockResolvedValue({ sessionId: 7, batchCount: 1 });
    ipcMock.improvementDetail.mockResolvedValue(DETAIL);
    ipcMock.improvementProposalStatus.mockResolvedValue(proposal({ status: 'accepted' }));
    ipcMock.improvementApplyPreview.mockResolvedValue({
        fingerprint: 'sha256:apply',
        files: [
            {
                path: 'src/a.rs',
                baseHash: 'base',
                targetHash: 'target',
                diffText: '--- a/src/a.rs\n+++ b/src/a.rs\n@@\n-let a = 1;\n+let a = 2;\n',
            },
        ],
    });
    ipcMock.improvementApply.mockResolvedValue({
        result: 'applied',
        applicationId: 21,
        changeSetId: 44,
        operationId: 55,
        message: 'applied 1 proposal',
        fileResults: { 'src/a.rs': 'applied' },
    });
    ipcMock.improvementChangePlan.mockResolvedValue({
        direction: 'undo',
        changeSetId: 44,
        fingerprint: 'sha256:plan',
        summary: 'undo improvement',
        files: [
            {
                path: 'src/a.rs',
                action: 'restore',
                isIdempotent: false,
                hasConflict: false,
                conflictReason: null,
                diffPreview: '--- a/src/a.rs\n+++ b/src/a.rs\n@@\n-let a = 2;\n+let a = 1;\n',
            },
        ],
        actionableCount: 1,
    });
    ipcMock.improvementChangeApply.mockResolvedValue({
        result: 'applied',
        operationId: 66,
        message: 'undone',
        fileResults: { 'src/a.rs': 'applied' },
    });
    ipcMock.reviewHistory.mockResolvedValue([REVIEW_DETAIL.review]);
    ipcMock.reviewDetail.mockResolvedValue(REVIEW_DETAIL);
});

describe('CodeImprovementPage', () => {
    it('previews files and tokens without calling a model', async () => {
        const user = userEvent.setup();
        renderPage();

        const previewButton = screen.getByRole('button', { name: 'Preview improvement' });
        await waitFor(() => expect(previewButton).toBeEnabled());
        await user.click(previewButton);

        expect(await screen.findByText('src/a.rs')).toBeInTheDocument();
        expect(screen.getByText('900')).toBeInTheDocument();
        expect(screen.getByText('No reliable price is known')).toBeInTheDocument();
        expect(ipcMock.improvementPreview).toHaveBeenCalledWith(
            expect.objectContaining({ projectId: 1, mode: 'direct', model: 'model-a' }),
        );
        expect(ipcMock.improvementStart).not.toHaveBeenCalled();
    });

    it('requires the preview confirmation before starting', async () => {
        const user = userEvent.setup();
        renderPage();

        const previewButton = screen.getByRole('button', { name: 'Preview improvement' });
        await waitFor(() => expect(previewButton).toBeEnabled());
        await user.click(previewButton);
        const start = await screen.findByRole('button', { name: 'Start improvement' });
        expect(start).toBeDisabled();

        await user.click(screen.getByLabelText('I reviewed this preview.'));
        expect(start).toBeEnabled();
        await user.click(start);

        await waitFor(() => {
            expect(ipcMock.improvementStart).toHaveBeenCalledWith(
                expect.objectContaining({
                    previewFingerprint: 'sha256:preview',
                    confirmExternal: true,
                    allowUnverifiedModel: false,
                }),
            );
        });
    });

    it('asks for charge acceptance for an unverified external model', async () => {
        ipcMock.providerList.mockResolvedValue([EXTERNAL_PROVIDER]);
        ipcMock.improvementPreview.mockResolvedValue({
            ...PREVIEW,
            providerId: 5,
            providerLabel: 'OpenRouter',
            providerKind: 'openrouter',
            providerIsLocal: false,
            model: 'paid-model',
            modelVerifiedFree: false,
            requiresApproval: true,
        });
        const user = userEvent.setup();
        renderPage();

        const previewButton = screen.getByRole('button', { name: 'Preview improvement' });
        await waitFor(() => expect(previewButton).toBeEnabled());
        await user.click(previewButton);
        await user.click(await screen.findByLabelText('I reviewed this preview.'));
        const start = screen.getByRole('button', { name: 'Start improvement' });
        expect(start).toBeDisabled();

        await user.click(
            screen.getByLabelText('I understand the selected model may charge me.'),
        );
        expect(start).toBeEnabled();
    });

    it('previews the exact diffs and applies only after confirmation', async () => {
        ipcMock.improvementHistory.mockResolvedValue([SESSION]);
        ipcMock.improvementDetail.mockResolvedValue(DETAIL);
        const user = userEvent.setup();
        renderPage();

        await screen.findByRole('button', { name: /Use a constant/ });
        await user.click(screen.getByRole('button', { name: 'Preview application' }));

        expect(await screen.findByText('Application preview')).toBeInTheDocument();
        const apply = screen.getByRole('button', { name: 'Apply selected proposals' });
        expect(apply).toBeDisabled();
        await user.click(screen.getByLabelText('I reviewed these exact diffs.'));
        expect(apply).toBeEnabled();
        await user.click(apply);

        await waitFor(() => {
            expect(ipcMock.improvementApply).toHaveBeenCalledWith(
                expect.objectContaining({
                    fingerprint: 'sha256:apply',
                    confirm: true,
                    selections: [{ proposalId: 11, hunks: [] }],
                }),
            );
        });
        await waitFor(() => expect(ipcMock.improvementApply).toHaveBeenCalled());
        expect(
            await screen.findByText(/The improvement was applied and recorded as a change set/),
        ).toBeInTheDocument();
    });

    it('shows a conflict without writing anything', async () => {
        ipcMock.improvementHistory.mockResolvedValue([SESSION]);
        ipcMock.improvementDetail.mockResolvedValue(DETAIL);
        const user = userEvent.setup();
        renderPage();

        await screen.findByRole('button', { name: /Use a constant/ });
        await user.click(screen.getByRole('button', { name: 'Preview application' }));
        await user.click(await screen.findByLabelText('I reviewed these exact diffs.'));
        ipcMock.improvementApply.mockResolvedValue({
            result: 'conflict',
            applicationId: null,
            changeSetId: null,
            operationId: null,
            message: 'src/a.rs changed after the proposal was generated',
            fileResults: {},
        });
        await user.click(screen.getByRole('button', { name: 'Apply selected proposals' }));

        expect(
            await screen.findByText(/Nothing was written: the file or the selection changed/),
        ).toBeInTheDocument();
        expect(ipcMock.improvementApply).toHaveBeenCalled();
    });

    it('plans and applies an undo through the recovery contract', async () => {
        ipcMock.improvementHistory.mockResolvedValue([SESSION]);
        ipcMock.improvementDetail.mockResolvedValue(APPLIED_DETAIL);
        const user = userEvent.setup();
        renderPage();

        const undoButton = await screen.findByRole('button', { name: 'Preview undo' });
        await waitFor(() => expect(undoButton).toBeEnabled());
        await user.click(undoButton);
        expect(await screen.findByText(/Recovery plan/)).toBeInTheDocument();
        const apply = screen.getByRole('button', { name: 'Apply plan' });
        expect(apply).toBeDisabled();
        await user.click(screen.getByLabelText('I reviewed this recovery plan.'));
        await user.click(apply);

        await waitFor(() => {
            expect(ipcMock.improvementChangeApply).toHaveBeenCalledWith(
                expect.objectContaining({
                    applicationId: 21,
                    direction: 'undo',
                    fingerprint: 'sha256:plan',
                    confirm: true,
                }),
            );
        });
    });

    it('opens a finding improvement with the finding preselected', async () => {
        renderPage({
            projectId: 1,
            mode: 'finding',
            findingIds: [21],
            reviewId: 30,
            scope: { kind: 'project', value: '' },
        });

        expect(
            await screen.findByRole('radio', { name: 'Review finding improvement' }),
        ).toBeChecked();
        await waitFor(() => {
            const checkbox = screen.getByRole('checkbox', {
                name: /Integer overflow/,
            }) as HTMLInputElement;
            expect(checkbox.checked).toBe(true);
        });
    });

    it('shows running, completed and failed improvement states in history', async () => {
        ipcMock.improvementHistory.mockResolvedValue([
            { ...SESSION, id: 8, status: 'running' },
            { ...SESSION, id: 9, status: 'completed' },
            { ...SESSION, id: 10, status: 'failed' },
        ]);
        renderPage();

        await screen.findByText('Running');
        await screen.findByText('Completed');
        await screen.findByText('Failed');
    });

    it('cancels a running improvement', async () => {
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Preview improvement' }));
        await user.click(await screen.findByLabelText('I reviewed this preview.'));
        await user.click(screen.getByRole('button', { name: 'Start improvement' }));

        await user.click(screen.getAllByRole('button', { name: 'Cancel improvement' })[0]!);
        await waitFor(() => expect(ipcMock.improvementCancel).toHaveBeenCalledWith(7));
    });

    it('shows an empty state when an improvement has no proposals', async () => {
        ipcMock.improvementHistory.mockResolvedValue([SESSION]);
        ipcMock.improvementDetail.mockResolvedValue({
            ...DETAIL,
            proposals: [],
        });
        renderPage();

        await screen.findByText('This improvement produced no proposal in the selected categories.');
    });

    it('renders improvement strings in Turkish when the locale is Turkish', async () => {
        const user = userEvent.setup();
        render(
            <I18nProvider initialLocale="tr">
                <MemoryRouter initialEntries={[{ pathname: '/improvement' }]}>
                    <CodeImprovementPage />
                </MemoryRouter>
            </I18nProvider>,
        );

        await user.click(await screen.findByRole('button', { name: 'İyileştirmeyi ön izle' }));
        expect(screen.getByText('Ön izleme')).toBeInTheDocument();
        await user.click(await screen.findByLabelText('Bu ön izlemeyi inceledim.'));
        expect(screen.getByRole('button', { name: 'İyileştirmeyi başlat' })).toBeEnabled();
    });

    it('keeps the apply button disabled until the apply preview is confirmed', async () => {
        ipcMock.improvementHistory.mockResolvedValue([SESSION]);
        ipcMock.improvementDetail.mockResolvedValue(DETAIL);
        const user = userEvent.setup();
        renderPage();

        await screen.findByRole('button', { name: /Use a constant/ });
        await user.click(screen.getByRole('button', { name: 'Preview application' }));

        const apply = screen.getByRole('button', { name: 'Apply selected proposals' });
        expect(apply).toBeDisabled();
        await user.click(screen.getByLabelText('I reviewed these exact diffs.'));
        expect(apply).toBeEnabled();
    });
});
