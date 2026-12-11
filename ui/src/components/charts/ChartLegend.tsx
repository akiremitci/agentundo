/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ChartLegend.tsx
 * Author: Ahmet Kiremitci
 * Description: Accessible series legend with patterned token swatches
 */

import type { ReactNode } from 'react';

import { useI18n } from '../../i18n';
import { cn } from '../../lib/cn';
import { chartSeriesColor, chartSeriesSlot } from './tokens';

/** One legend row. */
export interface ChartLegendEntry {
    /** Stable identifier used as the React key. */
    id: string;
    /** Series or slice name. */
    label: ReactNode;
    /** Optional right-hand detail, for example a value and a share. */
    detail?: ReactNode;
}

/** Props of {@link ChartLegend}. */
export interface ChartLegendProps {
    /** Entries in palette order; the index decides colour and texture. */
    entries: readonly ChartLegendEntry[];
    className?: string;
}

/**
 * Series legend rendered as a real list.
 *
 * Every swatch pairs its token colour with a texture from the same palette
 * slot, and the label is always present as text, so the legend stays readable
 * without colour vision. The list carries its own accessible name because a
 * dashboard can hold several of them.
 */
export function ChartLegend({ entries, className }: ChartLegendProps) {
    const { t } = useI18n();

    return (
        <ul className={cn('au-chart-legend', className)} aria-label={t('charts.legendLabel')}>
            {entries.map((entry, index) => (
                <li key={entry.id} className="au-chart-legend__item">
                    <span
                        className="au-chart-legend__swatch"
                        data-series={chartSeriesSlot(index)}
                        style={{ backgroundColor: chartSeriesColor(index) }}
                        aria-hidden="true"
                    />
                    <span className="au-chart-legend__label">{entry.label}</span>
                    {entry.detail !== undefined ? (
                        <span className="au-chart-legend__detail">{entry.detail}</span>
                    ) : null}
                </li>
            ))}
        </ul>
    );
}
