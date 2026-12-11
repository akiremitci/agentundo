/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: recoveryTreeModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Tests for the tracking tree scope mapping helpers
 */

import { describe, expect, it } from 'vitest';

import type { RecoveryTreeNodeDto } from '../ipc/types';
import {
    formatTreeLineCount,
    formatTreeRange,
    multipleScope,
    descendantKeys,
    selectableNodeCount,
    treeChildRequest,
    treeScopeForNode,
    treeSelectionState,
} from './recoveryTreeModel';

function node(overrides: Partial<RecoveryTreeNodeDto>): RecoveryTreeNodeDto {
    return {
        key: 'k',
        level: 'tool',
        label: 'Label',
        tool: 'opencode',
        toolDisplay: 'OpenCode',
        instance: null,
        agentId: null,
        agentName: null,
        agentKind: null,
        parentAgentId: null,
        provider: null,
        model: null,
        router: null,
        segmentId: null,
        ordinal: null,
        sessionId: null,
        taskRef: null,
        changeSetId: null,
        sessionCount: 0,
        segmentCount: 0,
        operationCount: 0,
        changeSetCount: 0,
        fileCount: 0,
        insertions: 0,
        deletions: 0,
        lineStatsComplete: true,
        firstAt: null,
        lastAt: null,
        undoable: true,
        redoable: false,
        partiallyUndone: false,
        unknownAttribution: false,
        ...overrides,
    };
}

describe('treeScopeForNode', () => {
    it('uses stored ids and keys, never the display label', () => {
        expect(treeScopeForNode(node({ level: 'tool', tool: 'codex', label: 'Fake' }))).toEqual({
            kind: 'tool',
            value: 'codex',
        });
        expect(treeScopeForNode(node({ level: 'agent', agentId: 7 }))).toEqual({
            kind: 'agent_id',
            value: 7,
        });
        expect(treeScopeForNode(node({ level: 'segment', segmentId: 4 }))).toEqual({
            kind: 'execution_segment',
            value: 4,
        });
        expect(treeScopeForNode(node({ level: 'change_set', changeSetId: 9 }))).toEqual({
            kind: 'change_set',
            value: 9,
        });
    });

    it('narrows a model scope to its agent and tool', () => {
        expect(
            treeScopeForNode(
                node({ level: 'model', model: 'deepseek', agentId: 2, tool: 'opencode' }),
            ),
        ).toEqual({
            kind: 'model',
            value: 'deepseek',
            agentId: 2,
            tool: 'opencode',
            routerUnset: true,
        });
    });

    it('refuses to invent an identity for an unknown node', () => {
        expect(treeScopeForNode(node({ level: 'tool', tool: null }))).toBeNull();
        expect(treeScopeForNode(node({ level: 'agent', agentId: null }))).toBeNull();
        expect(treeScopeForNode(node({ level: 'model', model: null }))).toBeNull();
    });
});

describe('multipleScope', () => {
    it('sends one node as its own scope', () => {
        expect(multipleScope([node({ level: 'change_set', changeSetId: 3 })])).toEqual({
            kind: 'change_set',
            value: 3,
        });
    });

    it('dedupes repeated identities and returns a multiple scope', () => {
        const first = node({ level: 'tool', tool: 'opencode' });
        expect(multipleScope([first, first, node({ level: 'tool', tool: 'codex' })])).toEqual({
            kind: 'multiple',
            selections: [
                { kind: 'tool', value: 'opencode' },
                { kind: 'tool', value: 'codex' },
            ],
        });
    });

    it('never widens an empty selection to the project', () => {
        expect(multipleScope([])).toBeNull();
        expect(multipleScope([node({ level: 'agent', agentId: null })])).toBeNull();
    });
});

describe('tree formatting', () => {
    it('marks an incomplete line total instead of presenting it as exact', () => {
        expect(
            formatTreeLineCount(node({ insertions: 3, deletions: 1, lineStatsComplete: true })),
        ).toBe('+3 −1');
        expect(
            formatTreeLineCount(node({ insertions: 3, deletions: 1, lineStatsComplete: false })),
        ).toBe('≥+3 −1');
    });

    it('formats a known range and omits an unknown one', () => {
        expect(formatTreeRange(node({ firstAt: null }), 'en-US')).toBeNull();
        expect(
            formatTreeRange(node({ firstAt: 1_700_000_000_000, lastAt: 1_700_000_000_000 }), 'en-US'),
        ).not.toBeNull();
    });

    it('counts only selectable nodes', () => {
        expect(
            selectableNodeCount([
                node({ level: 'tool', tool: 'opencode' }),
                node({ level: 'tool', tool: null }),
            ]),
        ).toBe(1);
    });
});

