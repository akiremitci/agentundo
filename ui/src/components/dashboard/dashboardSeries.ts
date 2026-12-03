/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: dashboardSeries.ts
 * Author: Ahmet Kiremitci
 * Description: Pure aggregation of recorded change sets into dashboard chart series
 */

import type { Locale, TranslationKey } from '../../i18n';
import type { ActivityEntryDto } from '../../ipc/types';
import type { ChartBreakdownSlice, ChartPoint } from '../charts';

/** Milliseconds in one hour, used by the hourly bucket size. */
const HOUR_MS = 3_600_000;

/** Milliseconds in one day, used by the daily bucket size. */
const DAY_MS = 86_400_000;

/** A window shorter than this renders hourly buckets instead of daily ones. */
const HOURLY_WINDOW_MS = 2 * DAY_MS;

/** Above this many buckets the trend skips empty periods instead of drawing them. */
const MAX_SEEDED_BUCKETS = 60;

/** Granularity of the activity trend. */
export type ActivityBucketUnit = 'hour' | 'day';

/** Aggregated activity of the dashboard window, ready for the chart kit. */
export interface ActivitySeries {
    /** Bucket size the window resolved to. */
    readonly unit: ActivityBucketUnit;
    /** One chart point per period, oldest first. */
    readonly points: readonly ChartPoint[];
    /** Recorded operations per period, oldest first; feeds the stat sparkline. */
    readonly operations: readonly number[];
    /** Number of recorded operations the window holds. */
    readonly operationTotal: number;
    /** Number of file changes the window holds. */
    readonly fileTotal: number;
}

/** Parses the recorded timestamp of a change set, rejecting unusable values. */
function timestampOf(value: string): number | null {
    const parsed = Date.parse(value);
    return Number.isFinite(parsed) ? parsed : null;
}

/** Start of the bucket that contains `at`, in local time. */
function bucketStart(at: number, unit: ActivityBucketUnit): number {
    const date = new Date(at);
    if (unit === 'hour') {
        date.setMinutes(0, 0, 0);
    } else {
        date.setHours(0, 0, 0, 0);
    }
    return date.getTime();
}

/** Axis label of one bucket, formatted for the active locale. */
function bucketLabel(start: number, unit: ActivityBucketUnit, locale: Locale): string {
    const date = new Date(start);
    return unit === 'hour'
        ? date.toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' })
        : date.toLocaleDateString(locale, { month: 'short', day: 'numeric' });
}

/** Number of file changes one entry recorded, regardless of their kind. */
function fileCountOf(entry: ActivityEntryDto): number {
    return entry.createdCount + entry.modifiedCount + entry.deletedCount;
}

/**
 * Aggregates the loaded change sets into a per-period series.
 *
 * The dashboard never invents telemetry: every point is a count of recorded
 * change sets and of the files they recorded. Buckets are seeded so an idle
 * period inside the window is drawn as a real zero instead of being skipped,
 * but only while the window stays small enough for the axis to read.
 */
export function activitySeries(
    entries: readonly ActivityEntryDto[],
    locale: Locale,
): ActivitySeries {
    const rows = entries
        .map((entry) => ({ at: timestampOf(entry.createdAt), files: fileCountOf(entry) }))
        .filter((row): row is { at: number; files: number } => row.at !== null);

    if (rows.length === 0) {
        return { unit: 'hour', points: [], operations: [], operationTotal: 0, fileTotal: 0 };
    }

    let earliest = Number.POSITIVE_INFINITY;
    let latest = Number.NEGATIVE_INFINITY;
    for (const row of rows) {
        earliest = Math.min(earliest, row.at);
        latest = Math.max(latest, row.at);
    }

    const unit: ActivityBucketUnit =
        latest - earliest < HOURLY_WINDOW_MS ? 'hour' : 'day';
    const buckets = new Map<number, { operations: number; files: number }>();

    const span = latest - earliest;
    const bucketSize = unit === 'hour' ? HOUR_MS : DAY_MS;
    if (span / bucketSize <= MAX_SEEDED_BUCKETS) {
        const cursor = new Date(bucketStart(earliest, unit));
        while (cursor.getTime() <= bucketStart(latest, unit)) {
            buckets.set(cursor.getTime(), { operations: 0, files: 0 });
            if (unit === 'hour') {
                cursor.setHours(cursor.getHours() + 1);
            } else {
                cursor.setDate(cursor.getDate() + 1);
            }
        }
    }

    for (const row of rows) {
        const start = bucketStart(row.at, unit);
        const bucket = buckets.get(start) ?? { operations: 0, files: 0 };
        buckets.set(start, {
            operations: bucket.operations + 1,
            files: bucket.files + row.files,
        });
    }

    const ordered = [...buckets.entries()].sort(([left], [right]) => left - right);
    const points: ChartPoint[] = ordered.map(([start, bucket]) => ({
        label: bucketLabel(start, unit, locale),
        values: { operations: bucket.operations, files: bucket.files },
    }));

    return {
        unit,
        points,
        operations: ordered.map(([, bucket]) => bucket.operations),
        operationTotal: rows.length,
        fileTotal: rows.reduce((sum, row) => sum + row.files, 0),
    };
}

/**
 * Splits the loaded change sets into created, modified and deleted files.
 *
 * The three kinds are always returned so the legend keeps a stable order; a
 * window without any file change renders the chart's explicit zero state.
 */
export function fileCompositionSlices(
    entries: readonly ActivityEntryDto[],
    t: (key: TranslationKey) => string,
): ChartBreakdownSlice[] {
    let created = 0;
    let modified = 0;
    let deleted = 0;
    for (const entry of entries) {
        created += entry.createdCount;
        modified += entry.modifiedCount;
        deleted += entry.deletedCount;
    }

    return [
        { id: 'created', label: t('dashboard.fileCreated'), value: created },
        { id: 'modified', label: t('dashboard.fileModified'), value: modified },
        { id: 'deleted', label: t('dashboard.fileDeleted'), value: deleted },
    ];
}
