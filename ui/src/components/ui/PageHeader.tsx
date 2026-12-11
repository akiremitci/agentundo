/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: PageHeader.tsx
 * Author: Ahmet Kiremitci
 * Description: Consistent page title block with eyebrow, description and actions
 */

import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** Props of {@link PageHeader}. */
export interface PageHeaderProps {
    /** Small context label above the title, for example the navigation group. */
    eyebrow?: ReactNode;
    /** Page title, rendered as the single level-1 heading of the screen. */
    title: ReactNode;
    /** One or two sentences explaining what the screen shows. */
    description?: ReactNode;
    /** Primary and secondary actions aligned to the right. */
    actions?: ReactNode;
    /** Id applied to the heading so the screen section can reference it. */
    id?: string;
    className?: string;
}

/**
 * The heading block every screen starts with.
 *
 * Using one component keeps the ten screens aligned: same spacing, same title
 * size, same action placement.
 */
export function PageHeader({
    eyebrow,
    title,
    description,
    actions,
    id,
    className,
}: PageHeaderProps) {
    return (
        <header className={cn('au-page-header', className)}>
            <div className="au-page-header__main">
                {eyebrow ? <p className="au-page-header__eyebrow">{eyebrow}</p> : null}
                <h1 className="au-page-header__title" id={id}>
                    {title}
                </h1>
                {description ? (
                    <p className="au-page-header__description">{description}</p>
                ) : null}
            </div>
            {actions ? <div className="au-page-header__actions">{actions}</div> : null}
        </header>
    );
}
