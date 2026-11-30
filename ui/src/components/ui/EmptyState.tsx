/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: EmptyState.tsx
 * Author: Ahmet Kiremitci
 * Description: Explained empty state with icon, text and a next action
 */

import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** Props of {@link EmptyState}. */
export interface EmptyStateProps {
    /** Glyph that hints at the kind of content that will appear. */
    icon?: ReactNode;
    /** Short statement of what is missing. */
    title: ReactNode;
    /** Why the area is empty and what to do next. */
    description?: ReactNode;
    /** The action that fills the area, usually a primary button. */
    action?: ReactNode;
    /** Tighter spacing for empty states inside a card. */
    compact?: boolean;
    className?: string;
}

/**
 * Explains an empty region instead of leaving a blank panel.
 *
 * An empty state always states the reason and, when the user can act, offers
 * exactly one next step.
 */
export function EmptyState({
    icon,
    title,
    description,
    action,
    compact = false,
    className,
}: EmptyStateProps) {
    return (
        <div className={cn('au-empty', compact && 'au-empty--compact', className)}>
            {icon ? (
                <span className="au-empty__icon" aria-hidden="true">
                    {icon}
                </span>
            ) : null}
            <p className="au-empty__title">{title}</p>
            {description ? <p className="au-empty__description">{description}</p> : null}
            {action ? <div className="au-empty__action">{action}</div> : null}
        </div>
    );
}
