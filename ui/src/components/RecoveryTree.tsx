/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: RecoveryTree.tsx
 * Author: Ahmet Kiremitci
 * Description: Lazily loaded hierarchical tracking tree with multi-selection
 */

import { useCallback, useEffect, useMemo, useState, type ReactElement } from 'react';

import { useI18n } from '../i18n';
import { ipc } from '../ipc/client';
import type {
    RecoveryScopeRequestDto,
    RecoveryTreeLevel,
    RecoveryTreeNodeDto,
} from '../ipc/types';
import {
    descendantKeys,
    formatTreeLineCount,
    formatTreeRange,
    multipleScope,
    treeChildRequest,
    treeScopeForNode,
    treeSelectionState,
} from '../pages/recoveryTreeModel';

function cleanText(value: string): string | undefined {
    const trimmed = value.trim();
    return trimmed === '' ? undefined : trimmed;
}

/** Level a node's children belong to. */
const CHILD_LEVEL: Readonly<Record<RecoveryTreeLevel, RecoveryTreeLevel | null>> = {
    tool: 'agent',
    agent: 'model',
    model: 'segment',
    segment: 'change_set',
    change_set: null,
};

interface RecoveryTreeProps {
    /** Project whose recorded history is shown. */
    projectId: number | null;
    /** Called with the scope of the current selection, or `null` when empty. */
    onSelectionChange: (scope: RecoveryScopeRequestDto | null) => void;
    /** Disables interaction while a plan or apply is running. */
    disabled: boolean;
}

/** Builds the child request of a node from its stored identities only. */

