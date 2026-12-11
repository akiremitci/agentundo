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
    RecoveryTreeRequestDto,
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
            if (node.router !== null) {
                scope.router = node.router;
            } else {
                // An unreported router is its own group. Leaving the field out
                // would widen the scope to every router of the model.
                scope.routerUnset = true;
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

/** Filter inputs applied to every level of the tree. */
export interface TreeFilters {
    /** Only change sets of one tool key; `unknown` selects unreported tools. */
    filterTool?: string;
    /** Only change sets of one agent name; `unknown` selects unreported agents. */
    filterAgent?: string;
    /** Only change sets of one provider; `unknown` selects unreported providers. */
    filterProvider?: string;
    /** Only change sets of one model; `unknown` selects unreported models. */
    filterModel?: string;
    /** Only change sets of one router; `unknown` selects unreported routers. */
    filterRouter?: string;
    /** Inclusive lower bound of the change set time, in milliseconds. */
    fromMs?: number;
    /** Inclusive upper bound of the change set time, in milliseconds. */
    toMs?: number;
    /** Case-insensitive search over file paths and identity labels. */
    search?: string;
}

/**
 * Builds the child request for one expanded node.
 *
 * At every level that carries an identity, each unreported identity is sent as
 * an explicit sentinel. Omitting a null field there would let the backend read
 * "any" and widen the level to siblings of another identity, which is exactly
 * the P312-3 defect. Model and segment nodes do carry provider/model/router
 * (from `map_model`/`map_segment`), so their sentinels stay.
 *
 * The tool level is one exception. A tool node carries no identity of its own:
 * its children are the tool's agents across every provider, model and router it
 * recorded. Sending the identity sentinels here over-constrains the query: a
 * tool whose facts do record a provider/model (for example OpenCode with
 * `provider='opencode'`) would match no row and expand to an empty list, while
 * a tool whose facts have NULL identities (a filesystem watcher) would label its
 * children "unknown". The identity fields are therefore omitted at the tool
 * level so the backend reads them as "any", which is the correct scope for a
 * tool's children.
 *
 * The agent level is the other exception, for the same reason. An agent node
 * does not aggregate a provider, model or router: `map_agent` always reports
 * them as `None`, and its children ARE the provider/model/router groups. Sending
 * the sentinels would filter those children with `IS NULL` clauses and hide
 * every identity the agent actually reported — an OpenCode agent whose facts
 * carry `provider='evren'`, `model='deepseek-v4.1-flash'` would expand to zero
 * rows. The agent request therefore keeps only the identity the agent node really
 * has (`tool`, `instance`, `agentId`) and omits `provider`, `model`, `router`,
 * and `segmentId`.
 *
 * User filters stay distinct from the parent scope and are always forwarded.
 */
export function treeChildRequest(
    node: RecoveryTreeNodeDto,
    filters: TreeFilters = {},
): RecoveryTreeRequestDto {
    if (node.level === 'tool') {
        return {
            level: node.level,
            // `unknown` is the backend's sentinel for "never reported".
            tool: node.tool ?? 'unknown',
            ...filters,
            limit: 50,
        };
    }
    if (node.level === 'agent') {
        // The agent's children are its provider/model/router groups, so the
        // agent itself has no provider, model or router to scope by. Sending
        // the sentinels would apply `IS NULL` filters and hide every reported
        // identity (see the contract above).
        return {
            level: node.level,
            // `unknown` is the backend's sentinel for "never reported".
            tool: node.tool ?? 'unknown',
            // An empty instance key selects the "no instance" scope instead of
            // widening the query to every instance.
            instance: node.instance ?? '',
            // A negative id is the backend's sentinel for an unreported agent.
            agentId: node.agentId ?? -1,
            ...filters,
            limit: 50,
        };
    }
    return {
        level: node.level,
        // `unknown` is the backend's sentinel for "never reported".
        tool: node.tool ?? 'unknown',
        // An empty instance key selects the "no instance" scope instead of
        // widening the query to every instance.
        instance: node.instance ?? '',
        // A negative id is the backend's sentinel for an unreported agent.
        agentId: node.agentId ?? -1,
        provider: node.provider ?? 'unknown',
        model: node.model ?? 'unknown',
        router: node.router ?? 'unknown',
        segmentId: node.segmentId ?? undefined,
        ...filters,
        limit: 50,
    };
}

/** Selection state of a node, including partially selected children. */
export type TreeSelectionState = 'checked' | 'partial' | 'unchecked';

/**
 * Computes a node's checkbox state from its own key and its descendants.
 *
 * A selected parent already covers its whole branch through its scope, so it
 * shows checked and a selected descendant shows partial: the two states are
 * deliberately distinct because only the parent selects unloaded descendants.
 */
export function treeSelectionState(
    nodeKey: string,
    descendants: readonly string[],
    checkedKeys: ReadonlySet<string>,
): TreeSelectionState {
    if (checkedKeys.has(nodeKey)) {
        return 'checked';
    }
    return descendants.some((key) => checkedKeys.has(key)) ? 'partial' : 'unchecked';
}

/** Collects the loaded descendants of a node from the children map. */
export function descendantKeys(
    nodeKey: string,
    children: ReadonlyMap<string, readonly { key: string }[]>,
): string[] {
    const result: string[] = [];
    const pending = [...(children.get(nodeKey) ?? [])];
    while (pending.length > 0) {
        const child = pending.pop();
        if (child === undefined || result.includes(child.key)) {
            continue;
        }
        result.push(child.key);
        pending.push(...(children.get(child.key) ?? []));
    }
    return result;
}

/** Counts the selectable leaves a subtree selection currently shows. */
export function selectableNodeCount(
    nodes: readonly RecoveryTreeNodeDto[],
): number {
    return nodes.filter((node) => treeScopeForNode(node) !== null).length;
}
