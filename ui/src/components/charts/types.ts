/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: types.ts
 * Author: Ahmet Kiremitci
 * Description: Shared data shapes accepted by the chart components
 */

/**
 * A named series rendered by a chart.
 *
 * The `id` doubles as the value key inside {@link ChartPoint.values} and as the
 * recharts data key, so it must not be the reserved word `name`.
 */
export interface ChartSeries {
    /** Stable identifier used as the data key and as the React key. */
    id: string;
    /** Human readable series name shown in the legend and the tooltip. */
    label: string;
}

/** One category, period or bucket carrying a value per series. */
export interface ChartPoint {
    /** Axis tick label rendered for the point. */
    label: string;
    /** Value per series id; a missing id is read as zero. */
    values: Record<string, number>;
}

/** One slice of a breakdown (donut) chart. */
export interface ChartBreakdownSlice {
    /** Stable identifier used as the React key. */
    id: string;
    /** Slice label shown in the legend and the tooltip. */
    label: string;
    /** Share of the whole; negative values are treated as zero. */
    value: number;
}
