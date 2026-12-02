/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ChartCard.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the chart frame: heading, slots and legend
 */

import { render, screen, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { describe, expect, it } from 'vitest';

import { I18nProvider } from '../../i18n';
import { ChartCard } from './ChartCard';
import { ChartLegend } from './ChartLegend';

function renderCard(node: ReactElement) {
    return render(<I18nProvider initialLocale="en">{node}</I18nProvider>);
}

describe('ChartCard', () => {
    it('frames a plot with a heading, subtitle, actions and a footer', () => {
        renderCard(
            <ChartCard
                title="Recovery activity"
                subtitle="Last 7 days"
                actions={<button type="button">Refresh</button>}
                footer={<span>Updated 2 minutes ago</span>}
            >
                <p>plot goes here</p>
            </ChartCard>,
        );

        expect(
            screen.getByRole('heading', { level: 2, name: 'Recovery activity' }),
        ).toBeInTheDocument();
        expect(screen.getByText('Last 7 days')).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Refresh' })).toBeInTheDocument();
        expect(screen.getByText('Updated 2 minutes ago')).toBeInTheDocument();
        expect(screen.getByText('plot goes here')).toBeInTheDocument();
    });

    it('renders only the slots it is given', () => {
        renderCard(<ChartCard>only a plot</ChartCard>);

        expect(screen.queryByRole('heading')).toBeNull();
        expect(screen.queryByRole('button')).toBeNull();
        expect(screen.getByText('only a plot')).toBeInTheDocument();
    });

    it('keeps a custom legend row above the plot', () => {
        renderCard(
            <ChartCard
                title="Throughput"
                legend={
                    <ChartLegend entries={[{ id: 'files', label: 'Files' }]} />
                }
            >
                <p>plot</p>
            </ChartCard>,
        );

        const legend = screen.getByRole('list', { name: 'Chart series' });
        expect(within(legend).getByText('Files')).toBeInTheDocument();
        const plot = screen.getByText('plot');
        expect(legend.compareDocumentPosition(plot) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    });
});
