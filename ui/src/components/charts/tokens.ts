/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: tokens.ts
 * Author: Ahmet Kiremitci
 * Description: Token-backed series palette and locale-aware chart formatting
 */

import type { Locale } from '../../i18n';

/**
 * Series colours are references to the design tokens, never literal values.
 *
 * The ramp follows the token policy in `tokens.css`: the rationed accent orange
 * carries the primary (usually single) series, the muted feedback solids carry
 * the comparison series, and the neutral ramp closes the list. Because the
 * references are resolved by the browser at paint time, both themes work
 * without a re-render.
 */
export const CHART_SERIES_COLORS = [
    'var(--au-accent)',
    'var(--au-info-solid)',
    'var(--au-success-solid)',
    'var(--au-warning-solid)',
    'var(--au-danger-solid)',
    'var(--au-text-subtle)',
] as const;

/** Wraps any index into the palette range. */
function paletteSlot(index: number): number {
    const size = CHART_SERIES_COLORS.length;
    return ((index % size) + size) % size;
}

/** Colour token reference for the series at `index`, cycling when exhausted. */
export function chartSeriesColor(index: number): string {
    return CHART_SERIES_COLORS[paletteSlot(index)] ?? 'currentColor';
}

/**
 * Texture slot (0-5) for the series at `index`.
 *
 * Slot 0 stays solid; every other slot maps to a CSS pattern of the same
 * index, so colour is never the only way to tell two series apart.
 */
export function chartSeriesSlot(index: number): number {
    return paletteSlot(index);
}

/** Formats a chart value for axes, legends and tooltips. */
export function formatChartValue(value: number, locale: Locale): string {
    return new Intl.NumberFormat(locale, {
        notation: Math.abs(value) >= 10_000 ? 'compact' : 'standard',
        maximumFractionDigits: 1,
    }).format(value);
}

/** Formats a slice share of `total` as a whole-number percentage. */
export function formatChartShare(value: number, total: number, locale: Locale): string {
    const ratio = total > 0 ? value / total : 0;
    return new Intl.NumberFormat(locale, {
        style: 'percent',
        maximumFractionDigits: 0,
    }).format(ratio);
}

/**
 * Replaces `{name}` placeholders in a translated template.
 *
 * The i18n layer returns plain strings, so the small amount of interpolation
 * the charts need happens here instead of in every component.
 */
export function fillTemplate(
    template: string,
    values: Readonly<Record<string, string | number>>,
): string {
    return Object.entries(values).reduce(
        (text, [key, value]) => text.split(`{${key}}`).join(String(value)),
        template,
    );
}
