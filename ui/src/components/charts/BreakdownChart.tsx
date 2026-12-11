/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: BreakdownChart.tsx
 * Author: Ahmet Kiremitci
 * Description: Responsive donut breakdown with labelled shares and centre total
 */

import { Cell, Pie, PieChart, ResponsiveContainer, Tooltip } from 'recharts';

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
import {
    chartSeriesColor,
    fillTemplate,
    formatChartShare,
    formatChartValue,
} from './tokens';
import type { ChartBreakdownSlice } from './types';
import { useReducedMotion } from './useReducedMotion';

/** Props of {@link BreakdownChart}. */
export interface BreakdownChartProps {
    /** Slices to draw; each slice keeps its label in the legend. */
    slices: readonly ChartBreakdownSlice[];
    /** Reserved plot height in pixels; the width is always fluid. */
    height?: number;
    /** Renders the loading placeholder instead of the plot. */
    loading?: boolean;
    /** Replaces the generated accessible summary. */
    ariaLabel?: string;
    /** Renders the share legend below the ring. */
    legend?: boolean;
    className?: string;
}

/**
 * Donut that answers "what is this made of?".
 *
 * The ring carries a centre total, and the legend repeats every slice with its
 * absolute value and its share, so the breakdown never relies on hue alone.
 * Slices with a zero total, a missing dataset or a lone category all get an
 * explicit state instead of an empty ring.
 */
export function BreakdownChart({
    slices,
    height = 240,
    loading = false,
    ariaLabel,
    legend = true,
    className,
}: BreakdownChartProps) {
    const { t, locale } = useI18n();
    const reduced = useReducedMotion();
    const rootClass = cn('au-chart', 'au-breakdown', className);
    const motionFlag = reduced ? 'true' : 'false';

    if (loading) {
        return (
            <div className={rootClass} data-reduced-motion={motionFlag}>
                <ChartLoadingState height={height} />
            </div>
        );
    }

    if (slices.length === 0) {
        return (
            <div className={rootClass} data-reduced-motion={motionFlag}>
                <ChartEmptyState height={height} />
            </div>
        );
    }

    // Negative shares would draw a reversed arc; the ring only shows real parts.
    const data = slices.map((slice) => ({
        id: slice.id,
        name: slice.label,
        value: Math.max(0, slice.value),
    }));
    const total = data.reduce((sum, slice) => sum + slice.value, 0);

    if (total === 0) {
        return (
            <div className={rootClass} data-reduced-motion={motionFlag}>
                <ChartZeroState height={height} />
            </div>
        );
    }

    const summary =
        ariaLabel ??
        fillTemplate(
            data.length === 1 ? t('charts.summaryBreakdownSingle') : t('charts.summaryBreakdown'),
            {
                count: data.length,
                total: formatChartValue(total, locale),
            },
        );
    const single = data.length === 1;
    const animation = !reduced;

    return (
        <div className={rootClass} data-reduced-motion={motionFlag}>
            <div className="au-breakdown__figure" style={{ height }}>
                <div className="au-chart__plot au-breakdown__plot">
                    <ResponsiveContainer width="100%" height="100%">
                        <PieChart {...chartSurface(summary)}>
                            <Pie
                                data={data}
                                dataKey="value"
                                nameKey="name"
                                innerRadius="62%"
                                outerRadius="88%"
                                paddingAngle={2}
                                stroke="var(--au-surface)"
                                strokeWidth={2}
                                rootTabIndex={-1}
                                isAnimationActive={animation}
                            >
                                {data.map((slice, index) => (
                                    <Cell key={slice.id} fill={chartSeriesColor(index)} />
                                ))}
                            </Pie>
                            <Tooltip content={<ChartTooltip />} isAnimationActive={animation} />
                        </PieChart>
                    </ResponsiveContainer>
                </div>
                <div className="au-breakdown__center" aria-hidden="true">
                    <span className="au-breakdown__total">
                        {formatChartValue(total, locale)}
                    </span>
                    <span className="au-breakdown__caption">{t('charts.total')}</span>
                </div>
            </div>
            {legend ? (
                <ChartLegend
                    entries={data.map((slice) => ({
                        id: slice.id,
                        label: slice.name,
                        detail: (
                            <>
                                <span>{formatChartValue(slice.value, locale)}</span>
                                <span>{formatChartShare(slice.value, total, locale)}</span>
                            </>
                        ),
                    }))}
                />
            ) : null}
            {single ? <ChartNote text={t('charts.singleSlice')} /> : null}
        </div>
    );
}
