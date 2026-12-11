/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: TrendChart.tsx
 * Author: Ahmet Kiremitci
 * Description: Responsive line and area trend chart with interactive tooltip
 */

import {
    Area,
    AreaChart,
    CartesianGrid,
    Line,
    LineChart,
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
import { chartSeriesColor, fillTemplate, formatChartValue } from './tokens';
import type { ChartPoint, ChartSeries } from './types';
import { useReducedMotion } from './useReducedMotion';

/** Reserved data key carrying the axis label of each point. */
const POINT_KEY = 'name';

/** Plot heights below this many points keep their dots visible. */
const DOT_POINT_LIMIT = 8;

/** Props of {@link TrendChart}. */
export interface TrendChartProps {
    /** Series to draw, in palette order. */
    series: readonly ChartSeries[];
    /** Data rows; each row contributes one x-axis category. */
    points: readonly ChartPoint[];
    /** `line` draws strokes, `area` adds a translucent fill below them. */
    variant?: 'line' | 'area';
    /** Stacks the areas on top of each other; ignored for lines. */
    stacked?: boolean;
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

/**
 * The workhorse trend chart of the dashboard and the command centre.
 *
 * Data arrives through props only - the component never reads telemetry - and
 * every state the data can be in has an explicit rendering: loading keeps the
 * plot footprint, an empty set explains itself, an all-zero set draws a dashed
 * baseline instead of a degenerate axis, and a single point keeps its dot plus
 * a note. The x axis keeps the first and last category at every width so the
 * labels never disappear on a narrow window.
 */
export function TrendChart({
    series,
    points,
    variant = 'line',
    stacked = false,
    height = 260,
    loading = false,
    ariaLabel,
    legend = true,
    className,
}: TrendChartProps) {
    const { t, locale } = useI18n();
    const reduced = useReducedMotion();
    const rootClass = cn('au-chart', 'au-chart--trend', className);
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
            points.length === 1 ? t('charts.summaryTrendSingle') : t('charts.summaryTrend'),
            {
                series: series.map((entry) => entry.label).join(', '),
                points: points.length,
            },
        );
    const single = points.length === 1;
    const data = points.map((point) => ({ ...point.values, [POINT_KEY]: point.label }));
    const showDots = single || points.length <= DOT_POINT_LIMIT;
    const animation = !reduced;

    const plot =
        variant === 'area' ? (
            <AreaChart data={data} margin={{ top: 8, right: 12, bottom: 4, left: 4 }} {...chartSurface(summary)}>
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
                {series.map((entry, index) => {
                    const color = chartSeriesColor(index);
                    return (
                        <Area
                            key={entry.id}
                            dataKey={entry.id}
                            name={entry.label}
                            type="linear"
                            stroke={color}
                            strokeWidth={2}
                            fill={color}
                            fillOpacity={0.16}
                            stackId={stacked ? 'stack' : undefined}
                            dot={showDots ? { r: 3 } : false}
                            isAnimationActive={animation}
                        />
                    );
                })}
            </AreaChart>
        ) : (
            <LineChart data={data} margin={{ top: 8, right: 12, bottom: 4, left: 4 }} {...chartSurface(summary)}>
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
                {series.map((entry, index) => {
                    const color = chartSeriesColor(index);
                    return (
                        <Line
                            key={entry.id}
                            dataKey={entry.id}
                            name={entry.label}
                            type="linear"
                            stroke={color}
                            strokeWidth={2}
                            dot={showDots ? { r: 3 } : false}
                            isAnimationActive={animation}
                        />
                    );
                })}
            </LineChart>
        );

    return (
        <div className={rootClass} data-reduced-motion={motionFlag}>
            {legend ? (
                <ChartLegend
                    entries={series.map((entry) => ({ id: entry.id, label: entry.label }))}
                />
            ) : null}
            <div className="au-chart__plot" style={{ height }}>
                <ResponsiveContainer width="100%" height="100%">
                    {plot}
                </ResponsiveContainer>
            </div>
            {single ? <ChartNote text={t('charts.singlePoint')} /> : null}
        </div>
    );
}
