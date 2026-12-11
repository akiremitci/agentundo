/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Badge.tsx
 * Author: Ahmet Kiremitci
 * Description: Small status badge and pill built on one shared tone scale
 */

import type { HTMLAttributes, ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** Semantic colour of a badge or pill. */
export type BadgeTone = 'neutral' | 'accent' | 'success' | 'warning' | 'danger' | 'info';

/** Props of {@link Badge}. */
export interface BadgeProps extends HTMLAttributes<HTMLSpanElement> {
    /** Semantic colour. Defaults to `neutral`. */
    tone?: BadgeTone;
    /** Tinted (`subtle`, default) or fully filled (`solid`). */
    variant?: 'subtle' | 'solid';
    /** Text size. */
    size?: 'sm' | 'md';
    /** Optional glyph before the label. */
    icon?: ReactNode;
}

/**
 * Compact status label.
 *
 * Badges carry short, factual states such as "Applied" or "Conflict"; they are
 * never used for decoration, and colour is always paired with the text.
 */
export function Badge({
    tone = 'neutral',
    variant = 'subtle',
    size = 'sm',
    icon,
    className,
    children,
    ...rest
}: BadgeProps) {
    return (
        <span
            className={cn(
                'au-badge',
                `au-badge--${tone}`,
                `au-badge--${variant}`,
                `au-badge--${size}`,
                className,
            )}
            {...rest}
        >
            {icon ? (
                <span className="au-badge__icon" aria-hidden="true">
                    {icon}
                </span>
            ) : null}
            {children}
        </span>
    );
}

/** Props of {@link Pill}. */
export interface PillProps extends Omit<BadgeProps, 'variant'> {
    /** Renders a leading status dot, useful for live or health states. */
    dot?: boolean;
}

/** Fully rounded badge for counters and inline metadata. */
export function Pill({ dot = false, className, children, ...rest }: PillProps) {
    return (
        <Badge {...rest} className={cn('au-badge--pill', className)}>
            {dot ? <span className="au-badge__dot" aria-hidden="true" /> : null}
            {children}
        </Badge>
    );
}
