/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Stat.tsx
 * Author: Ahmet Kiremitci
 * Description: Dashboard metric tile with label, value and secondary line
 */

import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** Props of {@link Stat}. */
export interface StatProps {
    /** What the number measures. */
    label: ReactNode;
    /** The metric itself. */
    value: ReactNode;
    /** Optional change indicator shown next to the value. */
    delta?: {
        value: ReactNode;
        tone?: 'neutral' | 'accent' | 'success' | 'danger';
    };
    /** Secondary line below the value, for example a timestamp or a unit. */
    secondary?: ReactNode;
    /** Optional glyph shown in a quiet square beside the value. */
    icon?: ReactNode;
    className?: string;
}

/** A single metric tile. Compose several of them in a grid on overview screens. */
export function Stat({ label, value, delta, secondary, icon, className }: StatProps) {
    return (
        <div className={cn('au-stat', className)}>
            {icon ? (
                <span className="au-stat__icon" aria-hidden="true">
                    {icon}
                </span>
            ) : null}
            <div className="au-stat__body">
                <p className="au-stat__label">{label}</p>
                <p className="au-stat__value">
                    {value}
                    {delta ? (
                        <span
                            className={cn(
                                'au-stat__delta',
                                `au-stat__delta--${delta.tone ?? 'neutral'}`,
                            )}
                        >
                            {delta.value}
                        </span>
                    ) : null}
                </p>
                {secondary ? <p className="au-stat__secondary">{secondary}</p> : null}
            </div>
        </div>
    );
}
