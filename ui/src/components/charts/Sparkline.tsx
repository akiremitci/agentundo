/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Sparkline.tsx
 * Author: Ahmet Kiremitci
 * Description: Compact trend glyph for stat tiles with a full a11y summary
 */

import { Line, LineChart, ResponsiveContainer, YAxis } from 'recharts';

import { useI18n } from '../../i18n';
import { cn } from '../../lib/cn';
import { chartSurface } from './a11y';
import { fillTemplate, formatChartValue } from './tokens';
import { useReducedMotion } from './useReducedMotion';

/** Accent the sparkline line is drawn in; every value is a colour token. */
const TONE_COLORS = {
    accent: 'var(--au-accent)',
    neutral: 'var(--au-text-subtle)',
    success: 'var(--au-success-solid)',
    danger: 'var(--au-danger-solid)',
} as const;

/** Tones a stat tile can borrow from its delta indicator. */
export type SparklineTone = keyof typeof TONE_COLORS;

/** Props of {@link Sparkline}. */
export interface SparklineProps {
    /** Values in chronological order; an empty array renders the placeholder. */
    values: readonly number[];
    /** Accessible name, usually the label of the stat tile it belongs to. */
    label: string;
    /** Line colour family, matched to the tile's message. */
    tone?: SparklineTone;
    /** Reserved height in pixels; the width is always fluid. */
    height?: number;
    className?: string;
}

/**
 * Miniature trend for stat tiles.
 *
 * The sparkline is decoration with a job: it is a `role="img"` surface whose
 * accessible name states the label and the range, so a screen reader user gets
 * exactly what a sighted user glances at. It carries no axes, no tooltip and
 * no keyboard layer, and it scales to its own data so a slowly changing metric
 * still shows movement.
 */
export function Sparkline({
    values,
    label,
    tone = 'accent',
    height = 44,
    className,
}: SparklineProps) {
    const { t, locale } = useI18n();
    const reduced = useReducedMotion();
    const rootClass = cn('au-sparkline', className);
    const motionFlag = reduced ? 'true' : 'false';

    if (values.length === 0) {
        return (
            <div className={rootClass} data-reduced-motion={motionFlag} style={{ height }}>
                <div
                    className="au-sparkline__plot au-sparkline__plot--empty"
                    role="img"
                    aria-label={t('charts.emptyTitle')}
                >
                    <span className="au-sparkline__baseline" aria-hidden="true" />
                </div>
            </div>
        );
    }

    const last = values[values.length - 1] ?? 0;
    const min = Math.min(...values);
    const max = Math.max(...values);
    const summary = fillTemplate(t('charts.summarySparkline'), {
        label,
        last: formatChartValue(last, locale),
        min: formatChartValue(min, locale),
        max: formatChartValue(max, locale),
    });
    const color = TONE_COLORS[tone] ?? TONE_COLORS.accent;
    const data = values.map((value, index) => ({ index, value }));

    return (
        <div className={rootClass} data-reduced-motion={motionFlag} style={{ height }}>
            <div className="au-sparkline__plot">
                <ResponsiveContainer width="100%" height="100%">
                    <LineChart
                        data={data}
                        margin={{ top: 6, right: 6, bottom: 6, left: 6 }}
                        accessibilityLayer={false}
                        {...chartSurface(summary)}
                    >
                        <YAxis hide domain={['dataMin', 'dataMax']} />
                        <Line
                            dataKey="value"
                            type="linear"
                            stroke={color}
                            strokeWidth={2}
                            dot={values.length <= 4 ? { r: 2 } : false}
                            isAnimationActive={!reduced}
                        />
                    </LineChart>
                </ResponsiveContainer>
            </div>
        </div>
    );
}
