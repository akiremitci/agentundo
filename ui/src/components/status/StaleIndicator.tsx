/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StaleIndicator.tsx
 * Author: Ahmet Kiremitci
 * Description: Marker for data older than a caller-supplied freshness threshold
 */

import type { ReactNode } from 'react';

import { useI18n } from '../../i18n';
import { cn } from '../../lib/cn';
import { StatusPill } from './StatusPill';
import { stalenessOf, type ObservedAt } from './relativeTime';

import './status.css';

/** How a fresh observation is rendered. */
export type FreshRendering = 'hidden' | 'marker';

/** Props of {@link StaleIndicator}. */
export interface StaleIndicatorProps {
    /** Observation timestamp; missing, empty or invalid renders as unknown. */
    observedAt?: ObservedAt;
    /** Age above which the data counts as stale, in milliseconds. */
    thresholdMs: number;
    /**
     * `hidden` (default) renders nothing while the data is fresh; `marker`
     * adds a subtle in-threshold marker so the caller can show that freshness
     * was actually checked.
     */
    fresh?: FreshRendering;
    /** Overrides the translated stale wording. */
    label?: ReactNode;
    /** Injected clock in epoch milliseconds; primarily a test seam. */
    now?: number;
    className?: string;
}

/**
 * Marks observations that outlived their threshold.
 *
 * The component answers in three states: `stale` warns, `fresh` either stays
 * silent or shows a restrained marker, and `unknown` — no timestamp, no
 * usable threshold — says so instead of quietly implying the data is fresh.
 */
export function StaleIndicator({
    observedAt,
    thresholdMs,
    fresh = 'hidden',
    label,
    now,
    className,
}: StaleIndicatorProps) {
    const { t } = useI18n();
    const state = stalenessOf(observedAt, thresholdMs, now ?? Date.now());

    if (state === 'fresh') {
        if (fresh === 'hidden') {
            return null;
        }
        return (
            <StatusPill
                variant="neutral"
                size="sm"
                showIcon={false}
                label={t('status.fresh')}
                data-state="fresh"
                className={cn('au-stale', 'au-stale--fresh', className)}
            />
        );
    }

    if (state === 'stale') {
        return (
            <StatusPill
                variant="warning"
                size="sm"
                label={label ?? t('status.stale')}
                data-state="stale"
                className={cn('au-stale', 'au-stale--stale', className)}
            />
        );
    }

    return (
        <StatusPill
            variant="unknown"
            size="sm"
            label={t('status.unknown')}
            data-state="unknown"
            className={cn('au-stale', 'au-stale--unknown', className)}
        />
    );
}