describe('tree selection state', () => {
    it('distinguishes a selected branch from a selected descendant', () => {
        const children = new Map<string, readonly { key: string }[]>([
            ['tool:opencode', [{ key: 'agent:1' }]],
            ['agent:1', [{ key: 'change_set:9' }]],
        ]);
        expect(descendantKeys('tool:opencode', children).sort()).toEqual([
            'agent:1',
            'change_set:9',
        ]);
        expect(treeSelectionState('tool:opencode', [], new Set(['tool:opencode']))).toBe(
            'checked',
        );
        expect(
            treeSelectionState(
                'tool:opencode',
                descendantKeys('tool:opencode', children),
                new Set(['change_set:9']),
            ),
        ).toBe('partial');
        expect(treeSelectionState('tool:opencode', [], new Set())).toBe('unchecked');
    });

    it('keeps an unreported router as its own model scope', () => {
        const scope = treeScopeForNode(
            node({
                level: 'model',
                key: 'model:deepseek',
                tool: 'opencode',
                provider: 'acme',
                model: 'deepseek',
                router: null,
            }),
        );
        expect(scope).toEqual({
            kind: 'model',
            value: 'deepseek',
            agentId: undefined,
            tool: 'opencode',
            routerUnset: true,
        });
    });
});

describe('treeChildRequest', () => {
    it('sends explicit sentinels for unreported identities and forwards filters', () => {
        const request = treeChildRequest(
            node({
                level: 'segment',
                tool: 'opencode',
                instance: null,
                agentId: null,
                provider: null,
                model: 'deepseek',
                router: null,
                segmentId: 12,
            }),
            {
                filterAgent: 'orchestrator',
                filterRouter: 'alpha',
                fromMs: 1_000,
                toMs: 2_000,
                search: 'lib',
            },
        );
        expect(request).toMatchObject({
            level: 'segment',
            tool: 'opencode',
            // An empty instance is a real group, not "any instance".
            instance: '',
            agentId: -1,
            provider: 'unknown',
            model: 'deepseek',
            router: 'unknown',
            segmentId: 12,
            filterAgent: 'orchestrator',
            filterRouter: 'alpha',
            fromMs: 1_000,
            toMs: 2_000,
            search: 'lib',
        });
        expect(treeChildRequest(node({ level: 'tool', tool: null })).tool).toBe('unknown');
    });

    it('omits every identity field at the tool level', () => {
        // A tool node has no identity of its own: its children are its agents
        // across all providers, models and routers. Sending the sentinels here
        // would over-constrain the query and hide children that do carry an
        // identity (or label them "unknown" when they do not).
        expect(treeChildRequest(node({ level: 'tool', tool: 'opencode' }))).toStrictEqual({
            level: 'tool',
            tool: 'opencode',
            limit: 50,
        });
        const request = treeChildRequest(node({ level: 'tool', tool: 'opencode' }));
        expect(request).not.toHaveProperty('instance');
        expect(request).not.toHaveProperty('agentId');
        expect(request).not.toHaveProperty('provider');
        expect(request).not.toHaveProperty('model');
        expect(request).not.toHaveProperty('router');
        expect(request).not.toHaveProperty('segmentId');
    });

    it('still sends the tool sentinel when a tool node has no tool key', () => {
        expect(treeChildRequest(node({ level: 'tool', tool: null }))).toStrictEqual({
            level: 'tool',
            tool: 'unknown',
            limit: 50,
        });
    });

    it('forwards user filters at the tool level without re-adding identity scope', () => {
        // A user-selected `unknown` filter is a filter, not the parent scope;
        // it must survive while the parent identity fields stay omitted.
        expect(
            treeChildRequest(node({ level: 'tool', tool: 'opencode' }), {
                filterProvider: 'unknown',
                search: 'lib',
            }),
        ).toStrictEqual({
            level: 'tool',
            tool: 'opencode',
            filterProvider: 'unknown',
            search: 'lib',
            limit: 50,
        });
    });

    it('keeps the agent identity but omits the provider, model and router sentinels', () => {
        // An agent node aggregates no provider, model or router: its children
        // ARE those groups, and `map_agent` reports them as `None`. Sending the
        // sentinels would apply `IS NULL` clauses and hide every reported
        // identity, so the agent request must carry only its own identity.
        const request = treeChildRequest(
            node({
                level: 'agent',
                tool: 'opencode',
                instance: 'main',
                agentId: 4,
                provider: null,
                model: null,
                router: null,
                segmentId: null,
            }),
            {
                filterAgent: 'build',
                filterModel: 'deepseek',
                fromMs: 1_000,
                toMs: 2_000,
                search: 'lib',
            },
        );
        expect(request).toStrictEqual({
            level: 'agent',
            tool: 'opencode',
            instance: 'main',
            agentId: 4,
            filterAgent: 'build',
            filterModel: 'deepseek',
            fromMs: 1_000,
            toMs: 2_000,
            search: 'lib',
            limit: 50,
        });
        expect(request).not.toHaveProperty('provider');
        expect(request).not.toHaveProperty('model');
        expect(request).not.toHaveProperty('router');
        expect(request).not.toHaveProperty('segmentId');
    });

    it('keeps the unreported agent sentinel without adding identity sentinels', () => {
        // The `agentId ?? -1` sentinel IS the agent node's identity and stays;
        // the identity fields the agent node does not carry are still omitted.
        expect(
            treeChildRequest(
                node({
                    level: 'agent',
                    tool: 'opencode',
                    instance: null,
                    agentId: null,
                }),
            ),
        ).toStrictEqual({
            level: 'agent',
            tool: 'opencode',
            instance: '',
            agentId: -1,
            limit: 50,
        });
    });
});
