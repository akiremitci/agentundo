/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AiReviewPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the AI review screen against a mocked IPC layer
 */

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../i18n';
import type {
    AiProviderDto,
    AiReviewDetailDto,
    AiReviewFindingDto,
    AiReviewPreviewDto,
    AiReviewSummaryDto,
    ProjectSummary,
} from '../ipc/types';
import { AiReviewPage } from './AiReviewPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        listProfiles: vi.fn(),
        providerList: vi.fn(),
        reviewPreview: vi.fn(),
        reviewStart: vi.fn(),
        reviewCancel: vi.fn(),
        reviewHistory: vi.fn(),
        reviewDetail: vi.fn(),
        reviewFileDiff: vi.fn(),
        findingStatus: vi.fn(),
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

const PREVIEW: AiReviewPreviewDto = {
    projectId: 1,
    changeSetIds: [10],
    changeSetCount: 1,
    fileCount: 1,
    files: [
        {
            changeSetId: 10,
            path: 'src/a.rs',
            changeKind: 'modified',
            language: 'rust',
            hunkCount: 1,
            insertions: 1,
            deletions: 1,
        },
    ],
    categories: ['general', 'security'],
    profileId: null,
    profileName: null,
    providerId: 4,
    providerLabel: 'Local Ollama',
    providerKind: 'ollama',
    providerIsLocal: true,
    model: 'model-a',
    modelVerifiedFree: true,
    requiresApproval: false,
    estimate: { inputTokens: 1200, cost: null, currency: null, priceKnown: false },
    secrets: [],
    omitted: [],
};

function finding(overrides: Partial<AiReviewFindingDto> = {}): AiReviewFindingDto {
    return {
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
        evidence: 'a + b',
        explanation: 'Checked arithmetic is missing.',
        suggestedFix: 'Use checked_add.',
        confidence: 0.8,
        referenceStatus: 'verified',
        status: 'open',
        reviewModel: 'model-a',
        createdAt: 5_000,
        ...overrides,
    };
}

const SUMMARY: AiReviewSummaryDto = {
    id: 30,
    projectId: 1,
    scope: { kind: 'project' },
    categories: ['general'],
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
};

function detail(overrides: Partial<AiReviewDetailDto> = {}): AiReviewDetailDto {
    return {
        review: SUMMARY,
        files: [
            { changeSetId: 10, path: 'src/a.rs', beforeHash: 'b', afterHash: 'a' },
        ],
        findings: [finding()],
        ...overrides,
    };
}

function renderPage(state?: unknown) {
    return render(
        <I18nProvider initialLocale="en">
            <MemoryRouter initialEntries={[{ pathname: '/review', state }]}>
                <AiReviewPage />
            </MemoryRouter>
        </I18nProvider>,
    );
}

beforeEach(() => {
    vi.clearAllMocks();
    ipcMock.listProjects.mockResolvedValue([PROJECT]);
    ipcMock.listProfiles.mockResolvedValue({ profiles: [], selectedProfileId: null });
    ipcMock.providerList.mockResolvedValue([PROVIDER]);
    ipcMock.reviewHistory.mockResolvedValue([]);
    ipcMock.reviewPreview.mockResolvedValue(PREVIEW);
    ipcMock.reviewDetail.mockResolvedValue(detail());
    ipcMock.reviewFileDiff.mockResolvedValue({
        reviewId: 30,
        changeSetId: 10,
        path: 'src/a.rs',
        language: 'rust',
        changeKind: 'modified',
        hunks: [
            {
                index: 0,
                oldStart: 4,
                newStart: 4,
                removed: ['let c = a + b;'],
                added: ['let c = a.checked_add(b);'],
                contextBefore: ['fn add(a: i32, b: i32) -> i32 {'],
                contextAfter: ['c'],
            },
        ],
    });
    ipcMock.reviewStart.mockResolvedValue({ reviewId: 30, batchCount: 1 });
    ipcMock.reviewCancel.mockResolvedValue(true);
    ipcMock.findingStatus.mockImplementation(async (request: { status: AiReviewFindingDto['status'] }) =>
        finding({ status: request.status }),
    );
});

