/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Tabs.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for tab activation, roving focus and panel visibility
 */

import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';

import { Tabs, type TabItem } from './Tabs';

const ITEMS: readonly TabItem[] = [
    { id: 'summary', label: 'Summary' },
    { id: 'files', label: 'Files' },
    { id: 'notes', label: 'Notes', disabled: true },
];

/** A real tab strip with exactly one panel mounted for the active tab. */
function Harness() {
    const [value, setValue] = useState('summary');

    return (
        <>
            <Tabs items={ITEMS} value={value} onChange={setValue} label="Review sections" />
            {value === 'summary' ? (
                <div role="tabpanel" aria-label="Summary panel">
                    Summary body
                </div>
            ) : null}
            {value === 'files' ? (
                <div role="tabpanel" aria-label="Files panel">
                    Files body
                </div>
            ) : null}
        </>
    );
}

describe('Tabs', () => {
    it('activates a tab on click and shows only that panel', async () => {
        const user = userEvent.setup();
        render(<Harness />);

        const strip = screen.getByRole('tablist', { name: 'Review sections' });
        const summary = within(strip).getByRole('tab', { name: 'Summary' });
        const files = within(strip).getByRole('tab', { name: 'Files' });

        expect(summary).toHaveAttribute('aria-selected', 'true');
        expect(summary).toHaveAttribute('tabindex', '0');
        expect(files).toHaveAttribute('aria-selected', 'false');
        expect(files).toHaveAttribute('tabindex', '-1');
        expect(screen.getByRole('tabpanel', { name: 'Summary panel' })).toBeInTheDocument();
        expect(screen.queryByRole('tabpanel', { name: 'Files panel' })).not.toBeInTheDocument();

        await user.click(files);

        expect(files).toHaveAttribute('aria-selected', 'true');
        expect(files).toHaveAttribute('tabindex', '0');
        expect(summary).toHaveAttribute('aria-selected', 'false');
        expect(screen.getByRole('tabpanel', { name: 'Files panel' })).toBeInTheDocument();
        expect(screen.queryByRole('tabpanel', { name: 'Summary panel' })).not.toBeInTheDocument();
    });

    it('moves focus with the arrow keys, Home and End without skipping disabled tabs', async () => {
        const user = userEvent.setup();
        render(<Harness />);

        const strip = screen.getByRole('tablist', { name: 'Review sections' });
        const summary = within(strip).getByRole('tab', { name: 'Summary' });
        const files = within(strip).getByRole('tab', { name: 'Files' });
        const notes = within(strip).getByRole('tab', { name: 'Notes' });

        expect(notes).toBeDisabled();

        await user.click(summary);
        expect(summary).toHaveFocus();

        await user.keyboard('{ArrowRight}');
        expect(files).toHaveFocus();

        // The disabled tab is skipped, so the strip wraps back to the first tab.
        await user.keyboard('{ArrowRight}');
        expect(summary).toHaveFocus();

        await user.keyboard('{ArrowLeft}');
        expect(files).toHaveFocus();

        await user.keyboard('{Home}');
        expect(summary).toHaveFocus();

        await user.keyboard('{End}');
        expect(files).toHaveFocus();
    });

    it('keeps the strip a single tab stop', () => {
        render(<Harness />);

        const strip = screen.getByRole('tablist', { name: 'Review sections' });
        const tabs = within(strip).getAllByRole('tab');

        expect(tabs).toHaveLength(3);
        expect(tabs.filter((tab) => tab.getAttribute('tabindex') === '0')).toHaveLength(1);
    });
});
