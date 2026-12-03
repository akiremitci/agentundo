/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: RecoveryPage.tsx
 * Author: Ahmet Kiremitci
 * Description: IDE-grade recovery screen bound to the real recovery engine over Tauri IPC
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';

import { RecoveryTree } from '../components/RecoveryTree';
import { DiffView, type DiffViewMode } from '../components/diff';
import { IconChevronDown, IconChevronRight, IconSearch } from '../components/icons';
import { HealthBar } from '../components/status';
import { PageHeader, Skeleton } from '../components/ui';
import { useI18n, type TranslationKey } from '../i18n';
import { DEFAULT_RECOVERY_HISTORY_LIMIT, ipc, isTauriRuntime } from '../ipc/client';
import type {
    ProjectSummary,
    RecoveryApplyOutcomeDto,
    RecoveryApplyResult,
    RecoveryDirection,
    RecoveryFileAction,
    RecoveryFileApplyResult,
    RecoveryOperationDto,
    RecoveryOperationKind,
    RecoveryOperationStatus,
    RecoveryPlanConflictDto,
    RecoveryPlanDto,
    RecoveryScopeKind,
    RecoveryScopeRequestDto,
    RecoverySessionDto,
    RecoveryStatusDto,
} from '../ipc/types';
import {
    appliesTargetMode,
    canApply,
    collectAgentNames,
    defaultResolutions,
    errorExcerpt,
    formatLockAge,
    formatTargetMode,
    formatTimestamp,
    hunkSelectionFromPlan,
    hasAbort,
    hasRestoreAnyway,
    sameHunkSelection,
    toHunkSelections,
    isScopeReady,
    isStalePlanOutcome,
    lockLivenessHint,
    reconcilePrefillWithRegistry,
    recoveryPrefillFromSearch,
    RECOVERY_SCOPE_KINDS,
    truncateFingerprint,
    type ConflictResolution,
    type HunkSelectionMap,
    type RecoveryScopeSelection,
} from './recoveryModel';
import { reviewTargetForChangeSet } from './aiReviewModel';
import { buildApplyRequest, buildPlanRequest } from './recoveryModel';
import { hunkSelectionToIds, idsToHunkSelection, planFilesToDiffFiles } from '../components/recovery/recoveryViewModel';

/** Translation key of every planned file action. */
const ACTION_LABEL: Readonly<Record<RecoveryFileAction, TranslationKey>> = {
    restore: 'recovery.actionRestore',
    delete: 'recovery.actionDelete',
    keep_current: 'recovery.actionKeepCurrent',
    restore_anyway: 'recovery.actionRestoreAnyway',
};

/** Translation key of every apply result. */
const APPLY_RESULT_LABEL: Readonly<Record<RecoveryApplyResult, TranslationKey>> = {
    applied: 'recovery.outcomeApplied',
    conflict: 'recovery.outcomeConflict',
    rolled_back: 'recovery.outcomeRolledBack',
    failed: 'recovery.outcomeFailed',
};

/** Translation key of every per-file apply result. */
const FILE_RESULT_LABEL: Readonly<Record<RecoveryFileApplyResult, TranslationKey>> = {
    applied: 'recovery.outcomeApplied',
    skipped: 'recovery.outcomeSkipped',
    conflict: 'recovery.outcomeConflict',
    failed: 'recovery.outcomeFailed',
};

/** Translation key of every journaled operation kind. */
const KIND_LABEL: Readonly<Record<RecoveryOperationKind, TranslationKey>> = {
    undo: 'recovery.kindUndo',
    redo: 'recovery.kindRedo',
};

/** Translation key of every journaled operation status. */
const STATUS_LABEL: Readonly<Record<RecoveryOperationStatus, TranslationKey>> = {
    planned: 'recovery.statusPlanned',
    applying: 'recovery.statusApplying',
    applied: 'recovery.statusApplied',
    failed: 'recovery.statusFailed',
    rolled_back: 'recovery.statusRolledBack',
};

/** Translation key of every offered scope kind. */
const SCOPE_LABEL: Readonly<Record<RecoveryScopeKind, TranslationKey>> = {
    project: 'recovery.scopeProject',
    agent: 'recovery.scopeAgent',
    session: 'recovery.scopeSession',
    sessionTree: 'recovery.scopeSessionTree',
    task: 'recovery.scopeTask',
    file: 'recovery.scopeFile',
    operation: 'recovery.scopeOperation',
    changeSet: 'recovery.scopeChangeSet',
    tool: 'recovery.scopeTool',
    toolInstance: 'recovery.scopeToolInstance',
    agentId: 'recovery.scopeAgentId',
    agentSubtree: 'recovery.scopeAgentSubtree',
    provider: 'recovery.scopeProvider',
    router: 'recovery.scopeRouter',
    model: 'recovery.scopeModel',
    executionSegment: 'recovery.scopeExecutionSegment',
};

interface ProjectBundle {
    readonly projectId: number;
    readonly status: RecoveryStatusDto;
    readonly history: readonly RecoveryOperationDto[];
    readonly sessions: readonly RecoverySessionDto[];
}

function messageOf(cause: unknown): string {
    if (cause instanceof Error) {
        return cause.message;
    }
    return String(cause);
}

function statusClass(value: string): string {
    return value.replaceAll('_', '-');
}