describe('AiReviewPage', () => {
    it('explains the browser preview when no project is registered', async () => {
        ipcMock.listProjects.mockResolvedValue([]);
        renderPage();

        expect(
            await screen.findByText('Register a project before reviewing agent changes.'),
        ).toBeInTheDocument();
        expect(
            screen.getByText(/a review can only be previewed and started in the desktop shell/),
        ).toBeInTheDocument();
    });

    it('renders the selectors and every review category', async () => {
        renderPage();

        expect(await screen.findByRole('option', { name: 'demo' })).toBeInTheDocument();
        expect(await screen.findByRole('option', { name: 'Local Ollama' })).toBeInTheDocument();
        expect(screen.getByRole('option', { name: /model-a/ })).toBeInTheDocument();
        const categories = screen.getByRole('region', { name: 'Review scope' });
        expect(within(categories).getByLabelText('Security')).toBeChecked();
        expect(within(categories).getByLabelText('Performance')).not.toBeChecked();
        expect(within(categories).getByLabelText('Concurrency and Thread Safety')).toBeInTheDocument();
    });

    it('previews a review and keeps start disabled until the preview is confirmed', async () => {
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Preview review' }));

        expect(await screen.findByText('1,200')).toBeInTheDocument();
        expect(screen.getByText('src/a.rs')).toBeInTheDocument();
        expect(screen.getByText('No reliable price is known')).toBeInTheDocument();
        expect(screen.getByText(/stay on this machine/)).toBeInTheDocument();
        const start = screen.getByRole('button', { name: 'Start review' });
        expect(start).toBeDisabled();

        await user.click(screen.getByLabelText('I reviewed this preview.'));
        expect(start).toBeEnabled();
        await user.click(start);

        await waitFor(() => expect(ipcMock.reviewStart).toHaveBeenCalledTimes(1));
        const request = ipcMock.reviewStart.mock.calls[0]![0];
        expect(request.projectId).toBe(1);
        expect(request.providerId).toBe(4);
        expect(request.model).toBe('model-a');
        expect(request.confirmExternal).toBe(true);
        expect(request.allowUnverifiedModel).toBe(false);
    });

    it('requires an explicit charge acceptance for an unverified external model', async () => {
        ipcMock.providerList.mockResolvedValue([EXTERNAL_PROVIDER]);
        ipcMock.reviewPreview.mockResolvedValue({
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

        await user.click(await screen.findByRole('button', { name: 'Preview review' }));
        await user.click(await screen.findByLabelText('I reviewed this preview.'));

        const start = screen.getByRole('button', { name: 'Start review' });
        expect(start).toBeDisabled();
        await user.click(
            screen.getByLabelText('I understand the selected model may charge me.'),
        );
        expect(start).toBeEnabled();
        await user.click(start);
        await waitFor(() => expect(ipcMock.reviewStart).toHaveBeenCalledTimes(1));
        expect(ipcMock.reviewStart.mock.calls[0]![0].allowUnverifiedModel).toBe(true);
    });

    it('shows a preview error without starting anything', async () => {
        ipcMock.reviewPreview.mockRejectedValue(new Error('no recorded change'));
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Preview review' }));

        expect(await screen.findByText('no recorded change')).toBeInTheDocument();
        expect(ipcMock.reviewStart).not.toHaveBeenCalled();
    });

    it('opens a stored review and shows its findings and diff through DiffView', async () => {
        ipcMock.reviewHistory.mockResolvedValue([SUMMARY]);
        const user = userEvent.setup();
        renderPage();

        const row = await screen.findByRole('button', { name: /model-a/ });
        await user.click(row);

        expect((await screen.findAllByText('Integer overflow')).length).toBeGreaterThan(0);
        expect(screen.getAllByText(/checked_add/).length).toBeGreaterThanOrEqual(2);
        expect(screen.getByText('Use checked_add.')).toBeInTheDocument();
        expect(ipcMock.reviewFileDiff).toHaveBeenCalledWith(30, 10, 'src/a.rs');
    });

    it('filters the finding list', async () => {
        ipcMock.reviewHistory.mockResolvedValue([SUMMARY]);
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /model-a/ }));
        expect((await screen.findAllByText('Integer overflow')).length).toBeGreaterThan(0);

        await user.type(screen.getByLabelText('Search'), 'not-present');
        expect(await screen.findByText('No finding matches the active filters.')).toBeInTheDocument();
        expect(
            within(screen.getByRole('region', { name: 'Findings' })).queryByText('Integer overflow'),
        ).not.toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Clear filters' }));
        expect(screen.getAllByText('Integer overflow').length).toBeGreaterThan(0);
    });

    it('filters findings by severity', async () => {
        ipcMock.reviewHistory.mockResolvedValue([
            {
                ...SUMMARY,
                findings: undefined as unknown as never,
                severityCounts: { critical: 1, high: 1 },
            },
        ]);
        ipcMock.reviewDetail.mockResolvedValue(
            detail({ findings: [finding(), finding({ severity: 'critical', title: 'Critical one' })] }),
        );
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /model-a/ }));
        expect(await screen.findAllByText('Integer overflow')).toHaveLength(2);

        await user.selectOptions(
            screen.getByLabelText('Severity'),
            'critical',
        );
        expect(await screen.findByText('Critical one')).toBeInTheDocument();
        expect(
            within(screen.getByRole('region', { name: 'Findings' })).queryByText('Integer overflow'),
        ).not.toBeInTheDocument();
    });

    it('records a finding status change and keeps the list in sync', async () => {
        ipcMock.reviewHistory.mockResolvedValue([SUMMARY]);
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /model-a/ }));
        await screen.findAllByText('Integer overflow');

        ipcMock.reviewDetail.mockResolvedValue(
            detail({ findings: [finding({ status: 'acknowledged' })] }),
        );
        const detailRegion = screen.getByRole('region', { name: 'Finding detail' });
        await user.selectOptions(within(detailRegion).getByLabelText('Set status'), 'acknowledged');
        await user.click(within(detailRegion).getByRole('button', { name: 'Save status' }));

        await waitFor(() => expect(ipcMock.findingStatus).toHaveBeenCalledTimes(1));
        expect(ipcMock.findingStatus.mock.calls[0]![0]).toEqual({
            findingId: 21,
            status: 'acknowledged',
            note: null,
        });
        await waitFor(() =>
            expect(within(detailRegion).getByText('Acknowledged')).toBeInTheDocument(),
        );
    });

    it('shows running, completed and failed review states in history', async () => {
        ipcMock.reviewHistory.mockResolvedValue([
            { ...SUMMARY, id: 31, status: 'running' },
            { ...SUMMARY, id: 32, status: 'completed' },
            { ...SUMMARY, id: 33, status: 'failed' },
        ]);
        renderPage();

        await screen.findByText('Running');
        await screen.findByText('Completed');
        await screen.findByText('Failed');
    });

    it('cancels a running review', async () => {
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Preview review' }));
        await user.click(await screen.findByLabelText('I reviewed this preview.'));
        await user.click(screen.getByRole('button', { name: 'Start review' }));

        await user.click(screen.getAllByRole('button', { name: 'Cancel review' })[0]!);
        await waitFor(() => expect(ipcMock.reviewCancel).toHaveBeenCalledWith(30));
    });

    it('shows an empty state when a review has no findings', async () => {
        ipcMock.reviewHistory.mockResolvedValue([{ ...SUMMARY, severityCounts: {} }]);
        ipcMock.reviewDetail.mockResolvedValue(detail({ findings: [] }));
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /model-a/ }));
        expect(await screen.findByText('This review produced no findings in the selected categories.')).toBeInTheDocument();
    });

    it('shows the diff loading state while the diff is fetched', async () => {
        ipcMock.reviewHistory.mockResolvedValue([SUMMARY]);
        ipcMock.reviewFileDiff.mockImplementation(() => new Promise(() => {}));
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: /model-a/ }));
        expect(await screen.findByText('Loading diff…')).toBeInTheDocument();
    });

    it('renders review strings in Turkish when the locale is Turkish', async () => {
        const user = userEvent.setup();
        render(
            <I18nProvider initialLocale="tr">
                <MemoryRouter initialEntries={[{ pathname: '/review' }]}>
                    <AiReviewPage />
                </MemoryRouter>
            </I18nProvider>,
        );

        await user.click(await screen.findByRole('button', { name: 'İncelemeyi önizle' }));
        expect(screen.getByText('Önizleme')).toBeInTheDocument();
        await user.click(await screen.findByLabelText('Bu önizlemeyi inceledim.'));
        expect(screen.getByRole('button', { name: 'İncelemeyi başlat' })).toBeEnabled();
    });

    it('applies a route hand-over to the project and scope selectors', async () => {
        renderPage({
            aiReview: {
                projectId: 1,
                scope: { kind: 'change_set', value: '10' },
            },
        });

        expect(await screen.findByRole('option', { name: 'demo' })).toBeInTheDocument();
        expect(screen.getByDisplayValue('Change set')).toBeInTheDocument();
        expect(screen.getByDisplayValue('10')).toBeInTheDocument();
    });
});
