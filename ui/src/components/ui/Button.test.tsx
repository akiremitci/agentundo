/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Button.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the shared button variants, disabled and loading states
 */

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { IconPlus } from '../icons';
import { Button } from './Button';

describe('Button', () => {
    it('never fires its handler while it is disabled', async () => {
        const user = userEvent.setup();
        const onClick = vi.fn();
        render(
            <Button disabled onClick={onClick}>
                Save
            </Button>,
        );

        const button = screen.getByRole('button', { name: 'Save' });
        expect(button).toBeDisabled();

        await user.click(button);

        expect(onClick).not.toHaveBeenCalled();
    });

    it('marks a loading button busy and blocks activation', async () => {
        const user = userEvent.setup();
        const onClick = vi.fn();
        render(
            <Button loading onClick={onClick}>
                Saving
            </Button>,
        );

        const button = screen.getByRole('button', { name: 'Saving' });
        expect(button).toHaveAttribute('aria-busy', 'true');
        expect(button).toBeDisabled();
        expect(button.querySelector('.au-btn__spinner')).not.toBeNull();

        await user.click(button);

        expect(onClick).not.toHaveBeenCalled();
    });

    it('renders every variant and size combination without losing the label', () => {
        for (const variant of ['primary', 'secondary', 'ghost', 'danger'] as const) {
            for (const size of ['sm', 'md'] as const) {
                const { unmount } = render(
                    <Button variant={variant} size={size}>
                        Action
                    </Button>,
                );

                const button = screen.getByRole('button', { name: 'Action' });
                expect(button).toHaveClass('au-btn', `au-btn--${variant}`, `au-btn--${size}`);
                expect(button).toHaveAttribute('type', 'button');

                unmount();
            }
        }
    });

    it('names an icon-only button through its aria-label and hides the glyph', () => {
        render(<Button icon={<IconPlus />} aria-label="Add project" />);

        const button = screen.getByRole('button', { name: 'Add project' });
        expect(button).toHaveClass('au-btn--icon');

        const glyph = button.querySelector('.au-btn__icon');
        expect(glyph).toHaveAttribute('aria-hidden', 'true');
    });

    it('keeps the label in the accessibility tree while loading', () => {
        render(<Button loading>Saving</Button>);

        // The spinner replaces the icon, never the text, so the button keeps
        // the same name during and after the request.
        expect(screen.getByRole('button', { name: 'Saving' })).toBeInTheDocument();
    });
});