/** Recovery screen. */
export function RecoveryPage() {
    const { t, locale } = useI18n();
    const [searchParams] = useSearchParams();
    const [prefill] = useState(() => recoveryPrefillFromSearch(searchParams));
    const prefillCheckedRef = useRef(false);
    const [handOverDropped, setHandOverDropped] = useState(false);

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [projectsLoading, setProjectsLoading] = useState(true);
    const [projectsError, setProjectsError] = useState<string | null>(null);
    const [projectId, setProjectId] = useState<number | null>(prefill.projectId);

    const [bundle, setBundle] = useState<ProjectBundle | null>(null);
    const [projectLoading, setProjectLoading] = useState(false);
    const [projectError, setProjectError] = useState<string | null>(null);

    const [scopeKind, setScopeKind] = useState<RecoveryScopeKind>(prefill.scope.kind);
    const [scopeValue, setScopeValue] = useState(prefill.scope.value);
    const [treeScope, setTreeScope] = useState<RecoveryScopeRequestDto | null>(null);
    const [direction, setDirection] = useState<RecoveryDirection>('undo');

    const [plan, setPlan] = useState<RecoveryPlanDto | null>(null);
    const [selectedPath, setSelectedPath] = useState<string | null>(null);
    const [selectedPaths, setSelectedPaths] = useState<ReadonlySet<string>>(new Set());
    const [resolutions, setResolutions] = useState<Record<string, ConflictResolution>>({});
    const [safetyAck, setSafetyAck] = useState(false);
    const [confirmChecked, setConfirmChecked] = useState(false);
    const [planning, setPlanning] = useState(false);
    const [hunkSelection, setHunkSelection] = useState<HunkSelectionMap>({});
    const [applying, setApplying] = useState(false);
    const [outcome, setOutcome] = useState<RecoveryApplyOutcomeDto | null>(null);
    const [crashing, setCrashing] = useState(false);
    const [crashResult, setCrashResult] = useState<readonly RecoveryOperationDto[] | null>(null);
    const [notice, setNotice] = useState<string | null>(null);
    const [error, setError] = useState<string | null>(null);
    const [stalePlan, setStalePlan] = useState(false);
    const [diffViewMode, setDiffViewMode] = useState<DiffViewMode>('unified');
    const [hierarchyCollapsed, setHierarchyCollapsed] = useState(false);
    const [fileSearch, setFileSearch] = useState('');

    const projectsRequestRef = useRef(0);
    const projectRequestRef = useRef(0);
    const planRequestRef = useRef(0);
    const applyRequestRef = useRef(0);
    const projectIdRef = useRef<number | null>(prefill.projectId);

    const scope: RecoveryScopeSelection = useMemo(
        () => ({ kind: scopeKind, value: scopeValue }),
        [scopeKind, scopeValue],
    );

    const bundleView =
        projectId !== null && bundle !== null && bundle.projectId === projectId ? bundle : null;
    const status = bundleView?.status ?? null;
    const history = bundleView?.history ?? [];
    const sessions = bundleView?.sessions ?? [];
    const agents = useMemo(() => collectAgentNames(sessions), [sessions]);
    const restoreAnyway = hasRestoreAnyway(resolutions);
    const abortSelected = hasAbort(resolutions);
    const lockHint = status === null ? null : lockLivenessHint(status);

    const resetPlan = useCallback(() => {
        planRequestRef.current += 1;
        setPlanning(false);
        setPlan(null);
        setOutcome(null);
        setResolutions({});
        setSafetyAck(false);
        setConfirmChecked(false);
        setSelectedPath(null);
        setSelectedPaths(new Set());
        setCrashResult(null);
        setNotice(null);
        setStalePlan(false);
        setHunkSelection({});
        setFileSearch('');
    }, []);

    const loadProjects = useCallback(async () => {
        const request = projectsRequestRef.current + 1;
        projectsRequestRef.current = request;
        setProjectsLoading(true);
        setProjectsError(null);
        try {
            const list = await ipc.listProjects();
            if (projectsRequestRef.current !== request) {
                return;
            }
            setProjects(list);
            if (!prefillCheckedRef.current) {
                prefillCheckedRef.current = true;
                const reconciled = reconcilePrefillWithRegistry(
                    prefill,
                    list.map((project) => project.id),
                );
                if (reconciled.droppedHandOver) {
                    setScopeKind(reconciled.scope.kind);
                    setScopeValue(reconciled.scope.value);
                    setHandOverDropped(true);
                }
            }
            const current = projectIdRef.current;
            const next =
                current !== null && list.some((project) => project.id === current)
                    ? current
                    : (list[0]?.id ?? null);
            projectIdRef.current = next;
            setProjectId(next);
        } catch (cause) {
            if (projectsRequestRef.current !== request) {
                return;
            }
            setProjectsError(messageOf(cause));
        } finally {
            if (projectsRequestRef.current === request) {
                setProjectsLoading(false);
            }
        }
    }, [prefill]);

    const loadProjectBundle = useCallback(async (id: number) => {
        const request = projectRequestRef.current + 1;
        projectRequestRef.current = request;
        setProjectLoading(true);
        setProjectError(null);
        try {
            const [nextStatus, nextHistory, nextSessions] = await Promise.all([
                ipc.recoveryStatus(id),
                ipc.recoveryHistory(id, DEFAULT_RECOVERY_HISTORY_LIMIT),
                ipc.recoverySessions(id),
            ]);
            if (projectRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setBundle({
                projectId: id,
                status: nextStatus,
                history: nextHistory,
                sessions: nextSessions,
            });
        } catch (cause) {
            if (projectRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setProjectError(messageOf(cause));
        } finally {
            if (projectRequestRef.current === request) {
                setProjectLoading(false);
            }
        }
    }, []);

    useEffect(() => {
        void loadProjects();
    }, [loadProjects]);

    useEffect(() => {
        if (projectId === null) {
            projectRequestRef.current += 1;
            setBundle(null);
            setProjectError(null);
            setProjectLoading(false);
            return;
        }
        void loadProjectBundle(projectId);
    }, [projectId, loadProjectBundle]);

    const handleProjectChange = (value: string) => {
        const next = Number(value);
        const resolved = Number.isInteger(next) && next > 0 ? next : null;
        projectIdRef.current = resolved;
        setProjectId(resolved);
        setScopeValue('');
        setTreeScope(null);
        resetPlan();
        if (isScopeReady({ kind: scopeKind, value: '' })) {
            setHandOverDropped(false);
        }
    };

    const handleScopeKindChange = (value: RecoveryScopeKind) => {
        setScopeKind(value);
        setScopeValue('');
        setTreeScope(null);
        resetPlan();
        if (isScopeReady({ kind: value, value: '' })) {
            setHandOverDropped(false);
        }
    };

    const handleScopeValueChange = (value: string) => {
        setScopeValue(value);
        setTreeScope(null);
        resetPlan();
        if (isScopeReady({ kind: scopeKind, value })) {
            setHandOverDropped(false);
        }
    };

    const handleDirectionChange = (value: RecoveryDirection) => {
        setDirection(value);
        resetPlan();
    };

    const handleTreeSelection = useCallback((next: RecoveryScopeRequestDto | null) => {
        setTreeScope(next);
        resetPlan();
    }, [resetPlan]);

    const handlePreview = async (selectionOverride?: HunkSelectionMap) => {
        if (projectId === null || (treeScope === null && !isScopeReady(scope))) {
            return;
        }
        const id = projectId;
        const selection = selectionOverride ?? hunkSelection;
        const request = planRequestRef.current + 1;
        planRequestRef.current = request;
        setPlanning(true);
        setError(null);
        setNotice(null);
        setStalePlan(false);
        setOutcome(null);
        try {
            const nextPlan = await ipc.recoveryPlan(
                id,
                treeScope === null
                    ? buildPlanRequest(direction, scope, selection)
                    : { direction, scope: treeScope, hunkSelections: toHunkSelections(selection) },
            );
            if (planRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setPlan(nextPlan);
            setHunkSelection(hunkSelectionFromPlan(nextPlan));
            setResolutions(defaultResolutions(nextPlan.conflicts));
            const firstPath = nextPlan.files.find((file) => file.diffPreview !== '')?.path ?? nextPlan.files[0]?.path ?? null;
            setSelectedPath(firstPath);
            setSelectedPaths(firstPath !== null ? new Set([firstPath]) : new Set());
            setConfirmChecked(false);
            setSafetyAck(false);
        } catch (cause) {
            if (planRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setPlan(null);
            setError(messageOf(cause));
        } finally {
            if (planRequestRef.current === request) {
                setPlanning(false);
            }
        }
    };

    const toggleHunk = (path: string, index: number) => {
        setHunkSelection((previous) => {
            const current = previous[path] ?? planHunkSelection[path] ?? [];
            const next = current.includes(index)
                ? current.filter((value) => value !== index)
                : [...current, index].sort((left, right) => left - right);
            return { ...previous, [path]: next };
        });
    };

    const handleApply = async () => {
        const gate = {
            hasPlan: plan !== null,
            confirmChecked,
            hasRestoreAnyway: restoreAnyway,
            safetyAckChecked: safetyAck,
            abortSelected,
            pending: applying || planning,
            hunkSelectionDirty,
        };
        if (projectId === null || plan === null || !canApply(gate)) {
            return;
        }

        const id = projectId;
        const request = applyRequestRef.current + 1;
        applyRequestRef.current = request;
        setApplying(true);
        setError(null);
        setNotice(null);
        setStalePlan(false);
        try {
            const requestDto = buildApplyRequest(
                direction,
                scope,
                plan,
                resolutions,
                true,
                treeScope ?? undefined,
                hunkSelectionFromPlan(plan),
            );
            const result = await ipc.recoveryApply(id, requestDto);
            if (applyRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setOutcome(result);

            if (isStalePlanOutcome(result)) {
                setPlan(null);
                setResolutions({});
                setSafetyAck(false);
                setConfirmChecked(false);
                setSelectedPath(null);
                setSelectedPaths(new Set());
                setStalePlan(true);
            }

            await loadProjectBundle(id);
            if (applyRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setConfirmChecked(false);
            if (!isStalePlanOutcome(result)) {
                setNotice(
                    result.message === ''
                        ? t(APPLY_RESULT_LABEL[result.result])
                        : `${t(APPLY_RESULT_LABEL[result.result])}: ${result.message}`,
                );
            }
        } catch (cause) {
            if (applyRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setError(messageOf(cause));
        } finally {
            if (applyRequestRef.current === request) {
                setApplying(false);
            }
        }
    };

    const handleCrashRecover = async () => {
        if (projectId === null) {
            return;
        }
        const id = projectId;
        setCrashing(true);
        setError(null);
        setNotice(null);
        try {
            const recovered = await ipc.recoveryCrashRecover(id);
            if (projectIdRef.current !== id) {
                return;
            }
            setCrashResult(recovered);
            await loadProjectBundle(id);
        } catch (cause) {
            if (projectIdRef.current !== id) {
                return;
            }
            setError(messageOf(cause));
        } finally {
            setCrashing(false);
        }
    };

    const handleResolutionChange = (path: string, resolution: ConflictResolution) => {
        setResolutions((current) => ({ ...current, [path]: resolution }));
        setConfirmChecked(false);
    };

    const planHunkSelection = useMemo(() => hunkSelectionFromPlan(plan), [plan]);
    const hunkSelectionDirty =
        plan !== null && !sameHunkSelection(planHunkSelection, hunkSelection);

    const filteredPlanFiles = useMemo(() => {
        if (plan === null) return [];
        const q = fileSearch.trim().toLowerCase();
        if (q === '') return plan.files;
        return plan.files.filter((f) => f.path.toLowerCase().includes(q));
    }, [plan, fileSearch]);

    const selectedFile =
        plan?.files.find((file) => file.path === selectedPath) ?? plan?.files[0] ?? null;

    const previewDisabled =
        projectId === null ||
        planning ||
        applying ||
        (treeScope === null && !isScopeReady(scope)) ||
        projectLoading ||
        projectsLoading;

    const projectsUnavailable = projectsError !== null && projects.length === 0;
    const projectUnavailable = projectError !== null && bundleView === null;

    const applyDisabled = !canApply({
        hasPlan: plan !== null,
        confirmChecked,
        hasRestoreAnyway: restoreAnyway,
        safetyAckChecked: safetyAck,
        abortSelected,
        pending: applying || planning,
        hunkSelectionDirty,
    });

    const diffFiles = useMemo(() => {
        if (plan === null) return [];
        const paths = selectedPaths.size > 0 ? selectedPaths : (selectedPath ? new Set([selectedPath]) : new Set<string>());
        return planFilesToDiffFiles(plan.files, paths);
    }, [plan, selectedPaths, selectedPath]);

    const diffHasMergeHunks = useMemo(() => {
        if (plan === null) return false;
        const paths = selectedPaths.size > 0 ? selectedPaths : (selectedPath ? new Set([selectedPath]) : new Set<string>());
        return plan.files.some((f) => (paths.size === 0 || paths.has(f.path)) && f.merge !== null && f.merge.hunks.length > 0);
    }, [plan, selectedPaths, selectedPath]);

    const diffSelectedHunkIds = useMemo(() => {
        if (plan === null || !diffHasMergeHunks) return [];
        return hunkSelectionToIds(plan.files, hunkSelection, planHunkSelection);
    }, [plan, hunkSelection, planHunkSelection, diffHasMergeHunks]);

    const handleDiffHunkSelectionChange = (ids: readonly string[]) => {
        if (plan === null) return;
        setHunkSelection((previous) => idsToHunkSelection(ids, plan.files, previous, planHunkSelection));
    };

    const handleFileSelect = (path: string, multi: boolean) => {
        setSelectedPath(path);
        setSelectedPaths((prev) => {
            if (!multi) return new Set([path]);
            const next = new Set(prev);
            if (next.has(path)) {
                next.delete(path);
            } else {
                next.add(path);
            }
            if (next.size === 0) next.add(path);
            return next;
        });
    };

    const selectedProjectName = projects.find((p) => p.id === projectId)?.name ?? '—';

    return (
        <section className="recovery" aria-labelledby="recovery-title">
            <PageHeader
                eyebrow={t('recovery.eyebrow')}
                title={t('sections.recovery.title')}
                description={t('sections.recovery.description')}
                id="recovery-title"
                actions={
                    <Link
                        className="recovery-button recovery-button--ghost"
                        to="/improvement"
                        state={
                            projectId !== null
                                ? { projectId, mode: 'direct', scope: { kind: 'project', value: '' } }
                                : undefined
                        }
                    >
                        {t('improvement.openLink')}
                    </Link>
                }
            />

            {!isTauriRuntime() && (
                <p className="recovery-note" role="note">
                    {t('recovery.browserPreviewNote')}
                </p>
            )}

            {handOverDropped && (
                <p className="recovery-note" role="note">
                    {t('recovery.handOverDropped')}
                </p>
            )}

            {error !== null && (
                <div className="recovery-alert" role="alert">
                    <div>
                        <strong>{t('recovery.errorTitle')}</strong>
                        <p>{error}</p>
                    </div>
                    <button
                        type="button"
                        className="recovery-button recovery-button--ghost"
                        onClick={() => setError(null)}
                    >
                        {t('recovery.dismissError')}
                    </button>
                </div>
            )}

            {projectsError !== null && (
                <div className="recovery-alert" role="alert">
                    <div>
                        <strong>{t('recovery.projectsErrorTitle')}</strong>
                        <p>{projectsError}</p>
                    </div>
                    <button
                        type="button"
                        className="recovery-button recovery-button--ghost"
                        onClick={() => void loadProjects()}
                    >
                        {t('recovery.reload')}
                    </button>
                </div>
            )}

            {stalePlan && (
                <div className="recovery-alert" role="alert">
                    <div>
                        <strong>{t('recovery.stalePlanTitle')}</strong>
                        <p>{t('recovery.stalePlanMessage')}</p>
                    </div>
                    <button
                        type="button"
                        className="recovery-button recovery-button--ghost"
                        onClick={() => setStalePlan(false)}
                    >
                        {t('recovery.dismissError')}
                    </button>
                </div>
            )}

            {notice !== null && (
                <p className="recovery-notice" role="status">
                    {notice}
                </p>
            )}

            {projectsLoading && projects.length === 0 ? (
                <div className="recovery-loading-state" role="status">
                    <Skeleton variant="rect" height={48} />
                    <Skeleton variant="text" lines={2} />
                    <p className="recovery-empty">{t('recovery.loadingProjects')}</p>
                </div>
            ) : projectsUnavailable ? null : projects.length === 0 ? (
                <div className="recovery-empty-card">
                    <p role="status">{t('recovery.noProjects')}</p>
                    <button
                        type="button"
                        className="recovery-button"
                        onClick={() => void loadProjects()}
                    >
                        {t('recovery.refresh')}
                    </button>
                </div>
            ) : (
                <>
                    <form
                        className="recovery-controls"
                        onSubmit={(event) => {
                            event.preventDefault();
                            void handlePreview();
                        }}
                        aria-labelledby="recovery-controls-title"
                    >
                        <div className="recovery-controls__head">
                            <div>
                                <h2 className="recovery-panel__title" id="recovery-controls-title">
                                    {t('recovery.controlsTitle')}
                                </h2>
                                <p className="recovery-panel__hint">{t('recovery.controlsHint')}</p>
                            </div>
                            <div className="recovery-actions">
                                <button
                                    type="submit"
                                    className="recovery-button recovery-button--primary"
                                    disabled={previewDisabled}
                                    aria-busy={planning}
                                >
                                    {planning ? t('recovery.previewing') : t('recovery.preview')}
                                </button>
                                <button
                                    type="button"
                                    className="recovery-button"
                                    disabled={projectLoading || projectsLoading}
                                    aria-busy={projectLoading || projectsLoading}
                                    onClick={() => {
                                        void loadProjects();
                                        if (projectId !== null) {
                                            void loadProjectBundle(projectId);
                                        }
                                    }}
                                >
                                    {t('recovery.refresh')}
                                </button>
                                {(projectLoading || projectsLoading) && (
                                    <span className="recovery-loading" role="status">
                                        {t('recovery.loading')}
                                    </span>
                                )}
                            </div>
                        </div>

                        <div className="recovery-controls__grid">
                            <label className="recovery-field">
                                <span>{t('recovery.projectLabel')}</span>
                                <select
                                    value={projectId ?? ''}
                                    onChange={(event) => handleProjectChange(event.target.value)}
                                >
                                    {projects.map((project) => (
                                        <option key={project.id} value={project.id}>
                                            {project.name}
                                        </option>
                                    ))}
                                </select>
                            </label>

                            <label className="recovery-field">
                                <span>{t('recovery.scopeLabel')}</span>
                                <select
                                    value={scopeKind}
                                    onChange={(event) =>
                                        handleScopeKindChange(event.target.value as RecoveryScopeKind)
                                    }
                                >
                                    {RECOVERY_SCOPE_KINDS.map((kind) => (
                                        <option key={kind} value={kind}>
                                            {t(SCOPE_LABEL[kind])}
                                        </option>
                                    ))}
                                </select>
                            </label>

                            {scopeKind === 'agent' && (
                                <label className="recovery-field">
                                    <span>{t('recovery.scopeAgent')}</span>
                                    <select
                                        value={scopeValue}
                                        onChange={(event) => handleScopeValueChange(event.target.value)}
                                    >
                                        <option value="">{t('recovery.agentPlaceholder')}</option>
                                        {agents.map((agent) => (
                                            <option key={agent} value={agent}>
                                                {agent}
                                            </option>
                                        ))}
                                    </select>
                                </label>
                            )}

                            {scopeKind === 'session' && (
                                <label className="recovery-field">
                                    <span>{t('recovery.scopeSession')}</span>
                                    <select
                                        value={scopeValue}
                                        onChange={(event) => handleScopeValueChange(event.target.value)}
                                    >
                                        <option value="">{t('recovery.sessionPlaceholder')}</option>
                                        {sessions.map((session) => (
                                            <option key={session.id} value={session.id}>
                                                {`#${session.id} · ${session.agent ?? '—'}`}
                                            </option>
                                        ))}
                                    </select>
                                </label>
                            )}

                            {scopeKind === 'sessionTree' && (
                                <label className="recovery-field">
                                    <span>{t('recovery.sessionTreeLabel')}</span>
                                    <select
                                        value={scopeValue}
                                        onChange={(event) => handleScopeValueChange(event.target.value)}
                                    >
                                        <option value="">{t('recovery.sessionPlaceholder')}</option>
                                        {sessions.map((session) => (
                                            <option key={session.id} value={session.id}>
                                                {`#${session.id} · ${session.agent ?? '—'}`}
                                            </option>
                                        ))}
                                    </select>
                                </label>
                            )}

                            {scopeKind === 'task' && (
                                <label className="recovery-field">
                                    <span>{t('recovery.taskRefLabel')}</span>
                                    <input
                                        type="text"
                                        value={scopeValue}
                                        placeholder={t('recovery.taskRefPlaceholder')}
                                        onChange={(event) => handleScopeValueChange(event.target.value)}
                                    />
                                </label>
                            )}

                            {scopeKind === 'file' && (
                                <label className="recovery-field">
                                    <span>{t('recovery.scopeFile')}</span>
                                    <input
                                        type="text"
                                        value={scopeValue}
                                        placeholder={t('recovery.filePlaceholder')}
                                        onChange={(event) => handleScopeValueChange(event.target.value)}
                                    />
                                </label>
                            )}

                            {scopeKind === 'operation' && (
                                <label className="recovery-field">
                                    <span>{t('recovery.scopeOperation')}</span>
                                    <input
                                        type="text"
                                        inputMode="numeric"
                                        value={scopeValue}
                                        placeholder={t('recovery.operationPlaceholder')}
                                        onChange={(event) => handleScopeValueChange(event.target.value)}
                                    />
                                </label>
                            )}

                            <fieldset className="recovery-field recovery-field--fieldset">
                                <legend>{t('recovery.directionLabel')}</legend>
                                <div className="recovery-toggle">
                                    {(['undo', 'redo'] as const).map((value) => (
                                        <label
                                            key={value}
                                            className={`recovery-toggle__option${
                                                direction === value ? ' recovery-toggle__option--active' : ''
                                            }`}
                                        >
                                            <input
                                                type="radio"
                                                name="recovery-direction"
                                                value={value}
                                                checked={direction === value}
                                                onChange={() => handleDirectionChange(value)}
                                            />
                                            <span>
                                                {t(value === 'undo' ? 'recovery.directionUndo' : 'recovery.directionRedo')}
                                            </span>
                                        </label>
                                    ))}
                                </div>
                            </fieldset>
                        </div>

                        <div className="recovery-hierarchy-wrap">
                            <button
                                type="button"
                                className="recovery-hierarchy-toggle"
                                onClick={() => setHierarchyCollapsed((v) => !v)}
                                aria-expanded={!hierarchyCollapsed}
                            >
                                {hierarchyCollapsed ? <IconChevronRight size={14} /> : <IconChevronDown size={14} />}
                                <span>{t('recovery.treeTitle')}</span>
                            </button>
                            {!hierarchyCollapsed && (
                                <div className="recovery-hierarchy-panel">
                                    <nav className="recovery-breadcrumb" aria-label={t('recovery.breadcrumbLabel')}>
                                        <span className="recovery-breadcrumb__item">{selectedProjectName}</span>
                                        <span className="recovery-breadcrumb__sep" aria-hidden="true">/</span>
                                        <span className="recovery-breadcrumb__item">{t(SCOPE_LABEL[scopeKind])}</span>
                                        {treeScope !== null && (
                                            <>
                                                <span className="recovery-breadcrumb__sep" aria-hidden="true">/</span>
                                                <span className="recovery-breadcrumb__item recovery-breadcrumb__item--active">
                                                    {t('recovery.treeSelected')}
                                                </span>
                                            </>
                                        )}
                                    </nav>
                                    <RecoveryTree
                                        projectId={projectId}
                                        disabled={planning || applying}
                                        onSelectionChange={handleTreeSelection}
                                    />
                                </div>
                            )}
                        </div>

                        {scopeKind === 'agent' && agents.length === 0 && !projectLoading && projectError === null && (
                            <p className="recovery-panel__hint">{t('recovery.noAgents')}</p>
                        )}
                        {scopeKind === 'session' && sessions.length === 0 && !projectLoading && projectError === null && (
                            <p className="recovery-panel__hint">{t('recovery.noSessions')}</p>
                        )}
                        {scopeKind === 'sessionTree' && sessions.length === 0 && !projectLoading && projectError === null && (
                            <p className="recovery-panel__hint">{t('recovery.noSessions')}</p>
                        )}
                    </form>

                    {projectError !== null && (
                        <div className="recovery-alert" role="alert">
                            <div>
                                <strong>{t('recovery.projectErrorTitle')}</strong>
                                <p>{projectError}</p>
                            </div>
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={() => {
                                    if (projectId !== null) {
                                        void loadProjectBundle(projectId);
                                    }
                                }}
                            >
                                {t('recovery.reload')}
                            </button>
                        </div>
                    )}

                    {status !== null && (
                        <section className="recovery-panel" aria-labelledby="recovery-status-title">
                            <div className="recovery-panel__header">
                                <h2 className="recovery-panel__title" id="recovery-status-title">
                                    {t('recovery.statusTitle')}
                                </h2>
                                <span
                                    className={`recovery-badge ${
                                        status.lockHeld ? 'recovery-badge--conflict' : 'recovery-badge--idempotent'
                                    }`}
                                >
                                    {status.lockHeld ? t('recovery.lockHeld') : t('recovery.lockFree')}
                                </span>
                            </div>
                            {status.lockHeld && status.lockHolderPid !== null && (
                                <p className="recovery-panel__hint">
                                    {`${t('recovery.lockHolder')}: pid ${status.lockHolderPid} · ${t('recovery.lockHeldFor')} ${formatLockAge(status.lockHolderAgeMs)}`}
                                </p>
                            )}
                            {status.lockHeld && status.lockHolderPid === null && (
                                <p className="recovery-panel__hint">{t('recovery.lockHolderUnknown')}</p>
                            )}
                            {lockHint !== null && (
                                <p className="recovery-panel__hint" role="status">
                                    {t(lockHint)}
                                </p>
                            )}
                            <div className="recovery-status-grid">
                                <dl className="recovery-status">
                                    {(
                                        [
                                            ['recovery.statusPlanned', status.planned],
                                            ['recovery.statusApplying', status.applying],
                                            ['recovery.statusApplied', status.applied],
                                            ['recovery.statusFailed', status.failed],
                                            ['recovery.statusRolledBack', status.rolledBack],
                                            ['recovery.statusTotal', status.total],
                                        ] as const
                                    ).map(([key, value]) => (
                                        <div key={key} className="recovery-status__item">
                                            <dt>{t(key)}</dt>
                                            <dd>{value}</dd>
                                        </div>
                                    ))}
                                </dl>
                                <div className="recovery-health">
                                    <HealthBar
                                        label={t('recovery.statusApplied')}
                                        value={status.total > 0 ? status.applied / status.total : null}
                                    />
                                    {status.latestChangeSetId !== null && (
                                        <p className="recovery-panel__hint">
                                            {t('recovery.planChangeSets')}: #{status.latestChangeSetId}
                                        </p>
                                    )}
                                </div>
                            </div>
                        </section>
                    )}

                    {plan !== null && (
                        <section className="recovery-panel" aria-labelledby="recovery-plan-title">
                            <div className="recovery-panel__header">
                                <h2 className="recovery-panel__title" id="recovery-plan-title">
                                    {t('recovery.planTitle')}
                                </h2>
                                <div className="review-actions">
                                    <span className="recovery-badge">
                                        {t(plan.direction === 'undo' ? 'recovery.directionUndo' : 'recovery.directionRedo')}
                                    </span>
                                    {plan.changeSetIds.length > 0 && (
                                        <Link
                                            className="recovery-button recovery-button--ghost"
                                            to={reviewTargetForChangeSet(plan.projectId, plan.changeSetIds[0]!)}
                                        >
                                            {t('recovery.reviewPlan')}
                                        </Link>
                                    )}
                                </div>
                            </div>

                            <dl className="recovery-meta">
                                <div>
                                    <dt>{t('recovery.planSummary')}</dt>
                                    <dd>{plan.summary}</dd>
                                </div>
                                <div>
                                    <dt>{t('recovery.planFingerprint')}</dt>
                                    <dd className="recovery-mono" title={plan.fingerprint}>
                                        {truncateFingerprint(plan.fingerprint)}
                                    </dd>
                                </div>
                                <div>
                                    <dt>{t('recovery.planChangeSets')}</dt>
                                    <dd>{plan.changeSetIds.length}</dd>
                                </div>
                                <div>
                                    <dt>{t('recovery.planActionable')}</dt>
                                    <dd>{plan.actionableCount}</dd>
                                </div>
                                <div>
                                    <dt>{t('recovery.planIdempotent')}</dt>
                                    <dd>{plan.idempotentCount}</dd>
                                </div>
                                <div>
                                    <dt>{t('recovery.scopeResolved')}</dt>
                                    <dd className="recovery-mono">
                                        {plan.resolvedScope.kind}
                                        {plan.resolvedScope.value !== null ? `: ${plan.resolvedScope.value}` : ''}
                                    </dd>
                                </div>
                            </dl>

                            {plan.files.length === 0 ? (
                                <div className="recovery-empty-card">
                                    <p>{t('recovery.planEmpty')}</p>
                                    <p className="recovery-panel__hint">{t('recovery.planEmptyHint')}</p>
                                </div>
                            ) : (
                                <div className="recovery-plan-layout">
                                    <div className="recovery-plan-files">
                                        <div className="recovery-plan-files__head">
                                            <h3 className="recovery-subtitle">{t('recovery.filesTitle')}</h3>
                                            <label className="recovery-file-search">
                                                <IconSearch size={14} />
                                                <input
                                                    type="search"
                                                    value={fileSearch}
                                                    placeholder={t('recovery.treeSearchPlaceholder')}
                                                    aria-label={t('recovery.treeSearchPlaceholder')}
                                                    onChange={(e) => setFileSearch(e.target.value)}
                                                />
                                            </label>
                                        </div>
                                        <ul className="recovery-file-list">
                                            {filteredPlanFiles.map((file) => {
                                                const selected = selectedFile?.path === file.path;
                                                const multiSelected = selectedPaths.has(file.path);
                                                const targetMode = formatTargetMode(file.targetMode);
                                                const modeBadge =
                                                    appliesTargetMode(file.action, file.isIdempotent) && targetMode.kind !== 'none'
                                                        ? targetMode.kind === 'legacy'
                                                            ? { label: t('recovery.modeLegacy'), hint: t('recovery.modeLegacyHint') }
                                                            : { label: targetMode.text, hint: t('recovery.modeHint') }
                                                        : null;
                                                return (
                                                    <li key={file.path}>
                                                        <div className={`recovery-file-row${selected ? ' recovery-file-row--selected' : ''}`}>
                                                            <input
                                                                type="checkbox"
                                                                className="recovery-file-row__check"
                                                                checked={multiSelected}
                                                                aria-label={file.path}
                                                                onChange={() => handleFileSelect(file.path, true)}
                                                            />
                                                            <button
                                                                type="button"
                                                                className={`recovery-file${selected ? ' recovery-file--selected' : ''}`}
                                                                aria-pressed={selected}
                                                                aria-controls="recovery-diff-panel"
                                                                onClick={() => handleFileSelect(file.path, false)}
                                                            >
                                                                <span className="recovery-file__path">{file.path}</span>
                                                                <span className={`recovery-badge recovery-badge--${statusClass(file.action)}`}>
                                                                    {t(ACTION_LABEL[file.action])}
                                                                </span>
                                                                {modeBadge !== null && (
                                                                    <span
                                                                        className="recovery-badge recovery-badge--mode"
                                                                        title={modeBadge.hint}
                                                                        aria-label={`${t('recovery.modeLabel')}: ${modeBadge.label}`}
                                                                    >
                                                                        {modeBadge.label}
                                                                    </span>
                                                                )}
                                                                {file.isIdempotent && (
                                                                    <span className="recovery-badge recovery-badge--idempotent">
                                                                        {t('recovery.fileIdempotent')}
                                                                    </span>
                                                                )}
                                                                {file.hasConflict && (
                                                                    <span className="recovery-badge recovery-badge--conflict">
                                                                        {t('recovery.fileConflict')}
                                                                    </span>
                                                                )}
                                                            </button>
                                                        </div>
                                                        {file.hasConflict && file.conflictReason !== null && (
                                                            <p className="recovery-file__reason">{file.conflictReason}</p>
                                                        )}
                                                    </li>
                                                );
                                            })}
                                        </ul>
                                    </div>

                                    <div className="recovery-diff-panel" id="recovery-diff-panel">
                                        <div className="recovery-diff-panel__head">
                                            <h3 className="recovery-subtitle">{t('recovery.diffTitle')}</h3>
                                            {selectedFile !== null && (
                                                <p className="recovery-panel__hint">
                                                    {t('recovery.selectedFile')}:{' '}
                                                    <span className="recovery-mono">{selectedFile.path}</span>
                                                </p>
                                            )}
                                        </div>
                                        {selectedFile !== null ? (
                                            <>
                                                <DiffView
                                                    files={diffFiles}
                                                    viewMode={diffViewMode}
                                                    onViewModeChange={setDiffViewMode}
                                                    selectedHunkIds={diffSelectedHunkIds}
                                                    onHunkSelectionChange={diffHasMergeHunks ? handleDiffHunkSelectionChange : undefined}
                                                    conflictReason={selectedFile.conflictReason}
                                                    previewState={direction === 'undo' ? 'before' : 'after'}
                                                />
                                                {selectedFile.merge !== null && selectedFile.merge.hunks.length > 0 && (
                                                    <div className="recovery-hunks">
                                                        <h4 className="recovery-subtitle">{t('recovery.hunksTitle')}</h4>
                                                        <p className="recovery-panel__hint">{t('recovery.hunksWarning')}</p>
                                                        <ul className="recovery-hunk-list">
                                                            {selectedFile.merge.hunks.map((hunk) => {
                                                                const checked = (
                                                                    hunkSelection[selectedFile.path] ??
                                                                    planHunkSelection[selectedFile.path] ??
                                                                    []
                                                                ).includes(hunk.index);
                                                                return (
                                                                    <li
                                                                        key={hunk.index}
                                                                        className={`recovery-hunk${hunk.safe ? '' : ' recovery-hunk--unsafe'}`}
                                                                    >
                                                                        <label className="recovery-check">
                                                                            <input
                                                                                type="checkbox"
                                                                                checked={hunk.safe && checked}
                                                                                disabled={!hunk.safe}
                                                                                onChange={() => toggleHunk(selectedFile.path, hunk.index)}
                                                                            />
                                                                            <span className="recovery-mono">{hunk.header}</span>
                                                                        </label>
                                                                        {!hunk.safe && (
                                                                            <p className="recovery-file__reason">
                                                                                {hunk.reason ?? t('recovery.hunkUnsafe')}
                                                                            </p>
                                                                        )}
                                                                    </li>
                                                                );
                                                            })}
                                                        </ul>
                                                        {hunkSelectionDirty && (
                                                            <p className="recovery-panel__hint" role="status">
                                                                {t('recovery.hunksDirty')}
                                                            </p>
                                                        )}
                                                        <button
                                                            type="button"
                                                            className="recovery-button recovery-button--ghost"
                                                            onClick={() => void handlePreview(hunkSelection)}
                                                            disabled={projectId === null || planning || applying}
                                                        >
                                                            {t('recovery.hunksPreview')}
                                                        </button>
                                                    </div>
                                                )}
                                            </>
                                        ) : (
                                            <p className="recovery-empty">{t('recovery.selectFileHint')}</p>
                                        )}
                                    </div>
                                </div>
                            )}

                            {plan.conflicts.length > 0 && (
                                <div className="recovery-conflicts">
                                    <h3 className="recovery-subtitle">{t('recovery.conflictsTitle')}</h3>
                                    <p className="recovery-panel__hint">{t('recovery.conflictsHint')}</p>
                                    {plan.conflicts.map((conflict, index) => (
                                        <ConflictField
                                            key={conflict.path}
                                            conflict={conflict}
                                            index={index}
                                            resolution={resolutions[conflict.path] ?? 'keep_current'}
                                            onChange={(resolution) => handleResolutionChange(conflict.path, resolution)}
                                        />
                                    ))}
                                    {restoreAnyway && (
                                        <>
                                            <p className="recovery-panel__hint">{t('recovery.conflictsGlobalHint')}</p>
                                            <label className="recovery-check">
                                                <input
                                                    type="checkbox"
                                                    checked={safetyAck}
                                                    onChange={(event) => {
                                                        setSafetyAck(event.target.checked);
                                                        setConfirmChecked(false);
                                                    }}
                                                />
                                                <span>{t('recovery.safetyAck')}</span>
                                            </label>
                                        </>
                                    )}
                                </div>
                            )}

                            <div className="recovery-confirm">
                                <label className="recovery-check">
                                    <input
                                        type="checkbox"
                                        checked={confirmChecked}
                                        onChange={(event) => setConfirmChecked(event.target.checked)}
                                    />
                                    <span>{t('recovery.confirmApply')}</span>
                                </label>
                                <div className="recovery-actions">
                                    <button
                                        type="button"
                                        className="recovery-button recovery-button--primary"
                                        disabled={applyDisabled}
                                        aria-busy={applying}
                                        onClick={() => void handleApply()}
                                    >
                                        {applying ? t('recovery.applying') : t('recovery.apply')}
                                    </button>
                                    {applyDisabled && (
                                        <span className="recovery-panel__hint">
                                            {abortSelected ? t('recovery.abortSelectedHint') : t('recovery.applyDisabledHint')}
                                        </span>
                                    )}
                                </div>
                            </div>
                        </section>
                    )}

                    {outcome !== null && (
                        <section className="recovery-panel" aria-labelledby="recovery-outcome-title">
                            <div className="recovery-panel__header">
                                <h2 className="recovery-panel__title" id="recovery-outcome-title">
                                    {t('recovery.outcomeTitle')}
                                </h2>
                                <span className={`recovery-badge recovery-badge--${statusClass(outcome.result)}`}>
                                    {t(APPLY_RESULT_LABEL[outcome.result])}
                                </span>
                            </div>
                            <dl className="recovery-meta">
                                <div>
                                    <dt>{t('recovery.outcomeResult')}</dt>
                                    <dd>{t(APPLY_RESULT_LABEL[outcome.result])}</dd>
                                </div>
                                <div>
                                    <dt>{t('recovery.outcomeOperation')}</dt>
                                    <dd className="recovery-mono">{outcome.operationId ?? t('recovery.outcomeNoOperation')}</dd>
                                </div>
                                {outcome.message !== '' && (
                                    <div>
                                        <dt>{t('recovery.outcomeMessage')}</dt>
                                        <dd>{outcome.message}</dd>
                                    </div>
                                )}
                            </dl>
                            <h3 className="recovery-subtitle">{t('recovery.filesTitle')}</h3>
                            {Object.keys(outcome.fileResults).length === 0 ? (
                                <p className="recovery-panel__hint">{t('recovery.outcomeNoFiles')}</p>
                            ) : (
                                <ul className="recovery-result-list">
                                    {Object.entries(outcome.fileResults).map(([path, result]) => {
                                        const recorded = outcome.conflicts.find((conflict) => conflict.path === path)?.reason ?? null;
                                        const reason = recorded ?? (result === 'skipped' ? t('recovery.outcomeSkippedHint') : null);
                                        return (
                                            <li key={path}>
                                                <span className="recovery-mono">{path}</span>
                                                <span className={`recovery-badge recovery-badge--${statusClass(result)}`}>
                                                    {t(FILE_RESULT_LABEL[result])}
                                                </span>
                                                {reason !== null && <span className="recovery-file__reason">{reason}</span>}
                                            </li>
                                        );
                                    })}
                                </ul>
                            )}
                            <h3 className="recovery-subtitle">{t('recovery.safetySnapshotsTitle')}</h3>
                            {outcome.safetySnapshotCount === 0 ? (
                                <p className="recovery-panel__hint">{t('recovery.safetySnapshotsNone')}</p>
                            ) : (
                                <ul className="recovery-result-list">
                                    {Object.entries(outcome.safetySnapshots).map(([path, hash]) => (
                                        <li key={path}>
                                            <span className="recovery-mono">{path}</span>
                                            <span className="recovery-mono">{truncateFingerprint(hash, 16)}</span>
                                        </li>
                                    ))}
                                </ul>
                            )}
                        </section>
                    )}

                    <section className="recovery-panel" aria-labelledby="recovery-history-title">
                        <h2 className="recovery-panel__title" id="recovery-history-title">
                            {t('recovery.historyTitle')}
                        </h2>
                        {projectLoading && bundleView === null ? (
                            <p className="recovery-empty" role="status">
                                {t('recovery.loading')}
                            </p>
                        ) : projectUnavailable ? (
                            <p className="recovery-empty" role="status">
                                {t('recovery.historyLoadFailed')}
                            </p>
                        ) : history.length === 0 ? (
                            <p className="recovery-empty" role="status">
                                {t('recovery.historyEmpty')}
                            </p>
                        ) : (
                            <div className="recovery-table-wrap">
                                <table className="recovery-table">
                                    <thead>
                                        <tr>
                                            <th scope="col">{t('recovery.historyId')}</th>
                                            <th scope="col">{t('recovery.historyKind')}</th>
                                            <th scope="col">{t('recovery.historyStatus')}</th>
                                            <th scope="col">{t('recovery.historyFiles')}</th>
                                            <th scope="col">{t('recovery.historyCreated')}</th>
                                            <th scope="col">{t('recovery.historyFinished')}</th>
                                            <th scope="col">{t('recovery.historyError')}</th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {history.map((operation) => (
                                            <tr key={operation.id}>
                                                <td className="recovery-mono">{operation.id}</td>
                                                <td>{t(KIND_LABEL[operation.kind])}</td>
                                                <td>
                                                    <span className={`recovery-badge recovery-badge--${statusClass(operation.status)}`}>
                                                        {t(STATUS_LABEL[operation.status])}
                                                    </span>
                                                </td>
                                                <td>{operation.fileCount}</td>
                                                <td>
                                                    <time dateTime={operation.createdAt}>
                                                        {formatTimestamp(operation.createdAt, locale)}
                                                    </time>
                                                </td>
                                                <td>
                                                    <time dateTime={operation.finishedAt ?? undefined}>
                                                        {formatTimestamp(operation.finishedAt, locale)}
                                                    </time>
                                                </td>
                                                <td className="recovery-table__error" title={operation.errorMessage ?? ''}>
                                                    {errorExcerpt(operation.errorMessage)}
                                                </td>
                                            </tr>
                                        ))}
                                    </tbody>
                                </table>
                            </div>
                        )}
                    </section>

                    <section className="recovery-panel" aria-labelledby="recovery-crash-title">
                        <div className="recovery-panel__header">
                            <h2 className="recovery-panel__title" id="recovery-crash-title">
                                {t('recovery.crashTitle')}
                            </h2>
                            <button
                                type="button"
                                className="recovery-button"
                                disabled={crashing}
                                aria-busy={crashing}
                                onClick={() => void handleCrashRecover()}
                            >
                                {crashing ? t('recovery.crashRecovering') : t('recovery.crashRecover')}
                            </button>
                        </div>
                        <p className="recovery-panel__hint">{t('recovery.crashHint')}</p>
                        {crashResult !== null &&
                            (crashResult.length === 0 ? (
                                <p className="recovery-empty">{t('recovery.crashEmpty')}</p>
                            ) : (
                                <>
                                    <p className="recovery-notice" role="status">
                                        {`${crashResult.length} ${t('recovery.crashRecovered')}`}
                                    </p>
                                    <ul className="recovery-result-list">
                                        {crashResult.map((operation) => (
                                            <li key={operation.id}>
                                                <span className="recovery-mono">#{operation.id}</span>
                                                <span className={`recovery-badge recovery-badge--${statusClass(operation.status)}`}>
                                                    {t(STATUS_LABEL[operation.status])}
                                                </span>
                                                <span>
                                                    {operation.fileCount} {t('recovery.historyFiles')}
                                                </span>
                                            </li>
                                        ))}
                                    </ul>
                                </>
                            ))}
                    </section>
                </>
            )}
        </section>
    );
}

interface ConflictFieldProps {
    conflict: RecoveryPlanConflictDto;
    index: number;
    resolution: ConflictResolution;
    onChange: (resolution: ConflictResolution) => void;
}

function ConflictField({ conflict, index, resolution, onChange }: ConflictFieldProps) {
    const { t } = useI18n();
    const groupName = `recovery-conflict-${index}`;
    const allowsRestoreAnyway = conflict.options.includes('restore_anyway');
    const allowsAbort = conflict.options.includes('abort');

    return (
        <fieldset className="recovery-conflict">
            <legend className="recovery-conflict__path">{conflict.path}</legend>
            <p className="recovery-conflict__reason">{conflict.reason}</p>
            <label className="recovery-check">
                <input
                    type="radio"
                    name={groupName}
                    value="keep_current"
                    checked={resolution === 'keep_current'}
                    onChange={() => onChange('keep_current')}
                />
                <span>{t('recovery.conflictKeepCurrent')}</span>
            </label>
            {allowsRestoreAnyway && (
                <label className="recovery-check">
                    <input
                        type="radio"
                        name={groupName}
                        value="restore_anyway"
                        checked={resolution === 'restore_anyway'}
                        onChange={() => onChange('restore_anyway')}
                    />
                    <span>{t('recovery.conflictRestoreAnyway')}</span>
                </label>
            )}
            {allowsAbort && (
                <label className="recovery-check">
                    <input
                        type="radio"
                        name={groupName}
                        value="abort"
                        checked={resolution === 'abort'}
                        onChange={() => onChange('abort')}
                    />
                    <span>{t('recovery.conflictAbort')}</span>
                </label>
            )}
        </fieldset>
    );
}
