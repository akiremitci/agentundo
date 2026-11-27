/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: liveModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure helpers for the Live Monitoring command center
 */

import type { TranslationKey } from '../i18n';
import type {
    LiveAgentDto,
    LiveEventDto,
    LiveEventsRequestDto,
    LiveFilterDto,
    LiveSnapshotRequestDto,
    LiveWindowKey,
} from '../ipc/types';

/** Selectable time windows, in display order. */
export const LIVE_WINDOWS: readonly { key: LiveWindowKey; labelKey: TranslationKey }[] = [
    { key: '5m', labelKey: 'live.window5m' },
    { key: '15m', labelKey: 'live.window15m' },
    { key: '30m', labelKey: 'live.window30m' },
    { key: '1h', labelKey: 'live.window1h' },
    { key: 'today', labelKey: 'live.windowToday' },
    { key: 'session', labelKey: 'live.windowSession' },
];

/** Milliseconds in one minute. */
const MINUTE = 60_000;

/** Hard bound of the in-memory event buffer in the window. */
export const LIVE_EVENT_LIMIT = 300;

/** A resolved time window with its series resolution. */
export interface LiveRange {
    fromMs: number;
    toMs: number;
    bucketMs: number;
}

/**
 * Resolves a window key against a clock and, for the session window, the start
 * of the observed session.
 *
 * The session window falls back to the last hour when no session start is
 * known, so the screen never asks for an unbounded range. Buckets are chosen so
 * a chart has at most about sixty points.
 */
export function liveWindowRange(
    key: LiveWindowKey,
    now: number,
    sessionStart: number | null = null,
): LiveRange {
    const toMs = now;
    switch (key) {
        case '5m':
            return { fromMs: toMs - 5 * MINUTE, toMs, bucketMs: 10_000 };
        case '15m':
            return { fromMs: toMs - 15 * MINUTE, toMs, bucketMs: 30_000 };
        case '30m':
            return { fromMs: toMs - 30 * MINUTE, toMs, bucketMs: MINUTE };
        case '1h':
            return { fromMs: toMs - 60 * MINUTE, toMs, bucketMs: 2 * MINUTE };
        case 'today': {
            const start = new Date(now);
            start.setHours(0, 0, 0, 0);
            return { fromMs: start.getTime(), toMs, bucketMs: 30 * MINUTE };
        }
        case 'session': {
            const fromMs =
                sessionStart !== null && sessionStart < toMs ? sessionStart : toMs - 60 * MINUTE;
            return { fromMs, toMs, bucketMs: bucketFor(fromMs, toMs) };
        }
    }
}

/** Picks a bucket size that keeps a series under roughly sixty points. */
export function bucketFor(fromMs: number, toMs: number): number {
    const span = Math.max(1, toMs - fromMs);
    return Math.min(30 * MINUTE, Math.max(10_000, Math.ceil(span / 60 / 10_000) * 10_000));
}

/** Filters with nothing set. */
export const EMPTY_LIVE_FILTER: LiveFilterDto = {};

/** Trims a text filter, dropping blanks. */
function text(value: string | undefined): string | undefined {
    const trimmed = value?.trim();
    return trimmed === undefined || trimmed === '' ? undefined : trimmed;
}

/**
 * Turns raw filter inputs into a request filter.
 *
 * Blanks are dropped so an empty select means "no filter" instead of matching
 * nothing. The literal `unknown` is preserved: it selects records whose
 * identity was never reported and must never be treated as a wildcard.
 */
export function toLiveFilter(filter: LiveFilterDto): LiveFilterDto {
    return {
        tool: text(filter.tool),
        instance: filter.instance ?? undefined,
        agentId:
            typeof filter.agentId === 'number' && Number.isSafeInteger(filter.agentId)
                ? filter.agentId
                : undefined,
        agent: text(filter.agent),
        provider: text(filter.provider),
        model: text(filter.model),
        router: text(filter.router),
        session:
            typeof filter.session === 'number' && Number.isSafeInteger(filter.session)
                ? filter.session
                : undefined,
        task: text(filter.task),
    };
}

/** Builds the snapshot request for a window and the current filters. */
export function liveSnapshotRequest(
    projectId: number | null,
    range: LiveRange,
    filter: LiveFilterDto,
): LiveSnapshotRequestDto {
    return {
        projectId,
        fromMs: range.fromMs,
        toMs: range.toMs,
        bucketMs: range.bucketMs,
        activeWindowMs: 15 * MINUTE,
        filter: toLiveFilter(filter),
    };
}

