/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ReviewDiffPanel.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the AI review finding diff panel backed by DiffView
 */

import { render, screen, fireEvent } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../../i18n';
import { ReviewDiffPanel } from './ReviewDiffPanel';
import type { AiReviewFileDiffDto } from '../../ipc/types';

const DIFF: AiReviewFileDiffDto = {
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
};

function renderPanel(props: Partial<Parameters<typeof ReviewDiffPanel>[0]> = {}) {
    return render(
        <I18nProvider initialLocale="en">
            <ReviewDiffPanel diff={DIFF} loading={false} error={null} finding={null} onRetry={vi.fn()} {...props} />
        </I18nProvider>,
    );
}

describe('ReviewDiffPanel', () => {
    it('renders the diff through DiffView and exposes file path and code lines', async () => {
        renderPanel();

        expect(screen.getAllByText(/src\/a\.rs/).length).toBeGreaterThan(0);
        expect(await screen.findByText(/checked_add/)).toBeInTheDocument();
    });

    it('shows the loading state while the diff is fetched', () => {
        renderPanel({ loading: true });
        expect(screen.getByText('Loading diff…')).toBeInTheDocument();
    });

    it('shows the error state with a retry button', () => {
        renderPanel({ error: 'boom' });
        expect(screen.getByText('boom')).toBeInTheDocument();
        const retry = screen.getByRole('button', { name: 'Retry' });
        expect(retry).toBeInTheDocument();
        fireEvent.click(retry);
    });

    it('prompts to select a finding when no diff is available', () => {
        renderPanel({ diff: null });
        expect(
            screen.getByText('Select a finding to read its detail and diff.'),
        ).toBeInTheDocument();
    });

    it('highlights the hunk the finding targets', async () => {
        renderPanel({
            finding: {
                id: 21,
                reviewId: 30,
                severity: 'high',
                category: 'bugs',
                title: 'Integer overflow',
                description: 'd',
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
        });

        expect(await screen.findByText(/checked_add/)).toBeInTheDocument();
        // The targeted hunk row renders a hunk checkbox for the finding's hunk.
        expect(screen.getByRole('checkbox', { name: /@@ -4,2 \+4,2 @@/ })).toBeInTheDocument();
    });
});
