/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: BarChart.tsx
 * Author: Ahmet Kiremitci
 * Description: Responsive grouped and stacked bar chart with textured series
 */

import { useId, type ReactNode } from 'react';
import {
    Bar,
    BarChart as SurfaceBarChart,
    CartesianGrid,
    ResponsiveContainer,
    Tooltip,
    XAxis,
    YAxis,
} from 'recharts';

import { useI18n } from '../../i18n';
import { cn } from '../../lib/cn';
import { chartSurface } from './a11y';
import { ChartLegend } from './ChartLegend';
import {
    ChartEmptyState,
    ChartLoadingState,
    ChartNote,
    ChartZeroState,
} from './ChartStates';
import { ChartTooltip } from './ChartTooltip';
import { chartSeriesColor, chartSeriesSlot, fillTemplate, formatChartValue } from './tokens';
import type { ChartPoint, ChartSeries } from './types';
import { useReducedMotion } from './useReducedMotion';

/** Reserved data key carrying the axis label of each category. */
const POINT_KEY = 'name';

/** Props of {@link BarChart}. */
export interface BarChartProps {
    /** Series to compare, in palette order. */
    series: readonly ChartSeries[];
    /** One row per category; each row contributes one group of bars. */
    points: readonly ChartPoint[];
    /** `grouped` places bars side by side, `stacked` piles them up. */
    layout?: 'grouped' | 'stacked';
    /** Reserved plot height in pixels; the width is always fluid. */
    height?: number;
    /** Renders the loading placeholder instead of the plot. */
    loading?: boolean;
    /** Replaces the generated accessible summary. */
    ariaLabel?: string;
    /** Renders the series legend above the plot. */
    legend?: boolean;
    className?: string;
}

/** Geometry of one texture cell, sized so it reads at bar width. */
function patternSize(slot: number): { width: number; height: number } {
    switch (slot) {
        case 2:
            return { width: 6, height: 6 };
        case 4:
            return { width: 8, height: 6 };
        case 5:
            return { width: 6, height: 8 };
        default:
            return { width: 8, height: 8 };
    }
}

/** The mark drawn inside a texture cell; the base colour fills the cell first. */
function patternMark(slot: number): ReactNode {
    switch (slot) {
        case 1:
            return (
                <path
                    d="M-2 2 L2 -2 M0 8 L8 0 M6 10 L10 6"
                    stroke="var(--au-surface)"
                    strokeOpacity={0.45}
                    strokeWidth={2}
                />
            );
        case 2:
            return (
                <circle cx={3} cy={3} r={1.4} fill="var(--au-surface)" fillOpacity={0.5} />
            );
        case 3:
            return (
                <path
                    d="M-2 2 L2 -2 M0 8 L8 0 M6 10 L10 6 M-2 -2 L2 2 M0 0 L8 8 M6 6 L10 10"
                    stroke="var(--au-surface)"
                    strokeOpacity={0.4}
                    strokeWidth={1.5}
                />
            );
        case 4:
            return (
                <path
                    d="M0 3 L8 3"
                    stroke="var(--au-surface)"
                    strokeOpacity={0.45}
                    strokeWidth={2}
                />
            );
        case 5:
            return (
                <path
                    d="M3 0 L3 8"
                    stroke="var(--au-surface)"
                    strokeOpacity={0.45}
                    strokeWidth={2}
                />
            );
        default:
            return null;
    }
}

/**
 * Builds the SVG `<defs>` that turn solid fills into textured fills.
 *
 * Textures exist so a comparison never depends on colour alone: each series
 * keeps its token colour but also carries a geometry of its own, and the
 * legend swatch repeats the same slot in CSS.
 */
function ChartPatternDefs({
    prefix,
    colors,
}: {
    prefix: string;
    colors: readonly { slot: number; color: string }[];
}) {
    const unique = colors.filter(
        (entry, index) =>
            entry.slot > 0 &&
            colors.findIndex((other) => other.slot === entry.slot && other.color === entry.color) ===
                index,
    );

    if (unique.length === 0) {
        return null;
    }

    return (
        <defs>
            {unique.map(({ slot, color }) => {
                const size = patternSize(slot);
                return (
                    <pattern
                        key={slot}
                        id={`${prefix}-${slot}`}
                        width={size.width}
                        height={size.height}
                        patternUnits="userSpaceOnUse"
                    >
                        <rect width={size.width} height={size.height} fill={color} />
                        {patternMark(slot)}
                    </pattern>
                );
            })}
        </defs>
    );
}