/** Builds the event stream request for a window and the current filters. */
export function liveEventsRequest(
    projectId: number | null,
    range: LiveRange,
    filter: LiveFilterDto,
    eventTypes: readonly string[],
    limit: number = LIVE_EVENT_LIMIT,
): LiveEventsRequestDto {
    return {
        projectId,
        fromMs: range.fromMs,
        toMs: range.toMs,
        filter: toLiveFilter(filter),
        eventTypes,
        limit,
    };
}

/**
 * Merges incoming events into the bounded buffer.
 *
 * Deduplication is by `key`, so re-reading the same recorded fact or receiving
 * a repeated adapter push never duplicates a row. The result is newest first
 * and truncated, which keeps a long running window from growing without limit.
 */
export function mergeLiveEvents(
    existing: readonly LiveEventDto[],
    incoming: readonly LiveEventDto[],
    limit: number = LIVE_EVENT_LIMIT,
): LiveEventDto[] {
    const byKey = new Map<string, LiveEventDto>();
    for (const event of existing) {
        byKey.set(event.key, event);
    }
    for (const event of incoming) {
        const current = byKey.get(event.key);
        // A live push observed later than a recorded fact wins, so the row can
        // show the finer observation time without changing the identity.
        if (current === undefined || event.observedAt >= current.observedAt) {
            byKey.set(event.key, event);
        }
    }
    return [...byKey.values()]
        .sort((left, right) => right.at - left.at || right.id - left.id)
        .slice(0, Math.max(0, limit));
}

/** Returns whether one event matches the identity filter. */
export function eventMatchesFilter(
    event: LiveEventDto,
    filter: LiveFilterDto,
): boolean {
    const matches = (value: string | null, wanted: string | undefined): boolean => {
        if (wanted === undefined) {
            return true;
        }
        return wanted === 'unknown' ? value === null : value === wanted;
    };
    return (
        matches(event.tool, text(filter.tool)) &&
        matches(event.agent, text(filter.agent)) &&
        matches(event.provider, text(filter.provider)) &&
        matches(event.model, text(filter.model)) &&
        matches(event.router, text(filter.router)) &&
        (filter.agentId === undefined || event.agentId === filter.agentId) &&
        (filter.session === undefined || event.sessionId === filter.session)
    );
}

/** A recovery scope a live row can hand over to. */
export interface LiveRecoveryTarget {
    readonly kind:
        | 'changeSet'
        | 'executionSegment'
        | 'agent'
        | 'agentId'
        | 'session'
        | 'tool'
        | 'model';
    readonly value: string;
}

/**
 * Chooses the most precise recovery scope an event supports.
 *
 * A change set is exact; a segment and an agent narrow the plan; a session is
 * the widest useful fallback. The hand-over only preselects a scope — the
 * Recovery screen still requires a fresh preview and an explicit apply.
 */
export function eventRecoveryTarget(event: LiveEventDto): LiveRecoveryTarget | null {
    if (event.changeSetId !== null && event.changeSetId > 0) {
        return { kind: 'changeSet', value: String(event.changeSetId) };
    }
    if (event.segmentId !== null && event.segmentId > 0) {
        return { kind: 'executionSegment', value: String(event.segmentId) };
    }
    if (event.agentId !== null && event.agentId > 0) {
        return { kind: 'agentId', value: String(event.agentId) };
    }
    if (event.sessionId !== null && event.sessionId > 0) {
        return { kind: 'session', value: String(event.sessionId) };
    }
    if (event.tool !== null) {
        return { kind: 'tool', value: event.tool };
    }
    return null;
}

/** Builds a Recovery route for an event or agent card. */
export function liveRecoveryRoute(
    projectId: number,
    target: LiveRecoveryTarget | null,
): string | null {
    if (target === null || target.value.trim() === '') {
        return null;
    }
    const params = new URLSearchParams({ project: String(projectId) });
    params.set('scope', target.kind);
    params.set('value', target.value);
    return `/recovery?${params.toString()}`;
}

/** One node of the agent relationship graph. */
export interface LiveAgentNode {
    /** Latest segment shown on the card. */
    readonly agent: LiveAgentDto;
    /** Sub-agents reported below this agent. */
    readonly children: readonly LiveAgentNode[];
}

/** One tool group of the graph. */
export interface LiveToolGroup {
    readonly tool: string;
    readonly label: string;
    readonly roots: readonly LiveAgentNode[];
    readonly activeCount: number;
    readonly agentCount: number;
}

/** Display name of an agent card. */
export function agentDisplayName(agent: LiveAgentDto): string {
    return agent.agentName?.trim() || 'Unknown agent';
}

/** Key used to deduplicate one agent across its execution segments. */
function agentKey(agent: LiveAgentDto): string {
    if (agent.agentId !== null) {
        return `id:${agent.agentId}`;
    }
    return `name:${agent.tool ?? 'unknown'}:${agent.instance ?? ''}:${agent.agentName ?? ''}`;
}

