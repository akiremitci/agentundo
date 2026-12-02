/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StatusPill.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the status pill variants, icons and pulse
 */

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { IconInfo } from '../icons';
import { StatusPill, type StatusPillVariant } from './StatusPill';

describe('StatusPill', () => {
    const variants: StatusPillVariant[] = [
        'success',
        'warning',
        'danger',
        'info',
        'neutral',
        'unknown',
    ];

    it.each(variants)('renders the %s variant with its label', (variant) => {
        const { container } = render(<StatusPill variant={variant} label={`state-${variant}`} />);

        const pill = container.querySelector('.au-status-pill');
        expect(pill).toHaveClass(`au-status-pill--${variant}`);
        expect(screen.getByText(`state-${variant}`)).toBeVisible();
    });

    it('renders an icon per variant and hides it from assistive technology', () => {
        const { container } = render(<StatusPill variant="success" label="Applied" />);

        const icon = container.querySelector('.au-status-pill__icon');
        expect(icon).toHaveAttribute('aria-hidden', 'true');
        expect(icon?.querySelector('svg')).toBeInTheDocument();
    });

    it('renders no default icon for the neutral variant', () => {
        const { container } = render(<StatusPill variant="neutral" label="Idle" />);

        expect(container.querySelector('.au-status-pill__icon')).toBeNull();
    });

    it('hides every icon when showIcon is false but keeps the label', () => {
        const { container } = render(
            <StatusPill variant="warning" label="Stale" showIcon={false} />,
        );

        expect(container.querySelector('.au-status-pill__icon')).toBeNull();
        expect(screen.getByText('Stale')).toBeVisible();
    });

    it('accepts a caller-supplied icon that replaces the default glyph', () => {
        const { container } = render(
            <StatusPill variant="success" label="Custom" icon={<IconInfo data-testid="custom" />} />,
        );

        expect(screen.getByTestId('custom')).toBeInTheDocument();
        // Exactly one glyph is rendered: the caller's, not the variant's.
        expect(container.querySelectorAll('.au-status-pill__icon svg')).toHaveLength(1);
        expect(container.querySelectorAll('svg')).toHaveLength(1);
    });

    it('switches between the sm and md sizes', () => {
        const { container, rerender } = render(<StatusPill size="sm" label="Small" />);

        expect(container.querySelector('.au-status-pill')).toHaveClass('au-status-pill--sm');

        rerender(<StatusPill size="md" label="Medium" />);
        expect(container.querySelector('.au-status-pill')).toHaveClass('au-status-pill--md');
    });

    it('adds the live pulse only when asked', () => {
        const { container, rerender } = render(<StatusPill variant="success" label="Live" />);

        expect(container.querySelector('.au-status-pill')).not.toHaveClass(
            'au-status-pill--pulse',
        );

        rerender(<StatusPill variant="success" label="Live" pulse />);
        expect(container.querySelector('.au-status-pill')).toHaveClass('au-status-pill--pulse');
    });

    it('forwards accessibility attributes to the pill element', () => {
        render(
            <StatusPill variant="info" label="Recovery" aria-label="Recovery state" role="note" />,
        );

        const pill = screen.getByRole('note');
        expect(pill).toHaveAttribute('aria-label', 'Recovery state');
        expect(pill).toHaveTextContent('Recovery');
    });

    it('keeps the unknown variant visually distinct from every real state', () => {
        const { container } = render(<StatusPill variant="unknown" label="Unknown" />);

        const pill = container.querySelector('.au-status-pill');
        expect(pill).toHaveClass('au-status-pill--unknown');
        // The unknown state never borrows a success or info colour class.
        expect(pill).not.toHaveClass('au-status-pill--success');
        expect(pill).not.toHaveClass('au-status-pill--info');
    });
});
