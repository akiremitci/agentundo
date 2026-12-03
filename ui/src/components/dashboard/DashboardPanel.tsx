/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: DashboardPanel.tsx
 * Author: Ahmet Kiremitci
 * Description: Named dashboard panel that keeps the Card surface and its heading linked
 */

import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Card } from '../ui';

/** Props of {@link DashboardPanel}. */
export interface DashboardPanelProps {
    /** Id of the heading; the panel announces itself with this title. */
    id: string;
    /** Panel heading, rendered as a level-2 heading. */
    title: ReactNode;
    /** Supporting line under the heading. */
    hint?: ReactNode;
    /** Controls aligned to the right of the heading. */
    actions?: ReactNode;
    /** Extra class for grid placement. */
    className?: string;
    children: ReactNode;
}

/**
 * One named region of the dashboard.
 *
 * The shared `Card` renders a `div` here because the surrounding `section`
 * carries the accessible name: a screen reader can jump straight to
 * "Recovery readiness" or "Recent activity", while the card keeps the product
 * surface. Screen styles never re-implement the card chrome.
 */
export function DashboardPanel({
    id,
    title,
    hint,
    actions,
    className,
    children,
}: DashboardPanelProps) {
    return (
        <section className={cn('dashboard-panel', className)} aria-labelledby={id}>
            <Card
                as="div"
                className="dashboard-panel__surface"
                header={
                    <div className="dashboard-panel__heading">
                        <h2 className="dashboard-panel__title" id={id}>
                            {title}
                        </h2>
                        {hint ? <p className="dashboard-panel__hint">{hint}</p> : null}
                    </div>
                }
                actions={actions}
            >
                {children}
            </Card>
        </section>
    );
}
