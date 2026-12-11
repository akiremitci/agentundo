/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Sparkline.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the stat-tile sparkline
 */

import { render, screen } from '@testing-library/react';
import type { ReactElement } from 'react';
import { afterAll, describe, expect, it } from 'vitest';

import { I18nProvider } from '../../i18n';
import { Sparkline } from './Sparkline';
import { installChartTestEnv } from './testing';

const restoreEnv = installChartTestEnv({ width: 160, height: 44 });
afterAll(() => restoreEnv());

function renderChart(node: ReactElement, locale: 'en' | 'tr' = 'en') {
    return render(<I18nProvider initialLocale={locale}>{node}</I18nProvider>);
}

describe('Sparkline', () => {
    it('summarises the trend in the accessible name of the glyph', () => {
        renderChart(<Sparkline values={[1, 2, 3]} label="Recovery rate" />);

        expect(screen.getByRole('img')).toHaveAttribute(
            'aria-label',
            'Recovery rate: latest 3, lowest 1, highest 3.',
        );
        expect(document.querySelector('.recharts-line')).not.toBeNull();
    });

    it('renders a dignified placeholder when there is no data', () => {
        const { container } = renderChart(<Sparkline values={[]} label="Recovery rate" />);

        expect(screen.getByRole('img')).toHaveAttribute(
            'aria-label',
            'No data in this range',
        );
        expect(container.querySelector('.au-sparkline__baseline')).not.toBeNull();
        expect(container.querySelector('.recharts-wrapper')).toBeNull();
    });

    it('draws the line with the tone colour token, never a literal', () => {
        const { container } = renderChart(
            <Sparkline values={[4, 5, 6]} label="Failed runs" tone="danger" />,
        );

        const path = container.querySelector('.recharts-line path');
        expect(path).not.toBeNull();
        expect(path).toHaveAttribute('stroke', 'var(--au-danger-solid)');
    });

    it('keeps a flat series visible by scaling to its own data', () => {
        const { container } = renderChart(
            <Sparkline values={[7, 7, 7]} label="Queued jobs" />,
        );

        expect(screen.getByRole('img')).toHaveAttribute(
            'aria-label',
            'Queued jobs: latest 7, lowest 7, highest 7.',
        );
        expect(container.querySelector('.recharts-line path')).toHaveAttribute('d');
    });

    it('translates the placeholder for the active locale', () => {
        renderChart(<Sparkline values={[]} label="Recovery rate" />, 'tr');

        expect(screen.getByRole('img')).toHaveAttribute('aria-label', 'Bu aralıkta veri yok');
    });
});
