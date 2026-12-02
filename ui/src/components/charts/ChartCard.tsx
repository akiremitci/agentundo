/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ChartCard.tsx
 * Author: Ahmet Kiremitci
 * Description: Titled surface that frames a plot with legend, actions and notes
 */

import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Card } from '../ui';

/** Props of {@link ChartCard}. */
export interface ChartCardProps {
    /** Card heading, rendered as a level-2 heading. */
    title?: ReactNode;
    /** Supporting line under the heading. */
    subtitle?: ReactNode;
    /** Controls aligned to the right of the heading. */
    actions?: ReactNode;
    /** Legend or meta row rendered above the plot. */
    legend?: ReactNode;
    /** Line pinned below the plot, for example a freshness note. */
    footer?: ReactNode;
    className?: string;
    /** The plot itself; states such as loading live inside the chart. */
    children: ReactNode;
}

/**
 * The frame every dashboard chart sits in.
 *
 * The card owns only chrome - heading, subtitle, action slot, legend slot and
 * a footer - while the plot keeps its own loading and empty behaviour, so a
 * chart works both inside a card and standalone. The wrapper keeps `min-width:
 * 0` so a chart inside a dense grid can never force the page to scroll
 * sideways.
 */
export function ChartCard({
    title,
    subtitle,
    actions,
    legend,
    footer,
    className,
    children,
}: ChartCardProps) {
    const heading =
        title !== undefined || subtitle !== undefined ? (
            <div className="au-chart-card__heading">
                {title !== undefined ? (
                    <h2 className="au-chart-card__title">{title}</h2>
                ) : null}
                {subtitle !== undefined ? (
                    <p className="au-chart-card__subtitle">{subtitle}</p>
                ) : null}
            </div>
        ) : undefined;

    return (
        <Card
            className={cn('au-chart-card', className)}
            header={heading}
            actions={actions}
            padding="sm"
        >
            {legend !== undefined ? (
                <div className="au-chart-card__legend">{legend}</div>
            ) : null}
            {children}
            {footer !== undefined ? (
                <div className="au-chart-card__footer">{footer}</div>
            ) : null}
        </Card>
    );
}
