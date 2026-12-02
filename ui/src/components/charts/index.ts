/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: index.ts
 * Author: Ahmet Kiremitci
 * Description: Single import surface for the shared chart components
 */

import './charts.css';

export { ChartCard } from './ChartCard';
export type { ChartCardProps } from './ChartCard';

export { ChartLegend } from './ChartLegend';
export type { ChartLegendEntry, ChartLegendProps } from './ChartLegend';

export { ChartTooltip } from './ChartTooltip';
export type { ChartTooltipItem, ChartTooltipProps } from './ChartTooltip';

export { ChartEmptyState, ChartLoadingState, ChartNote, ChartZeroState } from './ChartStates';
export type { ChartStateProps } from './ChartStates';

export { TrendChart } from './TrendChart';
export type { TrendChartProps } from './TrendChart';

export { BarChart } from './BarChart';
export type { BarChartProps } from './BarChart';

export { BreakdownChart } from './BreakdownChart';
export type { BreakdownChartProps } from './BreakdownChart';

export { Sparkline } from './Sparkline';
export type { SparklineProps, SparklineTone } from './Sparkline';

export { chartSurface } from './a11y';
export type { ChartSurfaceAttributes } from './a11y';

export {
    CHART_SERIES_COLORS,
    chartSeriesColor,
    chartSeriesSlot,
    fillTemplate,
    formatChartShare,
    formatChartValue,
} from './tokens';

export { useReducedMotion } from './useReducedMotion';

export type { ChartBreakdownSlice, ChartPoint, ChartSeries } from './types';