/**
 * Builds the tool → parent agent → sub-agent graph from real segment records.
 *
 * When one agent has several segments, the newest one is shown, so a model
 * switch updates the card without creating a second agent. A parent link is
 * used only when the parent is present in the same tool group; otherwise the
 * agent becomes a root instead of being attached to a guessed identity.
 */
export function buildAgentGraph(agents: readonly LiveAgentDto[]): LiveToolGroup[] {
    const latest = new Map<string, LiveAgentDto>();
    for (const agent of agents) {
        const key = agentKey(agent);
        const current = latest.get(key);
        if (
            current === undefined ||
            agent.startedAt > current.startedAt ||
            (agent.startedAt === current.startedAt && agent.segmentId > current.segmentId)
        ) {
            latest.set(key, agent);
        }
    }

    const groups = new Map<string, LiveAgentDto[]>();
    for (const agent of latest.values()) {
        const tool = agent.tool ?? 'unknown';
        groups.set(tool, [...(groups.get(tool) ?? []), agent]);
    }

    const result: LiveToolGroup[] = [];
    for (const [tool, members] of groups) {
        const byId = new Map<number, LiveAgentDto>();
        for (const agent of members) {
            if (agent.agentId !== null) {
                byId.set(agent.agentId, agent);
            }
        }
        const children = new Map<string, LiveAgentDto[]>();
        const roots: LiveAgentDto[] = [];
        for (const agent of members) {
            const parent =
                agent.parentAgentId !== null ? byId.get(agent.parentAgentId) : undefined;
            if (parent === undefined || parent === agent) {
                roots.push(agent);
            } else {
                const key = agentKey(parent);
                children.set(key, [...(children.get(key) ?? []), agent]);
            }
        }

        const build = (agent: LiveAgentDto, seen: Set<string>): LiveAgentNode => {
            const key = agentKey(agent);
            // A cycle cannot be produced by the repository, but a defensive
            // guard keeps a malformed input from recursing forever.
            if (seen.has(key)) {
                return { agent, children: [] };
            }
            seen.add(key);
            const below = [...(children.get(key) ?? [])]
                .sort((left, right) => agentDisplayName(left).localeCompare(agentDisplayName(right)))
                .map((child) => build(child, new Set(seen)));
            return { agent, children: below };
        };

        result.push({
            tool,
            label: members[0]?.toolDisplay?.trim() || (tool === 'unknown' ? 'Unknown tool' : tool),
            roots: roots
                .sort((left, right) => {
                    const leftMain = left.parentAgentId === null ? 0 : 1;
                    const rightMain = right.parentAgentId === null ? 0 : 1;
                    return leftMain - rightMain || agentDisplayName(left).localeCompare(agentDisplayName(right));
                })
                .map((agent) => build(agent, new Set())),
            activeCount: members.filter((agent) => agent.active).length,
            agentCount: members.length,
        });
    }
    return result.sort((left, right) => {
        if (left.activeCount !== right.activeCount) {
            return right.activeCount - left.activeCount;
        }
        return left.label.localeCompare(right.label);
    });
}

/** Metrics a chart can plot. */
export type LiveChartMetric =
    | 'changeSets'
    | 'changedFiles'
    | 'insertions'
    | 'deletions'
    | 'operations'
    | 'tokens';

/** Reads one metric from a series bucket. */
export function bucketValue(
    bucket: {
        changeSets: number;
        changedFiles: number;
        insertions: number;
        deletions: number;
        operations: number;
        tokensInput: number;
        tokensOutput: number;
    },
    metric: LiveChartMetric,
): number {
    switch (metric) {
        case 'changeSets':
            return bucket.changeSets;
        case 'changedFiles':
            return bucket.changedFiles;
        case 'insertions':
            return bucket.insertions;
        case 'deletions':
            return bucket.deletions;
        case 'operations':
            return bucket.operations;
        case 'tokens':
            return bucket.tokensInput + bucket.tokensOutput;
    }
}

/** Formats a counter compactly without inventing precision. */
export function compactNumber(value: number): string {
    if (!Number.isFinite(value)) {
        return '0';
    }
    return new Intl.NumberFormat(undefined, {
        notation: 'compact',
        maximumFractionDigits: 1,
    }).format(value);
}

/** Formats a duration in milliseconds as a short human string. */
export function formatDuration(ms: number): string {
    if (!Number.isFinite(ms) || ms <= 0) {
        return '0s';
    }
    const seconds = Math.floor(ms / 1000);
    if (seconds < 60) {
        return `${seconds}s`;
    }
    const minutes = Math.floor(seconds / 60);
    if (minutes < 60) {
        return `${minutes}m ${seconds % 60}s`;
    }
    const hours = Math.floor(minutes / 60);
    return `${hours}h ${minutes % 60}m`;
}
