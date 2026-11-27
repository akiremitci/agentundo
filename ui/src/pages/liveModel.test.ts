/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: liveModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Unit tests for the pure live monitoring helpers
 */

import { describe, expect, it } from 'vitest';

import type { LiveAgentDto, LiveEventDto } from '../ipc/types';
import {
    bucketFor,
    bucketValue,
    buildAgentGraph,
    compactNumber,
    eventMatchesFilter,
    eventRecoveryTarget,
    formatDuration,
    LIVE_EVENT_LIMIT,
    liveEventsRequest,
    liveRecoveryRoute,
    liveSnapshotRequest,
    liveWindowRange,
    mergeLiveEvents,
    toLiveFilter,
} from './liveModel';

const MINUTE = 60_000;

function agent(overrides: Partial<LiveAgentDto> = {}): LiveAgentDto {
    return {
        projectId: 1,
        tool: 'opencode',
        toolDisplay: 'OpenCode',
        instance: null,
        agentId: 10,
        agentName: 'Orchestrator',
        agentKind: 'orchestrator',
        parentAgentId: null,
        sessionId: 3,
        parentSessionId: null,
        taskRef: 'TASK-1',
        segmentId: 100,
        ordinal: 0,
        router: 'direct',
        provider: 'acme',
        model: 'deepseek',
        requestedModel: null,
        runState: 'working',
        state: 'working',
        startedAt: 1_000,
        endedAt: null,
        lastObservedAt: 2_000,
        sessionStartedAt: 500,
        durationMs: 1_000,
        changeSets: 1,
        changedFiles: 1,
        insertions: 2,
        deletions: 1,
        tokensInput: 10,
        tokensOutput: 5,
        active: true,
        ...overrides,
    };
}

function event(overrides: Partial<LiveEventDto> = {}): LiveEventDto {
    return {
        id: 1,
        key: 'file.changed:1:100',
        kind: 'file.changed',
        projectId: 1,
        tool: 'opencode',
        agent: 'Orchestrator',
        provider: 'acme',
        model: 'deepseek',
        router: 'direct',
        sessionId: 3,
        changeSetId: 77,
        agentId: 10,
        segmentId: 100,
        at: 1_000,
        observedAt: 2_000,
        severity: 'info',
        message: null,
        source: 'recorded',
        ...overrides,
    };
}

describe('liveWindowRange', () => {
    it('resolves every fixed window to a bounded range with a bucket', () => {
        const now = 1_700_000_000_000;
        for (const key of ['5m', '15m', '30m', '1h', 'today'] as const) {
            const range = liveWindowRange(key, now);
            expect(range.toMs).toBe(now);
            expect(range.fromMs).toBeLessThan(range.toMs);
            expect(range.bucketMs).toBeGreaterThan(0);
            expect((range.toMs - range.fromMs) / range.bucketMs).toBeLessThanOrEqual(120);
        }
    });

    it('uses the observed session start and falls back to one hour', () => {
        const now = 1_700_000_000_000;
        expect(liveWindowRange('session', now, now - 10 * MINUTE).fromMs).toBe(now - 10 * MINUTE);
        expect(liveWindowRange('session', now, null).fromMs).toBe(now - 60 * MINUTE);
    });

    it('keeps a bucket inside the supported bounds', () => {
        expect(bucketFor(0, 1_000)).toBe(10_000);
        expect(bucketFor(0, 30 * MINUTE)).toBe(30_000);
        expect(bucketFor(0, 10 * 60 * MINUTE)).toBe(10 * MINUTE);
    });
});

describe('live requests and filters', () => {
    it('drops blank filters but preserves unknown', () => {
        const filter = toLiveFilter({
            tool: '  ',
            model: 'unknown',
            provider: ' acme ',
            agentId: 4,
            session: Number.NaN,
        });
        expect(filter.tool).toBeUndefined();
        expect(filter.model).toBe('unknown');
        expect(filter.provider).toBe('acme');
        expect(filter.agentId).toBe(4);
        expect(filter.session).toBeUndefined();
    });

    it('builds snapshot and event requests for the same window and filter', () => {
        const range = { fromMs: 100, toMs: 200, bucketMs: 10_000 };
        const snapshot = liveSnapshotRequest(1, range, { model: 'unknown' });
        const events = liveEventsRequest(1, range, { model: 'unknown' }, ['file.changed']);
        expect(snapshot.fromMs).toBe(range.fromMs);
        expect(snapshot.filter.model).toBe('unknown');
        expect(events.fromMs).toBe(range.fromMs);
        expect(events.eventTypes).toEqual(['file.changed']);
    });
});

