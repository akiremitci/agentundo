/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Modal.tsx
 * Author: Ahmet Kiremitci
 * Description: Modal dialog with focus trap, Escape handling and focus restore
 */

import {
    useEffect,
    useId,
    useRef,
    type KeyboardEvent,
    type ReactNode,
} from 'react';
import { createPortal } from 'react-dom';

import { cn } from '../../lib/cn';
import { IconClose } from '../icons';
import { Button } from './Button';

/** Props of {@link Modal}. */
export interface ModalProps {
    /** Whether the dialog is mounted. */
    open: boolean;
    /** Called on Escape, backdrop click and the close button. */
    onClose: () => void;
    /** Dialog title, rendered as a level-2 heading. */
    title: ReactNode;
    /** Optional explanatory paragraph below the title. */
    description?: ReactNode;
    /** Dialog body. */
    children?: ReactNode;
    /** Action row pinned below the body. */
    footer?: ReactNode;
    /** Width preset. */
    size?: 'sm' | 'md' | 'lg';
    /** Accessible name of the close button; supplied by the caller so it is translated. */
    closeLabel: string;
    className?: string;
}

const FOCUSABLE =
    'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])';

function focusableWithin(node: HTMLElement): HTMLElement[] {
    // The selector already excludes disabled controls and negative tab indexes;
    // no layout check is added because a fixed-position dialog has no offsetParent.
    return Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE));
}

/**
 * A modal dialog rendered in a portal on `document.body`.
 *
 * Focus moves into the dialog when it opens, Tab and Shift+Tab stay inside it,
 * Escape closes it, and the previously focused element gets focus back when the
 * dialog unmounts. The caller owns the open state.
 */
export function Modal({
    open,
    onClose,
    title,
    description,
    children,
    footer,
    size = 'md',
    closeLabel,
    className,
}: ModalProps) {
    const titleId = useId();
    const descriptionId = useId();
    const dialogRef = useRef<HTMLDivElement>(null);
    const backdropRef = useRef<HTMLDivElement>(null);

    useEffect(() => {
        if (!open) {
            return;
        }

        const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        const node = dialogRef.current;
        if (node) {
            const focusable = focusableWithin(node);
            (focusable[0] ?? node).focus();
        }

        // The portal is the last child of `body`, so every other child is
        // background content. Marking those elements inert removes them from
        // the accessibility tree and the tab order while the dialog is open,
        // which is what `aria-modal` promises. The previous state is restored
        // on close, so a caller's own inert regions stay untouched.
        const backdrop = backdropRef.current;
        const background = Array.from(document.body.children).filter(
            (element) => element !== backdrop,
        );
        const previouslyInert = background.map((element) => element.hasAttribute('inert'));
        for (const element of background) {
            element.setAttribute('inert', '');
        }

        return () => {
            background.forEach((element, index) => {
                if (!previouslyInert[index]) {
                    element.removeAttribute('inert');
                }
            });
            // Focus returns only after the background is interactive again.
            previous?.focus();
        };
    }, [open]);

    if (!open || typeof document === 'undefined') {
        return null;
    }

    function handleKeyDown(event: KeyboardEvent<HTMLDivElement>) {
        if (event.key === 'Escape') {
            event.stopPropagation();
            onClose();
            return;
        }

        if (event.key !== 'Tab') {
            return;
        }

        const node = dialogRef.current;
        if (!node) {
            return;
        }
        const focusable = focusableWithin(node);
        if (focusable.length === 0) {
            event.preventDefault();
            return;
        }

        const first = focusable[0];
        const last = focusable[focusable.length - 1];
        if (event.shiftKey && document.activeElement === first) {
            event.preventDefault();
            last?.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
            event.preventDefault();
            first?.focus();
        }
    }

    return createPortal(
        <div
            ref={backdropRef}
            className="au-modal-backdrop"
            onMouseDown={(event) => {
                if (event.target === event.currentTarget) {
                    onClose();
                }
            }}
        >
            <div
                ref={dialogRef}
                role="dialog"
                aria-modal="true"
                aria-labelledby={titleId}
                aria-describedby={description ? descriptionId : undefined}
                tabIndex={-1}
                className={cn('au-modal', `au-modal--${size}`, className)}
                onKeyDown={handleKeyDown}
            >
                <div className="au-modal__header">
                    <div>
                        <h2 className="au-modal__title" id={titleId}>
                            {title}
                        </h2>
                        {description ? (
                            <p className="au-modal__description" id={descriptionId}>
                                {description}
                            </p>
                        ) : null}
                    </div>
                    <Button
                        variant="ghost"
                        size="sm"
                        aria-label={closeLabel}
                        title={closeLabel}
                        icon={<IconClose size={16} />}
                        onClick={onClose}
                    />
                </div>
                {children ? <div className="au-modal__body">{children}</div> : null}
                {footer ? <div className="au-modal__footer">{footer}</div> : null}
            </div>
        </div>,
        document.body,
    );
}