/**
 * Category comparison chart, grouped by default and stackable on request.
 *
 * The component accepts data only through props and renders each state of that
 * data explicitly: loading keeps the footprint, an empty set explains itself,
 * an all-zero set falls back to a dashed baseline, and a single category keeps
 * its bar plus a note. Every multi-series chart textures its bars so the
 * comparison survives greyscale printing and colour vision deficiency.
 */
export function BarChart({
    series,
    points,
    layout = 'grouped',
    height = 260,
    loading = false,
    ariaLabel,
    legend = true,
    className,
}: BarChartProps) {
    const { t, locale } = useI18n();
    const reduced = useReducedMotion();
    const uid = useId().replace(/[^a-zA-Z0-9]/g, '');
    const patternPrefix = `au-bar-${uid}`;
    const rootClass = cn('au-chart', 'au-chart--bar', className);
    const motionFlag = reduced ? 'true' : 'false';

    if (loading) {
        return (
            <div className={rootClass} data-reduced-motion={motionFlag}>
                <ChartLoadingState height={height} />
            </div>
        );
    }

    if (points.length === 0 || series.length === 0) {
        return (
            <div className={rootClass} data-reduced-motion={motionFlag}>
                <ChartEmptyState height={height} />
            </div>
        );
    }

    const allZero = points.every((point) =>
        series.every((entry) => (point.values[entry.id] ?? 0) === 0),
    );

    if (allZero) {
        return (
            <div className={rootClass} data-reduced-motion={motionFlag}>
                <ChartZeroState height={height} />
            </div>
        );
    }

    const summary =
        ariaLabel ??
        fillTemplate(
            points.length === 1 ? t('charts.summaryBarSingle') : t('charts.summaryBar'),
            {
                series: series.map((entry) => entry.label).join(', '),
                points: points.length,
            },
        );
    const single = points.length === 1;
    const data = points.map((point) => ({ ...point.values, [POINT_KEY]: point.label }));
    const animation = !reduced;
    const stacked = layout === 'stacked';
    const palette = series.map((_, index) => ({
        slot: chartSeriesSlot(index),
        color: chartSeriesColor(index),
    }));

    return (
        <div className={rootClass} data-reduced-motion={motionFlag}>
            {legend ? (
                <ChartLegend
                    entries={series.map((entry) => ({ id: entry.id, label: entry.label }))}
                />
            ) : null}
            <div className="au-chart__plot" style={{ height }}>
                <ResponsiveContainer width="100%" height="100%">
                    <SurfaceBarChart
                        data={data}
                        margin={{ top: 8, right: 12, bottom: 4, left: 4 }}
                        {...chartSurface(summary)}
                    >
                        <CartesianGrid vertical={false} />
                        <XAxis
                            dataKey={POINT_KEY}
                            interval="preserveStartEnd"
                            minTickGap={24}
                            tickMargin={8}
                        />
                        <YAxis
                            width={52}
                            axisLine={false}
                            tickLine={false}
                            tickFormatter={(value: number) => formatChartValue(value, locale)}
                        />
                        <Tooltip content={<ChartTooltip />} isAnimationActive={animation} />
                        <ChartPatternDefs prefix={patternPrefix} colors={palette} />
                        {series.map((entry, index) => {
                            const { slot, color } = palette[index] ?? {
                                slot: 0,
                                color: chartSeriesColor(index),
                            };
                            return (
                                <Bar
                                    key={entry.id}
                                    dataKey={entry.id}
                                    name={entry.label}
                                    fill={slot > 0 ? `url(#${patternPrefix}-${slot})` : color}
                                    stackId={stacked ? 'stack' : undefined}
                                    radius={stacked ? undefined : [3, 3, 0, 0]}
                                    isAnimationActive={animation}
                                />
                            );
                        })}
                    </SurfaceBarChart>
                </ResponsiveContainer>
            </div>
            {single ? <ChartNote text={t('charts.singlePoint')} /> : null}
        </div>
    );
}
