/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Toolbar.tsx
 * Author: Ahmet Kiremitci
 * Description: Compact filter and action row shared by list and table screens
 */

import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** Props of {@link Toolbar}. */
export interface ToolbarProps {
    /** Accessible name of the group, for example "Filters". */
    label?: string;
    /** Horizontal distribution of the children. */
    align?: 'start' | 'between' | 'end';
    /** Stacks the children on narrow viewports instead of wrapping them. */
    stackOnNarrow?: boolean;
    className?: string;
    children: ReactNode;
}

/** A single row of compact controls above a list, table or detail panel. */
export function Toolbar({
    label,
    align = 'start',
    stackOnNarrow = false,
    className,
    children,
}: ToolbarProps) {
    return (
        <div
            className={cn(
                'au-toolbar',
                `au-toolbar--${align}`,
                stackOnNarrow && 'au-toolbar--stack',
                className,
            )}
            role="group"
            aria-label={label}
        >
            {children}
        </div>
    );
}
