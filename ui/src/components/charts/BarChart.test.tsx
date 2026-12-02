/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: BarChart.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the grouped and stacked bar chart
 */

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../../i18n';
import { BarChart } from './BarChart';
import { installChartTestEnv } from './testing';
import type { ChartPoint, ChartSeries } from './types';

const restoreEnv = installChartTestEnv();
afterAll(() => restoreEnv());

/**
 * recharts only paints the final bar rectangles once its entrance animation has
 * run, and jsdom animation frames are unreliable while the full suite loads the
 * machine. The geometry assertions therefore run on the reduced-motion path:
 * that path must draw exactly the same bars, it only skips the animation, so
 * the fill and texture assertions stay deterministic instead of timing-bound.
 */
beforeEach(() => {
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
});

afterEach(() => {
    vi.restoreAllMocks();
});

const SERIES: ChartSeries[] = [
    { id: 'restored', label: 'Restored' },
    { id: 'failed', label: 'Failed' },
];

const POINTS: ChartPoint[] = [
    { label: 'v1.0', values: { restored: 8, failed: 2 } },
    { label: 'v1.1', values: { restored: 5, failed: 1 } },
];

function renderChart(node: ReactElement) {
    return render(<I18nProvider initialLocale="en">{node}</I18nProvider>);
}

describe('BarChart', () => {
    it('renders a labelled role=img surface with a legend for every series', () => {
        const { container } = renderChart(<BarChart series={SERIES} points={POINTS} />);

        expect(screen.getByRole('img')).toHaveAttribute(
            'aria-label',
            'Bar chart comparing Restored, Failed across 2 categories.',
        );
        expect(container.querySelector('.recharts-wrapper')).not.toBeNull();

        const legend = screen.getByRole('list', { name: 'Chart series' });
        expect(within(legend).getByText('Restored')).toBeInTheDocument();
        expect(within(legend).getByText('Failed')).toBeInTheDocument();
    });

    it('textures multi-series bars so colour is never the only signal', async () => {
        const { container } = renderChart(<BarChart series={SERIES} points={POINTS} />);

        // recharts emits its own clipPath <defs> first, so the texture patterns are
        // searched across the whole surface rather than inside the first <defs>.
        const patterns = container.querySelectorAll('pattern');
        expect(patterns).toHaveLength(1);
        expect(patterns[0]?.id).toMatch(/^au-bar-/);

        // The textured fill only reaches the DOM once the entrance animation has
        // drawn the bar rectangles.
        await waitFor(() => {
            expect(container.querySelector('[fill^="url(#au-bar-"]')).not.toBeNull();
        });
    });

    it('keeps a single series solid instead of inventing a texture', async () => {
        const { container } = renderChart(
            <BarChart series={[SERIES[0] as ChartSeries]} points={POINTS} />,
        );

        expect(container.querySelector('pattern')).toBeNull();

        const bar = await waitFor(() => {
            const rect = container.querySelector('.recharts-bar-rectangle [fill]');
            expect(rect).not.toBeNull();
            return rect as Element;
        });
        expect(bar).toHaveAttribute('fill', 'var(--au-accent)');
    });

    it('renders the stacked layout without losing the accessible summary', () => {
        renderChart(<BarChart series={SERIES} points={POINTS} layout="stacked" />);

        expect(screen.getByRole('img')).toHaveAttribute(
            'aria-label',
            'Bar chart comparing Restored, Failed across 2 categories.',
        );
        expect(document.querySelectorAll('.recharts-bar-rectangle')).toHaveLength(4);
    });

    it('opens the tooltip on pointer movement', async () => {
        const { container } = renderChart(<BarChart series={SERIES} points={POINTS} />);

        fireEvent.mouseMove(container.querySelector('.recharts-wrapper') as Element, {
            clientX: 160,
            clientY: 80,
        });

        const tooltip = await waitFor(() => {
            const box = document.querySelector('.au-chart-tooltip');
            expect(box).not.toBeNull();
            return box as HTMLElement;
        });
        expect(within(tooltip).getByText('Restored')).toBeInTheDocument();
    });

    it('explains an empty dataset', () => {
        renderChart(<BarChart series={SERIES} points={[]} />);

        expect(screen.getByText('No data in this range')).toBeInTheDocument();
        expect(screen.queryByRole('img')).toBeNull();
    });

    it('falls back to a baseline when every value is zero', () => {
        const zeroed = POINTS.map((point) => ({
            ...point,
            values: { restored: 0, failed: 0 },
        }));

        renderChart(<BarChart series={SERIES} points={zeroed} />);

        expect(screen.getByText('All values are zero in this range.')).toBeInTheDocument();
        expect(document.querySelector('.au-chart__zero-line')).not.toBeNull();
    });

    it('keeps a single category and explains the sparse range', () => {
        renderChart(
            <BarChart series={SERIES} points={[POINTS[0] as ChartPoint]} />,
        );

        expect(screen.getByRole('img', { name: /for a single category/ })).toBeInTheDocument();
        expect(screen.getByText('Only one data point in this range.')).toBeInTheDocument();
    });
});
