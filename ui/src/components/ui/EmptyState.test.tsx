/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: EmptyState.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the explained empty state and its next action
 */

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { Button } from './Button';
import { EmptyState } from './EmptyState';

describe('EmptyState', () => {
    it('states what is missing, why, and offers the next action', () => {
        render(
            <EmptyState
                icon={<svg viewBox="0 0 24 24" aria-hidden="true" />}
                title="No projects are registered yet."
                description="Register a project to let AgentUndo capture snapshots."
                action={<Button variant="primary">Register project</Button>}
            />,
        );

        expect(screen.getByText('No projects are registered yet.')).toBeInTheDocument();
        expect(
            screen.getByText('Register a project to let AgentUndo capture snapshots.'),
        ).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Register project' })).toBeInTheDocument();
    });

    it('renders only the slots it is given', () => {
        const { container } = render(<EmptyState title="Nothing recorded" />);

        expect(screen.getByText('Nothing recorded')).toBeInTheDocument();
        expect(container.querySelector('.au-empty__icon')).toBeNull();
        expect(container.querySelector('.au-empty__description')).toBeNull();
        expect(container.querySelector('.au-empty__action')).toBeNull();
    });

    it('accepts a compact density for empty regions inside a card', () => {
        const { container } = render(<EmptyState compact title="No runs" />);

        expect(container.querySelector('.au-empty')).toHaveClass('au-empty--compact');
    });
});
