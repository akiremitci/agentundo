/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Button.tsx
 * Author: Ahmet Kiremitci
 * Description: Shared button with variants, sizes, icon slots and a loading state
 */

import type { ButtonHTMLAttributes, ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { IconSpinner } from '../icons';

/** Visual weight of a button. */
export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger';

/** Compact or standard control height. */
export type ButtonSize = 'sm' | 'md';

/** Props of {@link Button}. */
export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
    /** Visual weight. Defaults to `secondary`, which is safe next to a primary action. */
    variant?: ButtonVariant;
    /** Control height. Defaults to `md`. */
    size?: ButtonSize;
    /** Shows a spinner, disables the button and marks it busy without dropping its label. */
    loading?: boolean;
    /** Glyph rendered before the label. */
    icon?: ReactNode;
    /** Glyph rendered after the label. */
    iconAfter?: ReactNode;
    /** Stretches the button to the full width of its container. */
    fullWidth?: boolean;
}

/**
 * The single button used across the application.
 *
 * Only one `primary` button should appear in a view: orange is rationed (see
 * `styles/tokens.css`), so a second primary action would dilute the hierarchy.
 */
export function Button({
    variant = 'secondary',
    size = 'md',
    loading = false,
    icon,
    iconAfter,
    fullWidth = false,
    className,
    children,
    disabled,
    type = 'button',
    ...rest
}: ButtonProps) {
    const iconOnly = children === undefined || children === null || children === false;

    return (
        <button
            {...rest}
            type={type}
            disabled={disabled === true || loading}
            aria-busy={loading || undefined}
            className={cn(
                'au-btn',
                `au-btn--${variant}`,
                `au-btn--${size}`,
                iconOnly && 'au-btn--icon',
                fullWidth && 'au-btn--block',
                loading && 'au-btn--loading',
                className,
            )}
        >
            {loading ? (
                <span className="au-btn__spinner" aria-hidden="true">
                    <IconSpinner size={size === 'sm' ? 14 : 16} />
                </span>
            ) : icon ? (
                <span className="au-btn__icon" aria-hidden="true">
                    {icon}
                </span>
            ) : null}
            {children ? <span className="au-btn__label">{children}</span> : null}
            {iconAfter ? (
                <span className="au-btn__icon" aria-hidden="true">
                    {iconAfter}
                </span>
            ) : null}
        </button>
    );
}
