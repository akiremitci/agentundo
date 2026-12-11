/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StatusDot.tsx
 * Author: Ahmet Kiremitci
 * Description: Coloured state dot with a text label for health and connection states
 */

import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** State colour of the dot. */
export type StatusTone = 'neutral' | 'accent' | 'success' | 'warning' | 'danger' | 'info';

/** Props of {@link StatusDot}. */
export interface StatusDotProps {
    /** State colour; the label always carries the same information as text. */
    tone?: StatusTone;
    /** State name, for example "Connected". */
    label: ReactNode;
    /** Adds a slow pulse for a live state; disabled by reduced motion. */
    pulse?: boolean;
    className?: string;
}

/** A dot plus its label. Never colour alone: the text states the same thing. */
export function StatusDot({ tone = 'neutral', label, pulse = false, className }: StatusDotProps) {
    return (
        <span className={cn('au-status', className)}>
            <span
                className={cn(
                    'au-status__dot',
                    `au-status__dot--${tone}`,
                    pulse && 'au-status__dot--pulse',
                )}
                aria-hidden="true"
            />
            <span className="au-status__label">{label}</span>
        </span>
    );
}
