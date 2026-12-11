/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: HealthBar.tsx
 * Author: Ahmet Kiremitci
 * Description: Aggregate health bar with an explicit not-measurable state
 */

import { useI18n } from '../../i18n';
import { cn } from '../../lib/cn';
import { StatusPill } from './StatusPill';

import './status.css';

/** Colour meaning of a measured health value. */
export type HealthTone = 'success' | 'warning' | 'danger' | 'neutral';

/** Props of {@link HealthBar}. */
export interface HealthBarProps {
    /**
     * Measured ratio in the range 0..1. Values outside the range are clamped.
     * `null`, `undefined` or a non-finite value means "not measurable" and
     * renders as unknown instead of an empty (zero) bar.
     */
    value?: number | null;
    /** Short metric name; also the accessible name of the meter. */
    label?: string;
    /** Renders the percentage next to the label. Defaults to `true`. */
    showValue?: boolean;
    /** Overrides the tone derived from the value's thresholds. */
    tone?: HealthTone;
    className?: string;
}

/** Ratio above which the metric reads healthy, and above it warns. */
const HEALTHY_THRESHOLD = 0.75;
const WARNING_THRESHOLD = 0.4;

/**
 * Aggregate health indicator.
 *
 * A health bar is only honest when the measurement exists: a missing value
 * renders a dashed, empty track labelled `Unknown` with no aria value, so no
 * assistive technology can mistake missing evidence for a score of zero.
 */
export function HealthBar({
    value,
    label,
    showValue = true,
    tone,
    className,
}: HealthBarProps) {
    const { t, locale } = useI18n();
    const metricLabel = label ?? t('status.health');
    const measured = typeof value === 'number' && Number.isFinite(value);

    if (!measured) {
        return (
            <div
                className={cn('au-health', 'au-health--unknown', className)}
                data-state="unknown"
            >
                <div className="au-health__head">
                    <span className="au-health__label">{metricLabel}</span>
                    <StatusPill variant="unknown" size="sm" showIcon={false} label={t('status.unknown')} />
                </div>
                <div
                    className="au-health__track au-health__track--unknown"
                    role="img"
                    aria-label={`${metricLabel}: ${t('status.unknown')}`}
                />
            </div>
        );
    }

    const ratio = Math.min(1, Math.max(0, value));
    const percent = Math.round(ratio * 100);
    const formatted = new Intl.NumberFormat(locale, {
        style: 'percent',
        maximumFractionDigits: 0,
    }).format(ratio);
    const resolvedTone = tone ?? deriveTone(ratio);

    return (
        <div className={cn('au-health', `au-health--${resolvedTone}`, className)}>
            <div className="au-health__head">
                <span className="au-health__label">{metricLabel}</span>
                {showValue ? <span className="au-health__value">{formatted}</span> : null}
            </div>
            <div
                className="au-health__track"
                role="meter"
                aria-label={metricLabel}
                aria-valuenow={percent}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuetext={formatted}
            >
                <div className="au-health__fill" style={{ width: `${percent}%` }} />
            </div>
        </div>
    );
}

function deriveTone(ratio: number): HealthTone {
    if (ratio >= HEALTHY_THRESHOLD) {
        return 'success';
    }
    if (ratio >= WARNING_THRESHOLD) {
        return 'warning';
    }
    return 'danger';
}
