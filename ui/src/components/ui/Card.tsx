/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Card.tsx
 * Author: Ahmet Kiremitci
 * Description: Surface container with optional header, actions and footer slots
 */

import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** Props of {@link Card}. */
export interface CardProps {
    /** Small caption above the title. */
    eyebrow?: ReactNode;
    /** Card heading; rendered as a level-2 heading. */
    title?: ReactNode;
    /** Replaces the default heading markup when a custom header is needed. */
    header?: ReactNode;
    /** Controls aligned to the right of the header. */
    actions?: ReactNode;
    /** Content pinned below the body, separated by a divider. */
    footer?: ReactNode;
    /** Surface depth. `raised` lifts the card, `sunken` recesses it. */
    variant?: 'default' | 'raised' | 'sunken';
    /** Body padding. Use `none` when the body is a full-bleed table or list. */
    padding?: 'none' | 'sm' | 'md';
    /** Element used for the container. */
    as?: 'section' | 'article' | 'div';
    className?: string;
    children?: ReactNode;
}

/**
 * The standard content surface.
 *
 * Cards are the only element allowed to draw a border and a shadow at the same
 * time; nested cards should use `variant="sunken"` to stay visually quiet.
 */
export function Card({
    eyebrow,
    title,
    header,
    actions,
    footer,
    variant = 'default',
    padding = 'md',
    as = 'section',
    className,
    children,
}: CardProps) {
    const Tag = as;
    const hasHeader = Boolean(header ?? title ?? actions);

    return (
        <Tag className={cn('au-card', `au-card--${variant}`, `au-card--pad-${padding}`, className)}>
            {hasHeader ? (
                <div className="au-card__header">
                    <div className="au-card__heading">
                        {eyebrow ? <p className="au-card__eyebrow">{eyebrow}</p> : null}
                        {header ?? (title ? <h2 className="au-card__title">{title}</h2> : null)}
                    </div>
                    {actions ? <div className="au-card__actions">{actions}</div> : null}
                </div>
            ) : null}
            <div className="au-card__body">{children}</div>
            {footer ? <div className="au-card__footer">{footer}</div> : null}
        </Tag>
    );
}

/**
 * Alias of {@link Card} for full-page panels.
 *
 * Kept as a separate name because screens speak of "panels" for large regions
 * and of "cards" for tiles, even though both share one implementation.
 */
export function Panel(props: CardProps) {
    return <Card {...props} variant={props.variant ?? 'raised'} />;
}
