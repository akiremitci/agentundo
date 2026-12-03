/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: activityTrendModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure daily buckets for the activity history trend chart
 */

import type { ActivityEntryDto } from '../../ipc/types';
import type { ChartPoint } from '../charts/types';

/** Series identifiers used by the activity trend. */
export const ACTIVITY_TREND_SERIES = {
    changeSets: 'changeSets',
    files: 'files',
} as const;

/** Formats a UTC calendar day as a stable sort key. */
function dayKey(date: Date): string {
    const year = String(date.getUTCFullYear()).padStart(4, '0');
    const month = String(date.getUTCMonth() + 1).padStart(2, '0');
    const day = String(date.getUTCDate()).padStart(2, '0');
    return `${year}-${month}-${day}`;
}

/**
 * Groups loaded change sets into calendar-day buckets.
 *
 * Both series are real counters of the loaded rows: one change set per entry
 * and the recorded file count of that entry. Entries with an unreadable
 * timestamp are skipped instead of being placed in a fabricated bucket. The
 * result is oldest-first so a line chart reads left to right in time order.
 */
export function activityTrendPoints(
    entries: readonly ActivityEntryDto[],
    locale: string,
): ChartPoint[] {
    const buckets = new Map<string, ChartPoint>();

    for (const entry of entries) {
        const time = Date.parse(entry.createdAt);
        if (!Number.isFinite(time)) {
            continue;
        }
        const date = new Date(time);
        const key = dayKey(date);
        const label = date.toLocaleDateString(locale, {
            month: 'short',
            day: 'numeric',
            timeZone: 'UTC',
        });
        let values: Record<string, number> = {
            [ACTIVITY_TREND_SERIES.changeSets]: 0,
            [ACTIVITY_TREND_SERIES.files]: 0,
        };
        const existing = buckets.get(key);
        if (existing === undefined) {
            buckets.set(key, { label, values });
        } else {
            values = existing.values;
        }
        values[ACTIVITY_TREND_SERIES.changeSets] =
            (values[ACTIVITY_TREND_SERIES.changeSets] ?? 0) + 1;
        values[ACTIVITY_TREND_SERIES.files] =
            (values[ACTIVITY_TREND_SERIES.files] ?? 0) + Math.max(0, entry.fileCount);
    }

    return [...buckets.entries()]
        .sort(([left], [right]) => left.localeCompare(right))
        .map(([, point]) => point);
}
