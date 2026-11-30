/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Tooltip.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for tooltip focus, hover, Escape and described-by wiring
 */

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';

import { Tooltip } from './Tooltip';

/** The sidebar case: a trigger whose visible label is hidden when collapsed. */
function Trigger({ disabled = false }: { disabled?: boolean }) {
    return (
        <Tooltip content="Standards Compliance" disabled={disabled}>
            <button type="button">Standards</button>
        </Tooltip>
    );
}

describe('Tooltip', () => {
    it('opens on keyboard focus and links itself to the trigger', async () => {
        const user = userEvent.setup();
        render(<Trigger />);

        const trigger = screen.getByRole('button', { name: 'Standards' });
        expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();

        await user.tab();

        expect(trigger).toHaveFocus();
        const tooltip = await screen.findByRole('tooltip');
        expect(tooltip).toHaveTextContent('Standards Compliance');
        expect(trigger).toHaveAttribute('aria-describedby', tooltip.id);
    });

    it('closes on blur and drops the description again', async () => {
        const user = userEvent.setup();
        render(
            <>
                <Trigger />
                <button type="button">Next control</button>
            </>,
        );

        const trigger = screen.getByRole('button', { name: 'Standards' });
        await user.tab();
        expect(await screen.findByRole('tooltip')).toBeInTheDocument();

        await user.tab();

        expect(screen.getByRole('button', { name: 'Next control' })).toHaveFocus();
        expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
        expect(trigger).not.toHaveAttribute('aria-describedby');
    });

    it('closes on Escape while the trigger keeps focus', async () => {
        const user = userEvent.setup();
        render(<Trigger />);

        await user.tab();
        expect(await screen.findByRole('tooltip')).toBeInTheDocument();

        await user.keyboard('{Escape}');

        expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Standards' })).toHaveFocus();
    });

    it('also opens on pointer hover', async () => {
        const user = userEvent.setup();
        render(<Trigger />);

        const trigger = screen.getByRole('button', { name: 'Standards' });

        await user.hover(trigger);
        expect(await screen.findByRole('tooltip')).toBeInTheDocument();

        await user.unhover(trigger);
        expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });

    it('stays closed when it is disabled', async () => {
        const user = userEvent.setup();
        render(<Trigger disabled />);

        await user.tab();

        expect(screen.getByRole('button', { name: 'Standards' })).toHaveFocus();
        expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    });
});
