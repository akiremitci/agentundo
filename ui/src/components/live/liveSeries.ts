/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: liveSeries.ts
 * Author: Ahmet Kiremitci
 * Description: Pure mappings from live snapshot records to chart points and event activity
 */

import type { Locale } from '../../i18n';
import type {
    LiveAgentDto,
    LiveBucketDto,
    LiveDistributionDto,
    LiveEventDto,
} from '../../ipc/types';
import { bucketValue } from '../../pages/liveModel';
import type { ChartBreakdownSlice, ChartPoint } from '../charts';

/** Metric a distribution donut can plot. */
export type DistributionMetric = 'changeSets' | 'changedFiles' | 'tokens';

/** Default number of distribution rows a donut keeps before grouping the tail. */
export const DISTRIBUTION_LIMIT = 8;

/** Distribution ready for the breakdown chart, with its truncation state. */
export interface DistributionSlices {
    /** Slices in descending value order. */
    readonly slices: readonly ChartBreakdownSlice[];
    /** Number of rows the snapshot reported. */
    readonly total: number;
    /** Number of rows the donut keeps. */
    readonly shown: number;
    /** Number of rows left out, still counted in the total. */
    readonly hidden: number;
}

/** Reads the plotted value of one distribution row. */
function distributionValue(row: LiveDistributionDto, metric: DistributionMetric): number {
    return metric === 'tokens' ? row.tokensInput + row.tokensOutput : row[metric];
}

/**
 * Turns snapshot buckets into chart points for every plot of the screen.
 *
 * One point carries every metric, so the same array feeds the file, line,
 * operation and token charts without re-reading the snapshot. Labels are clock
 * times of the bucket start, formatted for the active locale.
 */
export function liveSeriesPoints(
    series: readonly LiveBucketDto[],
    locale: Locale,
): ChartPoint[] {
    return series.map((bucket) => ({
        label: new Date(bucket.startMs).toLocaleTimeString(locale, {
            hour: '2-digit',
            minute: '2-digit',
        }),
        values: {
            changeSets: bucketValue(bucket, 'changeSets'),
            changedFiles: bucketValue(bucket, 'changedFiles'),
            insertions: bucketValue(bucket, 'insertions'),
            deletions: bucketValue(bucket, 'deletions'),
            operations: bucketValue(bucket, 'operations'),
            tokens: bucketValue(bucket, 'tokens'),
        },
    }));
}

/**
 * Builds the donut slices of one distribution.
 *
 * Rows keep their recorded labels and values; a long tail is cut at the limit
 * and reported as `hidden`, so the caller can state exactly what the ring is
 * not showing instead of silently dropping rows.
 */
export function distributionSlices(
    rows: readonly LiveDistributionDto[],
    metric: DistributionMetric,
    limit: number = DISTRIBUTION_LIMIT,
): DistributionSlices {
    const ordered = rows
        .map((row) => ({
            id: row.key,
            label: row.label,
            value: distributionValue(row, metric),
        }))
        .sort((left, right) => right.value - left.value || left.label.localeCompare(right.label));

    const shown = ordered.slice(0, Math.max(0, limit));
    return {
        slices: shown,
        total: ordered.length,
        shown: shown.length,
        hidden: Math.max(0, ordered.length - shown.length),
    };
}

/** Key that identifies one agent across its execution segments. */
export function networkAgentKey(agent: LiveAgentDto): string {
    return agent.agentId !== null ? `agent:${agent.agentId}` : `segment:${agent.segmentId}`;
}

/** Whether one recorded event belongs to one agent card. */
function eventBelongsTo(agent: LiveAgentDto, event: LiveEventDto): boolean {
    if (event.agentId !== null && agent.agentId !== null) {
        return event.agentId === agent.agentId;
    }
    if (event.agentId !== null) {
        // The event names an agent identifier the card could not report; a name
        // match would be a guess, so it is treated as a different agent.
        return false;
    }
    if (event.segmentId !== null && event.segmentId === agent.segmentId) {
        return true;
    }
    if (event.agent === null || agent.agentName === null) {
        return false;
    }
    const sameTool = event.tool === null || agent.tool === null || event.tool === agent.tool;
    return sameTool && event.agent === agent.agentName;
}

/**
 * Counts the events that reached each agent card in the current window.
 *
 * Only recorded events are counted, so an idle agent stays quiet: the network
 * animates an edge exactly when this window holds traffic for that agent, and
 * never on a timer of its own.
 */
export function eventActivityByAgent(
    agents: readonly LiveAgentDto[],
    events: readonly LiveEventDto[],
): Map<string, number> {
    const activity = new Map<string, number>();
    for (const event of events) {
        const agent = agents.find((candidate) => eventBelongsTo(candidate, event));
        if (agent === undefined) {
            continue;
        }
        const key = networkAgentKey(agent);
        activity.set(key, (activity.get(key) ?? 0) + 1);
    }
    return activity;
}
