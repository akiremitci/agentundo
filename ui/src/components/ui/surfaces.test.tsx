/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: surfaces.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the badge, card, stat, page header, toolbar and skeleton primitives
 */

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { Badge, Pill } from './Badge';
import { Card, Panel } from './Card';
import { PageHeader } from './PageHeader';
import { Skeleton } from './Skeleton';
import { Stat } from './Stat';
import { Toolbar } from './Toolbar';

describe('Badge', () => {
    it('pairs its tone with text and hides a decorative glyph', () => {
        const { container } = render(
            <Badge tone="warning" icon={<svg viewBox="0 0 24 24" />}>
                Conflict
            </Badge>,
        );

        const badge = screen.getByText('Conflict');
        expect(badge).toHaveClass('au-badge--warning', 'au-badge--subtle', 'au-badge--sm');
        expect(container.querySelector('.au-badge__icon')).toHaveAttribute(
            'aria-hidden',
            'true',
        );
    });

    it('renders a pill with a dot that is not announced separately', () => {
        const { container } = render(<Pill dot>3 projects</Pill>);

        expect(screen.getByText('3 projects')).toHaveClass('au-badge--pill');
        expect(container.querySelector('.au-badge__dot')).toHaveAttribute(
            'aria-hidden',
            'true',
        );
    });
});

describe('Card', () => {
    it('renders a titled section with actions and a footer', () => {
        render(
            <Card
                eyebrow="Tracking"
                title="Recent activity"
                actions={<button type="button">Refresh</button>}
                footer={<span>Updated just now</span>}
            >
                <p>No operation recorded.</p>
            </Card>,
        );

        expect(screen.getByRole('heading', { level: 2, name: 'Recent activity' })).toBeInTheDocument();
        expect(screen.getByText('Tracking')).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Refresh' })).toBeInTheDocument();
        expect(screen.getByText('Updated just now')).toBeInTheDocument();
        expect(screen.getByText('No operation recorded.')).toBeInTheDocument();
    });

    it('renders a panel as a raised surface and keeps an empty header out', () => {
        const { container } = render(<Panel>Body only</Panel>);

        expect(container.firstElementChild).toHaveClass('au-card--raised');
        expect(container.querySelector('.au-card__header')).toBeNull();
        expect(screen.getByText('Body only')).toBeInTheDocument();
    });
});

describe('Stat', () => {
    it('shows the metric, its delta and the secondary line', () => {
        render(
            <Stat
                label="Recovered files"
                value="42"
                delta={{ value: '+3', tone: 'success' }}
                secondary="in the last 24 hours"
            />,
        );

        expect(screen.getByText('Recovered files')).toBeInTheDocument();
        expect(screen.getByText('42')).toBeInTheDocument();
        expect(screen.getByText('+3')).toHaveClass('au-stat__delta--success');
        expect(screen.getByText('in the last 24 hours')).toBeInTheDocument();
    });
});

describe('PageHeader', () => {
    it('owns the single level-1 heading and the description', () => {
        render(
            <PageHeader
                eyebrow="Tracking"
                title="Recovery"
                description="Restore the workspace to a captured snapshot."
                id="recovery-title"
            />,
        );

        const heading = screen.getByRole('heading', { level: 1, name: 'Recovery' });
        expect(heading).toHaveAttribute('id', 'recovery-title');
        expect(screen.getByText('Tracking')).toBeInTheDocument();
        expect(
            screen.getByText('Restore the workspace to a captured snapshot.'),
        ).toBeInTheDocument();
    });
});

describe('Toolbar', () => {
    it('exposes its accessible name and keeps its controls reachable', () => {
        render(
            <Toolbar label="Filters">
                <button type="button">All</button>
            </Toolbar>,
        );

        expect(screen.getByRole('group', { name: 'Filters' })).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'All' })).toBeInTheDocument();
    });
});

describe('Skeleton', () => {
    it('stays decorative and keeps the requested number of lines', () => {
        const { container } = render(<Skeleton variant="text" lines={3} />);

        const skeleton = container.querySelector('.au-skeleton');
        expect(skeleton).toHaveAttribute('aria-hidden', 'true');
        expect(container.querySelectorAll('.au-skeleton__line')).toHaveLength(3);
    });

    it('renders one block for the rect variant', () => {
        const { container } = render(<Skeleton variant="rect" width={120} height={40} />);

        const skeleton = container.querySelector('.au-skeleton');
        expect(skeleton).toHaveClass('au-skeleton--rect');
        expect(skeleton).toHaveStyle({ width: '120px', height: '40px' });
        expect(container.querySelectorAll('.au-skeleton__line')).toHaveLength(0);
    });
});