/** Renders one lazily loaded level of the tracking tree. */
export function RecoveryTree({ projectId, onSelectionChange, disabled }: RecoveryTreeProps) {
    const { t, locale } = useI18n();
    const [roots, setRoots] = useState<readonly RecoveryTreeNodeDto[]>([]);
    const [total, setTotal] = useState(0);
    const [children, setChildren] = useState<ReadonlyMap<string, readonly RecoveryTreeNodeDto[]>>(
        new Map(),
    );
    const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
    const [expandedNodes, setExpandedNodes] = useState<ReadonlyMap<string, RecoveryTreeNodeDto>>(
        new Map(),
    );
    const [checked, setChecked] = useState<ReadonlyMap<string, RecoveryTreeNodeDto>>(new Map());
    const [search, setSearch] = useState('');
    const [toolFilter, setToolFilter] = useState('');
    const [agentFilter, setAgentFilter] = useState('');
    const [providerFilter, setProviderFilter] = useState('');
    const [modelFilter, setModelFilter] = useState('');
    const [routerFilter, setRouterFilter] = useState('');
    const [fromDate, setFromDate] = useState('');
    const [toDate, setToDate] = useState('');
    const [loading, setLoading] = useState(false);
    const [error, setError] = useState<string | null>(null);

    const loadRoots = useCallback(
        async (term: string) => {
            if (projectId === null) {
                setRoots([]);
                setTotal(0);
                return;
            }
            setLoading(true);
            setError(null);
            try {
                const page = await ipc.recoveryTree(projectId, {
                    search: cleanText(term),
                    filterTool: cleanText(toolFilter),
                    filterAgent: cleanText(agentFilter),
                    filterProvider: cleanText(providerFilter),
                    filterModel: cleanText(modelFilter),
                    filterRouter: cleanText(routerFilter),
                    fromMs: fromDate === '' ? undefined : new Date(`${fromDate}T00:00:00`).getTime(),
                    toMs: toDate === '' ? undefined : new Date(`${toDate}T23:59:59.999`).getTime(),
                    limit: 50,
                });
                setRoots(page.nodes);
                setTotal(page.total);
                setChildren(new Map());
                setExpanded(new Set());
                setExpandedNodes(new Map());
                setChecked(new Map());
                onSelectionChange(null);
            } catch (cause) {
                setError(cause instanceof Error ? cause.message : String(cause));
            } finally {
                setLoading(false);
            }
        },
        [
            projectId,
            onSelectionChange,
            toolFilter,
            agentFilter,
            providerFilter,
            modelFilter,
            routerFilter,
            fromDate,
            toDate,
        ],
    );

    useEffect(() => {
        void loadRoots('');
        // Search is applied explicitly; a new project reloads the tree.
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [projectId]);

    const toggleExpanded = async (node: RecoveryTreeNodeDto) => {
        const key = node.key;
        const next = new Set(expanded);
        if (next.has(key)) {
            next.delete(key);
            setExpanded(next);
            return;
        }
        next.add(key);
        setExpanded(next);
        const expandedNext = new Map(expandedNodes);
        expandedNext.set(key, node);
        setExpandedNodes(expandedNext);
        if (children.has(key)) {
            return;
        }
        if (projectId === null) {
            return;
        }
        setLoading(true);
        setError(null);
        try {
            const page = await ipc.recoveryTree(
                projectId,
                treeChildRequest(node, {
                    search: cleanText(search),
                    filterTool: cleanText(toolFilter),
                    filterAgent: cleanText(agentFilter),
                    filterProvider: cleanText(providerFilter),
                    filterModel: cleanText(modelFilter),
                    filterRouter: cleanText(routerFilter),
                    fromMs:
                        fromDate === ''
                            ? undefined
                            : new Date(`${fromDate}T00:00:00`).getTime(),
                    toMs:
                        toDate === ''
                            ? undefined
                            : new Date(`${toDate}T23:59:59.999`).getTime(),
                }),
            );
            const updated = new Map(children);
            updated.set(key, page.nodes);
            setChildren(updated);
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
        } finally {
            setLoading(false);
        }
    };

    const publish = (next: ReadonlyMap<string, RecoveryTreeNodeDto>) => {
        setChecked(next);
        onSelectionChange(multipleScope([...next.values()]));
    };

    const toggleChecked = (node: RecoveryTreeNodeDto) => {
        if (treeScopeForNode(node) === null) {
            return;
        }
        const next = new Map(checked);
        if (next.has(node.key)) {
            next.delete(node.key);
        } else {
            // A checked parent already covers its whole branch. Keeping a
            // descendant checked would add a second, narrower scope and make the
            // request look like two decisions.
            for (const key of descendantKeys(node.key, children)) {
                next.delete(key);
            }
            next.set(node.key, node);
        }
        publish(next);
    };

    const allLoaded = useMemo(() => {
        const nodes: RecoveryTreeNodeDto[] = [...roots, ...children.values()].flat();
        return nodes.filter((node) => treeScopeForNode(node) !== null);
    }, [roots, children]);

    const anyChecked = checked.size > 0;

    const renderNode = (node: RecoveryTreeNodeDto, depth: number): ReactElement => {
        const childLevel = CHILD_LEVEL[node.level];
        const isExpanded = expanded.has(node.key);
        const selectable = treeScopeForNode(node) !== null;
        const range = formatTreeRange(node, locale);
        const selectionState = treeSelectionState(
            node.key,
            descendantKeys(node.key, children),
            new Set(checked.keys()),
        );
        return (
            <li key={node.key} className="recovery-tree__item">
                <div className="recovery-tree__row" style={{ paddingInlineStart: depth * 18 }}>
                    {childLevel === null ? (
                        <span className="recovery-tree__toggle" aria-hidden="true" />
                    ) : (
                        <button
                            type="button"
                            className="recovery-tree__toggle"
                            aria-expanded={isExpanded}
                            aria-label={
                                isExpanded ? t('recovery.treeCollapse') : t('recovery.treeExpand')
                            }
                            onClick={() => void toggleExpanded(node)}
                            disabled={disabled}
                        >
                            {isExpanded ? '▾' : '▸'}
                        </button>
                    )}
                    <input
                        type="checkbox"
                        checked={checked.has(node.key)}
                        ref={(element) => {
                            if (element !== null) {
                                element.indeterminate =
                                    selectionState === 'partial';
                            }
                        }}
                        onChange={() => toggleChecked(node)}
                        disabled={disabled || !selectable}
                        aria-label={node.label}
                        title={
                            childLevel === null
                                ? node.label
                                : t('recovery.treeBranchScope')
                        }
                    />
                    <span className="recovery-tree__label">
                        {node.unknownAttribution ? t('recovery.treeUnknown') : node.label}
                    </span>
                    <span className="recovery-tree__badges">
                        <span title={t('recovery.treeFiles')}>{node.fileCount} 📄</span>
                        <span title={t('recovery.treeSessions')}>{node.sessionCount} ⧉</span>
                        <span title={t('recovery.treeChangeSets')}>
                            {node.changeSetCount} Δ
                        </span>
                        <span title={t('recovery.treeLines')}>{formatTreeLineCount(node)}</span>
                        {node.partiallyUndone && (
                            <span className="recovery-tree__state recovery-tree__state--partial">
                                {t('recovery.treePartial')}
                            </span>
                        )}
                        {range !== null && (
                            <span className="recovery-tree__range" title={range}>
                                {range}
                            </span>
                        )}
                        {node.undoable && (
                            <span className="recovery-tree__state">{t('recovery.treeUndoable')}</span>
                        )}
                        {node.redoable && (
                            <span className="recovery-tree__state">{t('recovery.treeRedoable')}</span>
                        )}
                    </span>
                </div>
                {isExpanded && children.has(node.key) && (
                    <ul className="recovery-tree__list">
                        {children.get(node.key)?.map((child) => renderNode(child, depth + 1))}
                    </ul>
                )}
            </li>
        );
    };

    return (
        <div className="recovery-tree">
            <h3 className="recovery-panel__title">{t('recovery.treeTitle')}</h3>
            <p className="recovery-panel__hint">{t('recovery.treeHint')}</p>
            <div className="recovery-tree__toolbar">
                <input
                    type="search"
                    value={search}
                    placeholder={t('recovery.treeSearchPlaceholder')}
                    aria-label={t('recovery.treeSearchPlaceholder')}
                    onChange={(event) => setSearch(event.target.value)}
                    onKeyDown={(event) => {
                        if (event.key === 'Enter') {
                            event.preventDefault();
                            void loadRoots(search);
                        }
                    }}
                    disabled={disabled || projectId === null}
                />
                <button
                    type="button"
                    className="recovery-button recovery-button--ghost"
                    onClick={() => void loadRoots(search)}
                    disabled={disabled || projectId === null || loading}
                >
                    {t('recovery.treeSearch')}
                </button>
                {[
                    {
                        key: 'tool',
                        value: toolFilter,
                        set: setToolFilter,
                        label: t('recovery.treeFilterTool'),
                    },
                    {
                        key: 'agent',
                        value: agentFilter,
                        set: setAgentFilter,
                        label: t('recovery.treeFilterAgent'),
                    },
                    {
                        key: 'provider',
                        value: providerFilter,
                        set: setProviderFilter,
                        label: t('recovery.treeFilterProvider'),
                    },
                    {
                        key: 'model',
                        value: modelFilter,
                        set: setModelFilter,
                        label: t('recovery.treeFilterModel'),
                    },
                    {
                        key: 'router',
                        value: routerFilter,
                        set: setRouterFilter,
                        label: t('recovery.treeFilterRouter'),
                    },
                ].map((filter) => (
                    <input
                        key={filter.key}
                        type="text"
                        value={filter.value}
                        placeholder={filter.label}
                        aria-label={filter.label}
                        onChange={(event) => filter.set(event.target.value)}
                        disabled={disabled || projectId === null}
                    />
                ))}
                <label className="recovery-tree__date">
                    {t('recovery.treeFrom')}
                    <input
                        type="date"
                        value={fromDate}
                        aria-label={t('recovery.treeFrom')}
                        onChange={(event) => setFromDate(event.target.value)}
                        disabled={disabled || projectId === null}
                    />
                </label>
                <label className="recovery-tree__date">
                    {t('recovery.treeTo')}
                    <input
                        type="date"
                        value={toDate}
                        aria-label={t('recovery.treeTo')}
                        onChange={(event) => setToDate(event.target.value)}
                        disabled={disabled || projectId === null}
                    />
                </label>
                <button
                    type="button"
                    className="recovery-button recovery-button--ghost"
                    onClick={() => publish(new Map(allLoaded.map((node) => [node.key, node])))}
                    disabled={disabled || allLoaded.length === 0}
                >
                    {t('recovery.treeSelectAll')}
                </button>
                <button
                    type="button"
                    className="recovery-button recovery-button--ghost"
                    onClick={() => publish(new Map())}
                    disabled={disabled || !anyChecked}
                >
                    {t('recovery.treeClear')}
                </button>
            </div>
            {projectId === null ? (
                <p className="recovery-empty">{t('recovery.noProjects')}</p>
            ) : error !== null ? (
                <p className="recovery-alert" role="alert">
                    {error}
                </p>
            ) : loading && roots.length === 0 ? (
                <p className="recovery-empty" role="status">
                    {t('recovery.treeLoading')}
                </p>
            ) : roots.length === 0 ? (
                <p className="recovery-empty">{t('recovery.treeEmpty')}</p>
            ) : (
                <>
                    <p className="recovery-tree__count">
                        {t('recovery.treeShowing')} {roots.length} / {total}
                        {anyChecked ? ` · ${t('recovery.treeSelected')} ${checked.size}` : ''}
                    </p>
                    <ul className="recovery-tree__list">
                        {roots.map((node) => renderNode(node, 0))}
                    </ul>
                </>
            )}
        </div>
    );
}
