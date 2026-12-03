/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: DashboardMetric.tsx
 * Author: Ahmet Kiremitci
 * Description: Hero metric tile with an optional sparkline and a stable loading shape
 */

import type { ReactNode } from 'react';

import { Sparkline, type SparklineTone } from '../charts';
import { Skeleton, Stat } from '../ui';

/** Sparkline configuration of a metric tile. */
export interface DashboardMetricSparkline {
    /** Values in chronological order. */
    readonly values: readonly number[];
    /** Accessible name of the sparkline. */
    readonly label: string;
    /** Line colour family, matched to the metric's message. */
    readonly tone?: SparklineTone;
}

/** Props of {@link DashboardMetric}. */
export interface DashboardMetricProps {
    /** What the number measures. */
    label: ReactNode;
    /** The metric itself. */
    value: ReactNode;
    /** Unit, identity or timestamp of the value. */
    secondary?: ReactNode;
    /** Decorative glyph of the tile. */
    icon?: ReactNode;
    /** Trend glyph drawn under the value. */
    sparkline?: DashboardMetricSparkline;
    /** Replaces the value with a placeholder of the same footprint. */
    loading?: boolean;
}

/**
 * One figure of the dashboard hero row.
 *
 * The tile is a `Stat` on a card surface: the value keeps its line height while
 * the data loads, so the row never jumps, and the optional sparkline repeats the
 * same recorded numbers the trend chart draws. A tile without data shows the
 * placeholder, never a zero it cannot prove.
 */
export function DashboardMetric({
    label,
    value,
    secondary,
    icon,
    sparkline,
    loading = false,
}: DashboardMetricProps) {
    return (
        <div className="dashboard-metric">
            <Stat
                label={label}
                icon={icon}
                value={
                    loading ? (
                        <Skeleton variant="rect" width="4.5rem" height="1.35rem" />
                    ) : (
                        value
                    )
                }
                secondary={
                    loading ? (
                        <Skeleton variant="text" width="70%" />
                    ) : (
                        secondary
                    )
                }
            />
            {!loading && sparkline !== undefined && sparkline.values.length > 0 ? (
                <Sparkline
                    className="dashboard-metric__sparkline"
                    values={sparkline.values}
                    label={sparkline.label}
                    tone={sparkline.tone ?? 'accent'}
                    height={32}
                />
            ) : null}
        </div>
    );
}
