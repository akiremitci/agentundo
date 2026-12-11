/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StatusDot.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests proving a status dot never relies on colour alone
 */

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { StatusDot } from './StatusDot';

describe('StatusDot', () => {
    it('always renders the state as text next to the coloured dot', () => {
        render(<StatusDot tone="danger" label="Disconnected" />);

        const label = screen.getByText('Disconnected');
        expect(label).toBeVisible();

        const dot = label.parentElement?.querySelector('.au-status__dot');
        expect(dot).toHaveClass('au-status__dot--danger');
        // The dot carries no text, so it must not be announced twice.
        expect(dot).toHaveAttribute('aria-hidden', 'true');
    });

    it('adds the pulse class only when the state is live', () => {
        const { container, rerender } = render(<StatusDot tone="success" label="Connected" />);

        expect(container.querySelector('.au-status__dot')).not.toHaveClass(
            'au-status__dot--pulse',
        );

        rerender(<StatusDot tone="success" label="Connected" pulse />);

        expect(container.querySelector('.au-status__dot')).toHaveClass('au-status__dot--pulse');
    });

    it('defaults to the neutral tone', () => {
        const { container } = render(<StatusDot label="Idle" />);

        expect(container.querySelector('.au-status__dot')).toHaveClass(
            'au-status__dot--neutral',
        );
        expect(screen.getByText('Idle')).toBeInTheDocument();
    });
});
