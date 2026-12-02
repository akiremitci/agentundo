/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ChartTooltip.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the shared token-styled chart tooltip
 */

import { render, screen } from '@testing-library/react';
import type { ReactElement } from 'react';
import { describe, expect, it } from 'vitest';

import { I18nProvider } from '../../i18n';
import { ChartTooltip } from './ChartTooltip';

function renderTooltip(node: ReactElement, locale: 'en' | 'tr' = 'en') {
    return render(<I18nProvider initialLocale={locale}>{node}</I18nProvider>);
}

describe('ChartTooltip', () => {
    it('renders nothing while the chart has no active point', () => {
        const { container } = renderTooltip(
            <ChartTooltip
                active={false}
                label="Mon"
                payload={[{ name: 'Files', value: 3, color: 'var(--au-accent)' }]}
            />,
        );

        expect(container).toBeEmptyDOMElement();
    });

    it('renders the label, the series name and the formatted value', () => {
        renderTooltip(
            <ChartTooltip
                active
                label="Mon"
                payload={[{ name: 'Files', value: 3, color: 'var(--au-accent)' }]}
            />,
        );

        expect(screen.getByText('Mon')).toBeInTheDocument();
        expect(screen.getByText('Files')).toBeInTheDocument();
        expect(screen.getByText('3')).toBeInTheDocument();
        expect(screen.getByText('Files').parentElement).toHaveClass('au-chart-tooltip__row');
        expect(screen.getByText('3')).toHaveClass('au-chart-tooltip__value');
    });

    it('drops rows that carry no value', () => {
        const { container } = renderTooltip(
            <ChartTooltip
                active
                label="Tue"
                payload={[{ name: 'Files', value: null }, { name: 'Ops', value: 2 }]}
            />,
        );

        expect(screen.getByText('Ops')).toBeInTheDocument();
        expect(screen.queryByText('Files')).toBeNull();
        expect(container.querySelectorAll('.au-chart-tooltip__row')).toHaveLength(1);
    });

    it('formats large values with the active locale', () => {
        renderTooltip(
            <ChartTooltip active label="Tokens" payload={[{ name: 'Used', value: 12_500 }]} />,
        );

        expect(screen.getByText('12.5K')).toBeInTheDocument();
    });

    it('formats the Turkish locale with its own number rules', () => {
        renderTooltip(
            <ChartTooltip active label="Tokens" payload={[{ name: 'Used', value: 12_500 }]} />,
            'tr',
        );

        expect(screen.getByText(/^12,5.B$/)).toBeInTheDocument();
    });
});
