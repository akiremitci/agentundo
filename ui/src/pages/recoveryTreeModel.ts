/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: recoveryTreeModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure helpers mapping tracking tree nodes to recovery scopes
 */

import type {
    RecoveryScopeRequestDto,
    RecoveryTreeNodeDto,
} from '../ipc/types';

/**
 * Maps a tree node onto the identity scope the backend resolves.
 *
 * Every value is an id or a stored key taken from the node itself. The display
 * label is never used as a lookup value, so a renamed agent or a spoofed label
 * cannot select another identity. `null` means the node carries no usable
 * identity; the caller must not fall back to a text match.
 */
export function treeScopeForNode(
    node: RecoveryTreeNodeDto,
): RecoveryScopeRequestDto | null {
    switch (node.level) {
        case 'tool':
            return node.tool === null ? null : { kind: 'tool', value: node.tool };
        case 'agent':
            return node.agentId === null
                ? null
                : { kind: 'agent_id', value: node.agentId };
        case 'model': {
            if (node.model === null) {
                return null;
            }
            const scope: RecoveryScopeRequestDto = {
                kind: 'model',
                value: node.model,
            };
            if (node.agentId !== null) {
                scope.agentId = node.agentId;
            }
            if (node.tool !== null) {
                scope.tool = node.tool;
            }
            return scope;
        }
        case 'segment':
            return node.segmentId === null
                ? null
                : { kind: 'execution_segment', value: node.segmentId };
        case 'change_set':
            return node.changeSetId === null
                ? null
                : { kind: 'change_set', value: node.changeSetId };
        default:
            return null;
    }
}

/**
 * Combines the checked nodes into one request.
 *
 * One node becomes that node's own scope; several become a `multiple` scope the
 * backend resolves as a union and applies once per change set. An empty list is
 * `null`, never the project scope: clearing a selection must not silently widen
 * what would be undone.
 */
export function multipleScope(
    nodes: readonly RecoveryTreeNodeDto[],
): RecoveryScopeRequestDto | null {
    const scopes: RecoveryScopeRequestDto[] = [];
    const seen = new Set<string>();
    for (const node of nodes) {
        const scope = treeScopeForNode(node);
        if (scope === null) {
            continue;
        }
        // Two tree rows can describe the same identity; sending it twice is
        // harmless because the backend dedupes change sets, but a stable list
        // keeps the preview request and its explanation identical.
        const key = JSON.stringify(scope);
        if (!seen.has(key)) {
            seen.add(key);
            scopes.push(scope);
        }
    }
    if (scopes.length === 0) {
        return null;
    }
    if (scopes.length === 1) {
        return scopes[0] ?? null;
    }
    return { kind: 'multiple', selections: scopes };
}

/** Formats the recorded line counts, marking an incomplete sum. */
export function formatTreeLineCount(node: RecoveryTreeNodeDto): string {
    const prefix = node.lineStatsComplete ? '' : '≥';
    return `${prefix}+${node.insertions} −${node.deletions}`;
}

/** Formats the first/last activity range in the caller's locale, when known. */
export function formatTreeRange(
    node: RecoveryTreeNodeDto,
    locale: string,
): string | null {
    if (node.firstAt === null || node.lastAt === null) {
        return null;
    }
    const format = (value: number) =>
        new Date(value).toLocaleString(locale, {
            dateStyle: 'short',
            timeStyle: 'short',
        });
    if (node.firstAt === node.lastAt) {
        return format(node.firstAt);
    }
    return `${format(node.firstAt)} – ${format(node.lastAt)}`;
}

/** Counts the selectable leaves a subtree selection currently shows. */
export function selectableNodeCount(
    nodes: readonly RecoveryTreeNodeDto[],
): number {
    return nodes.filter((node) => treeScopeForNode(node) !== null).length;
}