describe('mergeLiveEvents', () => {
    it('deduplicates by key and keeps the newest first', () => {
        const merged = mergeLiveEvents(
            [event({ key: 'a', at: 100, id: 1 })],
            [event({ key: 'b', at: 200, id: 2 }), event({ key: 'a', at: 100, id: 3 })],
        );
        expect(merged.map((row) => row.key)).toEqual(['b', 'a']);
        expect(merged.find((row) => row.key === 'a')?.id).toBe(3);
    });

    it('keeps a late observation from rewriting a newer occurrence', () => {
        const merged = mergeLiveEvents(
            [event({ key: 'same', at: 500, id: 1, observedAt: 900 })],
            [event({ key: 'same', at: 500, id: 2, observedAt: 700 })],
        );
        expect(merged).toHaveLength(1);
        expect(merged[0]?.observedAt).toBe(900);
    });

    it('never grows past the limit', () => {
        const many = Array.from({ length: LIVE_EVENT_LIMIT + 50 }, (_, index) =>
            event({ key: `k${index}`, id: index, at: index }),
        );
        const merged = mergeLiveEvents([], many);
        expect(merged).toHaveLength(LIVE_EVENT_LIMIT);
    });
});

describe('eventMatchesFilter', () => {
    it('treats unknown as a real group, not a wildcard', () => {
        expect(eventMatchesFilter(event({ model: null }), { model: 'unknown' })).toBe(true);
        expect(eventMatchesFilter(event({ model: 'deepseek' }), { model: 'unknown' })).toBe(false);
        expect(eventMatchesFilter(event(), {})).toBe(true);
    });

    it('narrows by session and agent identifier', () => {
        expect(eventMatchesFilter(event(), { session: 3, agentId: 10 })).toBe(true);
        expect(eventMatchesFilter(event(), { session: 4 })).toBe(false);
        expect(eventMatchesFilter(event(), { agentId: 11 })).toBe(false);
    });
});

describe('recovery hand-over', () => {
    it('prefers the most precise recorded scope', () => {
        expect(eventRecoveryTarget(event())?.kind).toBe('changeSet');
        expect(eventRecoveryTarget(event({ changeSetId: null }))?.kind).toBe('executionSegment');
        expect(
            eventRecoveryTarget(event({ changeSetId: null, segmentId: null }))?.kind,
        ).toBe('agentId');
        expect(
            eventRecoveryTarget(event({ changeSetId: null, segmentId: null, agentId: null }))?.kind,
        ).toBe('session');
    });

    it('returns no route for an empty target', () => {
        expect(liveRecoveryRoute(1, null)).toBeNull();
        expect(liveRecoveryRoute(1, { kind: 'tool', value: ' ' })).toBeNull();
    });

    it('builds a recovery link that only preselects a scope', () => {
        const route = liveRecoveryRoute(1, { kind: 'changeSet', value: '77' });
        expect(route).toBe('/recovery?project=1&scope=changeSet&value=77');
    });
});

describe('buildAgentGraph', () => {
    it('groups by tool and nests only real parent links', () => {
        const graph = buildAgentGraph([
            agent(),
            agent({
                agentId: 11,
                agentName: 'Worker',
                agentKind: 'subagent',
                parentAgentId: 10,
                segmentId: 101,
                startedAt: 1_500,
            }),
            agent({
                agentId: 20,
                tool: 'codex',
                agentName: 'Codex',
                parentAgentId: 99,
                segmentId: 200,
            }),
        ]);
        expect(graph).toHaveLength(2);
        const opencode = graph.find((group) => group.tool === 'opencode');
        expect(opencode?.roots).toHaveLength(1);
        expect(opencode?.roots[0]?.children.map((node) => node.agent.agentName)).toEqual([
            'Worker',
        ]);
        // A parent that is not present in the group becomes a root instead of a
        // guessed relationship.
        const codex = graph.find((group) => group.tool === 'codex');
        expect(codex?.roots).toHaveLength(1);
        expect(codex?.roots[0]?.children).toHaveLength(0);
    });

    it('shows one card per agent even after a model switch', () => {
        const graph = buildAgentGraph([
            agent({ model: 'deepseek', segmentId: 1, startedAt: 1_000 }),
            agent({ model: 'gemini', segmentId: 2, startedAt: 2_000 }),
        ]);
        expect(graph[0]?.agentCount).toBe(1);
        expect(graph[0]?.roots[0]?.agent.model).toBe('gemini');
    });
});

describe('formatting', () => {
    it('formats durations without inventing precision', () => {
        expect(formatDuration(0)).toBe('0s');
        expect(formatDuration(15_000)).toBe('15s');
        expect(formatDuration(65_000)).toBe('1m 5s');
        expect(formatDuration(3_700_000)).toBe('1h 1m');
    });

    it('compacts counters and reads the selected metric', () => {
        expect(compactNumber(1_500)).toMatch(/1[.,]5/);
        expect(
            bucketValue(
                {
                    changeSets: 1,
                    changedFiles: 2,
                    insertions: 3,
                    deletions: 4,
                    operations: 5,
                    tokensInput: 6,
                    tokensOutput: 7,
                },
                'tokens',
            ),
        ).toBe(13);
    });
});
