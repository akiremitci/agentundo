/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: BreakdownChart.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the donut breakdown chart and its shares
 */

import { render, screen, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { afterAll, describe, expect, it } from 'vitest';

import { I18nProvider } from '../../i18n';
import { BreakdownChart } from './BreakdownChart';
import { installChartTestEnv } from './testing';
import type { ChartBreakdownSlice } from './types';

const restoreEnv = installChartTestEnv();
afterAll(() => restoreEnv());

const SLICES: ChartBreakdownSlice[] = [
    { id: 'added', label: 'Added', value: 6 },
    { id: 'removed', label: 'Removed', value: 3 },
    { id: 'skipped', label: 'Skipped', value: 1 },
];

function renderChart(node: ReactElement, locale: 'en' | 'tr' = 'en') {
    return render(<I18nProvider initialLocale={locale}>{node}</I18nProvider>);
}

describe('BreakdownChart', () => {
    it('renders a role=img surface summarising slices and total', () => {
        renderChart(<BreakdownChart slices={SLICES} />);

        expect(screen.getByRole('img')).toHaveAttribute(
            'aria-label',
            'Breakdown chart with 3 segments, total 10.',
        );
        expect(document.querySelector('.recharts-pie-sector')).not.toBeNull();
    });

    it('labels every slice with its value and share instead of relying on colour', () => {
        renderChart(<BreakdownChart slices={SLICES} />);

        const legend = screen.getByRole('list', { name: 'Chart series' });
        expect(within(legend).getByText('Added')).toBeInTheDocument();
        expect(within(legend).getByText('6')).toBeInTheDocument();
        expect(within(legend).getByText('60%')).toBeInTheDocument();
        expect(within(legend).getByText('Removed')).toBeInTheDocument();
        expect(within(legend).getByText('30%')).toBeInTheDocument();
        expect(within(legend).getByText('Skipped')).toBeInTheDocument();
        expect(within(legend).getByText('10%')).toBeInTheDocument();
    });

    it('shows the centre total and repeats it for assistive technology', () => {
        const { container } = renderChart(<BreakdownChart slices={SLICES} />);

        expect(container.querySelector('.au-breakdown__total')).toHaveTextContent('10');
        expect(container.querySelector('.au-breakdown__caption')).toHaveTextContent('Total');
        // The centre is decorative because the legend already carries the numbers.
        expect(container.querySelector('.au-breakdown__center')).toHaveAttribute(
            'aria-hidden',
            'true',
        );
    });

    it('explains an empty dataset', () => {
        renderChart(<BreakdownChart slices={[]} />);

        expect(screen.getByText('No data in this range')).toBeInTheDocument();
        expect(screen.queryByRole('img')).toBeNull();
    });

    it('falls back to a baseline when the total is zero', () => {
        const zeroed = SLICES.map((slice) => ({ ...slice, value: 0 }));

        renderChart(<BreakdownChart slices={zeroed} />);

        expect(screen.getByText('All values are zero in this range.')).toBeInTheDocument();
        expect(document.querySelector('.au-chart__zero-line')).not.toBeNull();
    });

    it('keeps a single slice and explains the sparse range', () => {
        renderChart(<BreakdownChart slices={[SLICES[0] as ChartBreakdownSlice]} />);

        expect(screen.getByRole('img', { name: /a single segment, total 6/ })).toBeInTheDocument();
        expect(screen.getByText('Only one category in this range.')).toBeInTheDocument();
        expect(document.querySelector('.au-breakdown__total')).toHaveTextContent('6');
    });

    it('shows the loading placeholder with a busy status', () => {
        const { container } = renderChart(<BreakdownChart slices={SLICES} loading />);

        expect(screen.getByRole('status')).toHaveTextContent('Loading chart…');
        expect(container.querySelector('.au-skeleton')).not.toBeNull();
        expect(screen.queryByRole('img')).toBeNull();
    });

    it('translates the total caption for the active locale', () => {
        renderChart(<BreakdownChart slices={SLICES} />, 'tr');

        expect(screen.getByRole('img')).toHaveAttribute(
            'aria-label',
            '3 dilimli, toplamı 10 olan dağılım grafiği.',
        );
        expect(document.querySelector('.au-breakdown__caption')).toHaveTextContent('Toplam');
    });
});
