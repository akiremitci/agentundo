/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: TrendChart.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the trend chart: a11y, tooltip, states, motion
 */

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { afterAll, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../../i18n';
import { TrendChart } from './TrendChart';
import { installChartTestEnv } from './testing';
import type { ChartPoint, ChartSeries } from './types';

const restoreEnv = installChartTestEnv();
afterAll(() => restoreEnv());

const SERIES: ChartSeries[] = [
    { id: 'files', label: 'Files' },
    { id: 'ops', label: 'Operations' },
];

const POINTS: ChartPoint[] = [
    { label: 'Mon', values: { files: 3, ops: 5 } },
    { label: 'Tue', values: { files: 6, ops: 2 } },
    { label: 'Wed', values: { files: 4, ops: 7 } },
];

function renderChart(node: ReactElement, locale: 'en' | 'tr' = 'en') {
    return render(<I18nProvider initialLocale={locale}>{node}</I18nProvider>);
}

describe('TrendChart', () => {
    it('renders a role=img surface whose label summarises the data', () => {
        const { container } = renderChart(<TrendChart series={SERIES} points={POINTS} />);

        const surfaces = screen.getAllByRole('img');
        expect(surfaces).toHaveLength(1);
        expect(surfaces[0]).toHaveAttribute(
            'aria-label',
            'Trend chart showing Files, Operations across 3 data points.',
        );
        expect(surfaces[0]).toHaveClass('recharts-surface');
        expect(container.querySelector('.recharts-wrapper')).not.toBeNull();
    });

    it('lists every series in an accessible legend', () => {
        renderChart(<TrendChart series={SERIES} points={POINTS} />);

        const legend = screen.getByRole('list', { name: 'Chart series' });
        expect(within(legend).getByText('Files')).toBeInTheDocument();
        expect(within(legend).getByText('Operations')).toBeInTheDocument();
    });

    it('opens the tooltip when the pointer moves across the plot', async () => {
        const { container } = renderChart(<TrendChart series={SERIES} points={POINTS} />);

        const wrapper = container.querySelector('.recharts-wrapper');
        expect(wrapper).not.toBeNull();
        fireEvent.mouseMove(wrapper as Element, { clientX: 140, clientY: 90 });

        const tooltip = await waitFor(() => {
            const box = document.querySelector('.au-chart-tooltip');
            expect(box).not.toBeNull();
            return box as HTMLElement;
        });

        expect(within(tooltip).getByText('Files')).toBeInTheDocument();
        expect(within(tooltip).getByText('Operations')).toBeInTheDocument();
        expect(within(tooltip).getByText(/^(Mon|Tue|Wed)$/)).toBeInTheDocument();

        // Every series of the active point contributes one numeric row; querying a
        // single digit would be ambiguous because all series render a value.
        const values = within(tooltip).getAllByText(/^\d+$/);
        expect(values).toHaveLength(SERIES.length);
        for (const value of values) {
            expect(value).toHaveClass('au-chart-tooltip__value');
        }
    });

    it('moves the tooltip with the arrow keys once the surface is reached', async () => {
        renderChart(<TrendChart series={SERIES} points={POINTS} />);

        const surface = screen.getByRole('img');
        expect(surface).toHaveAttribute('tabindex', '0');
        fireEvent.keyDown(surface, { key: 'ArrowRight' });

        await waitFor(() => {
            expect(document.querySelector('.au-chart-tooltip')).not.toBeNull();
        });
    });

    it('explains an empty dataset instead of drawing an empty box', () => {
        renderChart(<TrendChart series={SERIES} points={[]} />);

        expect(screen.getByText('No data in this range')).toBeInTheDocument();
        expect(screen.queryByRole('img')).toBeNull();
    });

    it('announces the loading state and keeps a skeleton in the plot', () => {
        const { container } = renderChart(
            <TrendChart series={SERIES} points={POINTS} loading />,
        );

        expect(screen.getByRole('status')).toHaveTextContent('Loading chart…');
        expect(container.querySelector('[aria-busy="true"]')).not.toBeNull();
        expect(container.querySelector('.au-skeleton')).not.toBeNull();
        expect(screen.queryByRole('img')).toBeNull();
    });

    it('falls back to a baseline when every value is zero', () => {
        const zeroed = POINTS.map((point) => ({
            ...point,
            values: { files: 0, ops: 0 },
        }));

        renderChart(<TrendChart series={SERIES} points={zeroed} />);

        expect(screen.getByText('All values are zero in this range.')).toBeInTheDocument();
        expect(document.querySelector('.au-chart__zero-line')).not.toBeNull();
        expect(screen.queryByRole('img')).toBeNull();
    });

    it('keeps a single point visible and explains the sparse range', () => {
        renderChart(<TrendChart series={[SERIES[0] as ChartSeries]} points={[POINTS[0] as ChartPoint]} />);

        expect(screen.getByRole('img', { name: /with a single data point/ })).toBeInTheDocument();
        expect(screen.getByText('Only one data point in this range.')).toBeInTheDocument();
    });

    it('stamps the reduced motion preference and still renders the plot', () => {
        vi.spyOn(window, 'matchMedia').mockImplementation(
            (query: string) =>
                ({
                    matches: query.includes('prefers-reduced-motion'),
                    media: query,
                    onchange: null,
                    addListener: () => undefined,
                    removeListener: () => undefined,
                    addEventListener: () => undefined,
                    removeEventListener: () => undefined,
                    dispatchEvent: () => false,
                }) as MediaQueryList,
        );

        const { container } = renderChart(<TrendChart series={SERIES} points={POINTS} />);

        expect(container.querySelector('[data-reduced-motion="true"]')).not.toBeNull();
        expect(screen.getByRole('img')).toBeInTheDocument();
    });

    it('translates the empty state for the active locale', () => {
        renderChart(<TrendChart series={SERIES} points={[]} />, 'tr');

        expect(screen.getByText('Bu aralıkta veri yok')).toBeInTheDocument();
    });
});
