/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Modal.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the modal dialog focus, Escape and inert background
 */

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';

import { Modal } from './Modal';

/** A page with one trigger and the dialog it opens, mirroring real usage. */
function Harness({ onClose = () => undefined }: { onClose?: () => void }) {
    const [open, setOpen] = useState(false);

    return (
        <div>
            <button type="button" onClick={() => setOpen(true)}>
                Open dialog
            </button>
            <Modal
                open={open}
                onClose={() => {
                    setOpen(false);
                    onClose();
                }}
                title="Remove project"
                description="The project stays on disk; only the registration is removed."
                closeLabel="Close dialog"
                footer={
                    <button type="button" onClick={() => setOpen(false)}>
                        Cancel
                    </button>
                }
            >
                <button type="button">Remove</button>
            </Modal>
        </div>
    );
}

describe('Modal', () => {
    it('renders nothing until it is opened, then an aria-modal dialog with a name and description', async () => {
        const user = userEvent.setup();
        render(<Harness />);

        expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Open dialog' }));

        const dialog = screen.getByRole('dialog');
        expect(dialog).toHaveAttribute('aria-modal', 'true');
        expect(dialog).toHaveAccessibleName('Remove project');
        expect(dialog).toHaveAccessibleDescription(
            'The project stays on disk; only the registration is removed.',
        );
        expect(screen.getByRole('heading', { level: 2, name: 'Remove project' })).toBeInTheDocument();
    });

    it('moves focus into the dialog and gives it back to the trigger on Escape', async () => {
        const user = userEvent.setup();
        const onClose = vi.fn();
        render(<Harness onClose={onClose} />);

        const trigger = screen.getByRole('button', { name: 'Open dialog' });
        await user.click(trigger);

        expect(screen.getByRole('button', { name: 'Close dialog' })).toHaveFocus();

        await user.keyboard('{Escape}');

        expect(onClose).toHaveBeenCalledTimes(1);
        expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
        expect(trigger).toHaveFocus();
    });

    it('keeps the background out of the accessibility tree while it is open', async () => {
        const user = userEvent.setup();
        const { container } = render(<Harness />);

        expect(container).not.toHaveAttribute('inert');

        await user.click(screen.getByRole('button', { name: 'Open dialog' }));

        expect(container).toHaveAttribute('inert');

        await user.keyboard('{Escape}');

        expect(container).not.toHaveAttribute('inert');
    });

    it('closes on a backdrop press but not on a press inside the dialog', async () => {
        const user = userEvent.setup();
        const onClose = vi.fn();
        render(<Harness onClose={onClose} />);

        await user.click(screen.getByRole('button', { name: 'Open dialog' }));

        await user.click(screen.getByRole('button', { name: 'Remove' }));
        expect(onClose).not.toHaveBeenCalled();

        const backdrop = document.querySelector('.au-modal-backdrop');
        expect(backdrop).not.toBeNull();
        await user.click(backdrop as HTMLElement);

        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it('wraps Tab and Shift+Tab inside the dialog', async () => {
        const user = userEvent.setup();
        render(<Harness />);

        await user.click(screen.getByRole('button', { name: 'Open dialog' }));

        const close = screen.getByRole('button', { name: 'Close dialog' });
        const cancel = screen.getByRole('button', { name: 'Cancel' });

        expect(close).toHaveFocus();

        // Close -> Remove -> Cancel -> back to Close: focus never leaves.
        await user.tab();
        expect(screen.getByRole('button', { name: 'Remove' })).toHaveFocus();
        await user.tab();
        expect(cancel).toHaveFocus();
        await user.tab();
        expect(close).toHaveFocus();

        await user.tab({ shift: true });
        expect(cancel).toHaveFocus();
    });
});
