/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ChartTooltip.tsx
 * Author: Ahmet Kiremitci
 * Description: Token-styled tooltip content shared by every interactive chart
 */

import { useI18n, type Locale } from '../../i18n';
import { cn } from '../../lib/cn';
import { formatChartValue } from './tokens';

/**
 * One row handed over by recharts.
 *
 * The payload entries are structurally wider than this shape (their `value`
 * can be an array and their `dataKey` a function), so the fields are read
 * loosely and rendered defensively.
 */
export interface ChartTooltipItem {
    /** Series or slice name. */
    name?: unknown;
    /** Raw value; rows without a value are dropped. */
    value?: unknown;
    /** Series colour reference used for the row swatch. */
    color?: string;
}

/** Props of {@link ChartTooltip}; recharts clones its element with these. */
export interface ChartTooltipProps {
    /** Whether the chart currently has an active point or slice. */
    active?: boolean;
    /** Axis label of the active point. */
    label?: string | number;
    /** Rows of the active point. */
    payload?: readonly ChartTooltipItem[];
    className?: string;
}

/** Renders a value with the active locale; only finite numbers are formatted. */
function renderValue(value: unknown, locale: Locale): string {
    if (typeof value === 'number' && Number.isFinite(value)) {
        return formatChartValue(value, locale);
    }
    return String(value);
}

/**
 * Floating read-out for the hovered or keyboard-focused chart position.
 *
 * The box is drawn entirely from design tokens (overlay surface, hairline
 * border, lifted shadow, monospaced figures) and recharts keeps it clamped
 * inside the chart, so it can never leave the viewport. Values are monospaced
 * so a changing digit never shifts the row.
 */
export function ChartTooltip({ active, label, payload, className }: ChartTooltipProps) {
    const { locale } = useI18n();

    const rows = (payload ?? []).filter(
        (item) => item.value !== null && item.value !== undefined && item.value !== '',
    );

    if (!active || rows.length === 0) {
        return null;
    }

    return (
        <div className={cn('au-chart-tooltip', className)}>
            {label !== undefined && label !== '' ? (
                <p className="au-chart-tooltip__label">{String(label)}</p>
            ) : null}
            <ul className="au-chart-tooltip__rows">
                {rows.map((item, index) => (
                    <li
                        key={`${String(item.name ?? index)}-${index}`}
                        className="au-chart-tooltip__row"
                    >
                        {item.color ? (
                            <span
                                className="au-chart-tooltip__swatch"
                                style={{ backgroundColor: item.color }}
                                aria-hidden="true"
                            />
                        ) : null}
                        <span className="au-chart-tooltip__name">{String(item.name ?? '')}</span>
                        <span className="au-chart-tooltip__value">
                            {renderValue(item.value, locale)}
                        </span>
                    </li>
                ))}
            </ul>
        </div>
    );
}
