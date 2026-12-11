/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: improvement-diff-panel.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the code improvement diff panel backed by DiffView
 */

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { I18nProvider } from '../../i18n';
import { ImprovementDiffPanel } from './improvement-diff-panel';

const SOURCES = [
    {
        path: 'src/a.rs',
        diffText: '--- a/src/a.rs\n+++ b/src/a.rs\n@@\n-let a = 1;\n+let a = 2;\n',
    },
];

function renderPanel(props: Partial<Parameters<typeof ImprovementDiffPanel>[0]> = {}) {
    return render(
        <I18nProvider initialLocale="en">
            <ImprovementDiffPanel sources={SOURCES} {...props} />
        </I18nProvider>,
    );
}

describe('ImprovementDiffPanel', () => {
    it('renders the proposal diff through DiffView', async () => {
        renderPanel();

        expect(screen.getAllByText('src/a.rs').length).toBeGreaterThan(0);
        expect(screen.getAllByText('2').length).toBeGreaterThan(0);
        expect(screen.getAllByText('let').length).toBeGreaterThanOrEqual(2);
    });

    it('shows the empty state when there are no diff sources', () => {
        renderPanel({ sources: [] });
        expect(
            screen.getByText('Select at least one applicable proposal and hunk.'),
        ).toBeInTheDocument();
    });

    it('renders multiple files', async () => {
        renderPanel({
            sources: [
                { path: 'src/a.rs', diffText: '@@\n-old\n+new\n' },
                { path: 'src/b.rs', diffText: '@@\n-removed\n+added\n' },
            ],
        });
        expect(screen.getAllByText('src/a.rs').length).toBeGreaterThan(0);
        expect(screen.getAllByText('src/b.rs').length).toBeGreaterThan(0);
    });
});
