/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: HealthBar.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the aggregate health bar and its unknown state
 */

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { HealthBar } from './HealthBar';
import { renderWithI18n, withI18n } from './testUtils';

describe('HealthBar', () => {
    it('exposes a measured value as a labelled meter', () => {
        const { container } = renderWithI18n(<HealthBar value={0.82} />);

        const meter = screen.getByRole('meter', { name: 'Health' });
        expect(meter).toHaveAttribute('aria-valuenow', '82');
        expect(meter).toHaveAttribute('aria-valuemin', '0');
        expect(meter).toHaveAttribute('aria-valuemax', '100');
        expect(meter).toHaveAttribute('aria-valuetext', '82%');

        expect(container.querySelector('.au-health')).toHaveClass('au-health--success');
        expect(container.querySelector('.au-health__value')).toHaveTextContent('82%');
        expect(container.querySelector('.au-health__fill')).toHaveStyle({ width: '82%' });
    });

    it.each([null, undefined, Number.NaN])(
        'answers unknown for the unmeasurable value %s instead of showing zero',
        (value) => {
            const { container } = renderWithI18n(<HealthBar value={value as number} />);

            const root = container.querySelector('.au-health');
            expect(root).toHaveAttribute('data-state', 'unknown');
            expect(root).toHaveClass('au-health--unknown');
            // No meter value: assistive technology must not hear a score.
            expect(screen.queryByRole('meter')).toBeNull();
            expect(container.querySelector('.au-health__track--unknown')).toBeInTheDocument();
            expect(container.querySelector('.au-health__fill')).toBeNull();
            expect(container).toHaveTextContent('Unknown');
        },
    );

    it('names the unknown state through the image role', () => {
        renderWithI18n(<HealthBar value={null} />);

        expect(screen.getByRole('img', { name: 'Health: Unknown' })).toBeInTheDocument();
    });

    it('clamps out-of-range values instead of overflowing the track', () => {
        const { container, rerender } = render(withI18n(<HealthBar value={1.4} />));

        expect(screen.getByRole('meter')).toHaveAttribute('aria-valuenow', '100');
        expect(container.querySelector('.au-health__fill')).toHaveStyle({ width: '100%' });

        rerender(withI18n(<HealthBar value={-0.3} />));
        expect(screen.getByRole('meter')).toHaveAttribute('aria-valuenow', '0');
        expect(container.querySelector('.au-health__fill')).toHaveStyle({ width: '0%' });
    });

    it('derives the tone from the value', () => {
        const healthy = renderWithI18n(<HealthBar value={0.9} />);
        expect(healthy.container.querySelector('.au-health')).toHaveClass('au-health--success');
        healthy.unmount();

        const warning = renderWithI18n(<HealthBar value={0.5} />);
        expect(warning.container.querySelector('.au-health')).toHaveClass('au-health--warning');
        warning.unmount();

        const danger = renderWithI18n(<HealthBar value={0.2} />);
        expect(danger.container.querySelector('.au-health')).toHaveClass('au-health--danger');
    });

    it('accepts a tone override', () => {
        const { container } = renderWithI18n(<HealthBar value={0.9} tone="neutral" />);

        expect(container.querySelector('.au-health')).toHaveClass('au-health--neutral');
        expect(container.querySelector('.au-health')).not.toHaveClass('au-health--success');
    });

    it('accepts a custom label and can hide the percentage', () => {
        renderWithI18n(<HealthBar value={0.5} label="Watcher coverage" showValue={false} />);

        const meter = screen.getByRole('meter', { name: 'Watcher coverage' });
        expect(meter).toHaveAttribute('aria-valuenow', '50');
        expect(screen.queryByText('50%')).toBeNull();
        expect(screen.getByText('Watcher coverage')).toBeVisible();
    });

    it('renders the Turkish default label', () => {
        renderWithI18n(<HealthBar value={0.8} />, 'tr');

        expect(screen.getByRole('meter', { name: 'Sağlık' })).toBeInTheDocument();
    });

    it('keeps the label readable when the bar itself is unknown', () => {
        const { container } = renderWithI18n(<HealthBar value={null} label="Adapter health" />);

        expect(container.querySelector('.au-health__label')).toHaveTextContent('Adapter health');
        expect(screen.getByRole('img', { name: 'Adapter health: Unknown' })).toBeInTheDocument();
    });
});

describe('HealthBar outside the i18n provider', () => {
    it('requires the i18n provider for its default label', () => {
        // The component reads its default label from the dictionary, so it
        // must fail loudly rather than silently printing a raw key.
        expect(() => render(<HealthBar value={0.5} />)).toThrow(
            'useI18n must be used inside an I18nProvider',
        );
    });
});
