/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: RecoveryPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Recovery screen bound to the real recovery engine over Tauri IPC
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';

import { RecoveryTree } from '../components/RecoveryTree';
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
    parseDiffPreview,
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

/**
 * Journal payload of one project.
 *
 * The identifier is stored next to the payload so a response can never be
 * rendered under a different project selection, not even for a single frame:
 * the screen only reads a bundle whose project is still the selected one.
 */
interface ProjectBundle {
    /** Project the payload belongs to. */
    readonly projectId: number;
    /** Journal summary of the project. */
    readonly status: RecoveryStatusDto;
    /** Newest journaled operations, newest first. */
    readonly history: readonly RecoveryOperationDto[];
    /** Sessions that recorded changes in the project. */
    readonly sessions: readonly RecoverySessionDto[];
}

function messageOf(cause: unknown): string {
    if (cause instanceof Error) {
        return cause.message;
    }
    return String(cause);
}

/** Converts a status value into a CSS modifier. */
function statusClass(value: string): string {
    return value.replaceAll('_', '-');
}

/** Recovery screen. */
export function RecoveryPage() {
    const { t, locale } = useI18n();
    const [searchParams] = useSearchParams();
    /**
     * Prefill handed over by another screen, read once.
     *
     * The route only preselects a project and a scope; it never plans or applies
     * anything, so the user still reviews a fresh plan before any write. Reading
     * it once keeps a later registry refresh from overwriting the user's own
     * selection.
     */
    const [prefill] = useState(() => recoveryPrefillFromSearch(searchParams));
    /**
     * Whether the hand-over was already checked against the project registry.
     *
     * The check must run once, on the first successful registry read: a later
     * refresh must neither re-apply the prefill nor overwrite the scope the user
     * chose in the meantime.
     */
    const prefillCheckedRef = useRef(false);
    /** Set when the registry does not know the project the route named. */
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
    // A tree selection carries stored identities the text scope cannot express.
    // When set it replaces the text scope for the next plan and apply; the
    // fingerprint still binds the apply to the plan the user reviewed.
    const [treeScope, setTreeScope] = useState<RecoveryScopeRequestDto | null>(null);
    const [direction, setDirection] = useState<RecoveryDirection>('undo');

    const [plan, setPlan] = useState<RecoveryPlanDto | null>(null);
    const [selectedPath, setSelectedPath] = useState<string | null>(null);
    const [resolutions, setResolutions] = useState<Record<string, ConflictResolution>>({});
    const [safetyAck, setSafetyAck] = useState(false);
    const [confirmChecked, setConfirmChecked] = useState(false);
    const [planning, setPlanning] = useState(false);
    /**
     * Hunk selection the user is editing.
     *
     * It starts as the plan's own selection and only reaches the backend through
     * a new preview, so the fingerprint always describes what was reviewed.
     */
    const [hunkSelection, setHunkSelection] = useState<HunkSelectionMap>({});
    const [applying, setApplying] = useState(false);
    const [outcome, setOutcome] = useState<RecoveryApplyOutcomeDto | null>(null);
    const [crashing, setCrashing] = useState(false);
    const [crashResult, setCrashResult] = useState<readonly RecoveryOperationDto[] | null>(null);
    const [notice, setNotice] = useState<string | null>(null);
    const [error, setError] = useState<string | null>(null);
    /** Set when the backend refused the apply because the plan went stale. */
    const [stalePlan, setStalePlan] = useState(false);

    /**
     * Monotonic token of the newest registry read.
     *
     * The screen reads the registry on mount and on every refresh. A slower,
     * older read must not overwrite the list — and, through it, the hand-over
     * reconciliation — of the newest one.
     */
    const projectsRequestRef = useRef(0);
    /**
     * Monotonic token of the newest project journal read.
     *
     * Only the newest read may commit its payload or clear `projectLoading`.
     * A read for a project the selection already left is discarded, so a late
     * response can never render under another project nor leave a spinner.
     */
    const projectRequestRef = useRef(0);
    /**
     * Monotonic token of the newest plan preview.
     *
     * A preview is bound to the scope and direction it was started for: changing
     * either while it is in flight bumps this token, so the late plan is dropped
     * instead of appearing for a scope the user already left.
     */
    const planRequestRef = useRef(0);
    /** Monotonic token of the newest apply request. */
    const applyRequestRef = useRef(0);
    /**
     * Currently selected project, readable from an in-flight read.
     *
     * It is written synchronously by every code path that changes the selection,
     * so a response that resolves between the user's choice and the next render
     * already sees the new selection and is dropped.
     */
    const projectIdRef = useRef<number | null>(prefill.projectId);

    const scope: RecoveryScopeSelection = useMemo(
        () => ({ kind: scopeKind, value: scopeValue }),
        [scopeKind, scopeValue],
    );

    // A payload is only rendered for the project it was read for. A missing
    // view means the read is scheduled or in flight, so an empty journal below
    // is impossible while another project's data is on screen.
    const bundleView =
        projectId !== null && bundle !== null && bundle.projectId === projectId ? bundle : null;
    const status = bundleView?.status ?? null;
    const history = bundleView?.history ?? [];
    const sessions = bundleView?.sessions ?? [];
    const agents = useMemo(() => collectAgentNames(sessions), [sessions]);
    const restoreAnyway = hasRestoreAnyway(resolutions);
    const abortSelected = hasAbort(resolutions);
    /** Lock staleness hint, or `null` when the lock is free or healthy. */
    const lockHint = status === null ? null : lockLivenessHint(status);

    const resetPlan = useCallback(() => {
        // A selection change invalidates an in-flight preview: its plan belongs
        // to a scope that is gone, and it is the only other owner of the busy
        // flag. Releasing both here is what keeps the flag from sticking.
        planRequestRef.current += 1;
        setPlanning(false);
        setPlan(null);
        setOutcome(null);
        setResolutions({});
        setSafetyAck(false);
        setConfirmChecked(false);
        setSelectedPath(null);
        setCrashResult(null);
        setNotice(null);
        setStalePlan(false);
        setHunkSelection({});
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
                    // Keep the neutral project scope so the screen can never offer
                    // a session of a project the registry does not know.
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
            // The previous list is kept: a failed refresh must not make already
            // read projects disappear. The registry alert reports the failure.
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
            // A payload already read for this project stays on screen: a failed
            // refresh must not blank data the user is looking at.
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
            // Nothing to describe: invalidate any in-flight journal read so it
            // cannot repopulate the panels for a project that is gone, and take
            // over the busy flag so no spinner can outlive the selection.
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
        // The hand-over note describes a degraded state that the user has now
        // left: a project is chosen and the cleared scope is ready to plan.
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
            // The plan belongs to the scope, direction and project it was
            // requested for. If any of them changed while it was in flight, the
            // response describes a context the user already left.
            if (planRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setPlan(nextPlan);
            setHunkSelection(hunkSelectionFromPlan(nextPlan));
            setResolutions(defaultResolutions(nextPlan.conflicts));
            setSelectedPath(nextPlan.files.find((file) => file.diffPreview !== '')?.path ?? null);
            setConfirmChecked(false);
            setSafetyAck(false);
        } catch (cause) {
            if (planRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setPlan(null);
            setError(messageOf(cause));
        } finally {
            // The newest preview owns the busy flag; an invalidated one was
            // already released by `resetPlan`.
            if (planRequestRef.current === request) {
                setPlanning(false);
            }
        }
    };

    /** Toggles one hunk of the current selection; previewing applies it. */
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
            // The request is bound to the previewed plan: the backend refuses it
            // when the plan changed after review instead of trusting stale data.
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
            // The write is bound to the project it was started for. When the
            // selection moved on meanwhile, the outcome is not attached to the
            // new project; the operation, if it happened, is in that project's
            // journal and is visible after a refresh.
            if (applyRequestRef.current !== request || projectIdRef.current !== id) {
                return;
            }
            setOutcome(result);

            if (isStalePlanOutcome(result)) {
                // The reviewed plan is gone; clearing it forces a fresh preview
                // instead of letting the user retry the same stale request.
                setPlan(null);
                setResolutions({});
                setSafetyAck(false);
                setConfirmChecked(false);
                setSelectedPath(null);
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

    const selectedFile =
        plan?.files.find((file) => file.path === selectedPath) ?? plan?.files[0] ?? null;
    const previewDisabled =
        projectId === null ||
        planning ||
        applying ||
        (treeScope === null && !isScopeReady(scope)) ||
        projectLoading ||
        projectsLoading;
    /**
     * Whether the registry failed without any list to show.
     *
     * Such a failure is reported instead of the empty state, so a failed read
     * can never masquerade as an empty registry.
     */
    const projectsUnavailable = projectsError !== null && projects.length === 0;
    /** Whether the journal failed before any payload for this project arrived. */
    const projectUnavailable = projectError !== null && bundleView === null;
    const planHunkSelection = useMemo(() => hunkSelectionFromPlan(plan), [plan]);
    const hunkSelectionDirty =
        plan !== null && !sameHunkSelection(planHunkSelection, hunkSelection);
    const applyDisabled = !canApply({
        hasPlan: plan !== null,
        confirmChecked,
        hasRestoreAnyway: restoreAnyway,
        safetyAckChecked: safetyAck,
        abortSelected,
        pending: applying || planning,
        hunkSelectionDirty,
    });

    return (
        <section className="recovery" aria-labelledby="recovery-title">
            <span className="section__eyebrow">{t('recovery.eyebrow')}</span>
            <h1 className="section__title" id="recovery-title">
                {t('sections.recovery.title')}
            </h1>
            <p className="section__description">{t('sections.recovery.description')}</p>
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
                <p className="recovery-empty" role="status">
                    {t('recovery.loadingProjects')}
                </p>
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
                        <h2 className="recovery-panel__title" id="recovery-controls-title">
                            {t('recovery.controlsTitle')}
                        </h2>
                        <p className="recovery-panel__hint">{t('recovery.controlsHint')}</p>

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
                                        onChange={(event) =>
                                            handleScopeValueChange(event.target.value)
                                        }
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
                                        onChange={(event) =>
                                            handleScopeValueChange(event.target.value)
                                        }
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
                                        onChange={(event) =>
                                            handleScopeValueChange(event.target.value)
                                        }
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
                                        onChange={(event) =>
                                            handleScopeValueChange(event.target.value)
                                        }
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
                                        onChange={(event) =>
                                            handleScopeValueChange(event.target.value)
                                        }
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
                                        onChange={(event) =>
                                            handleScopeValueChange(event.target.value)
                                        }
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
                                                direction === value
                                                    ? ' recovery-toggle__option--active'
                                                    : ''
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
                                                {t(
                                                    value === 'undo'
                                                        ? 'recovery.directionUndo'
                                                        : 'recovery.directionRedo',
                                                )}
                                            </span>
                                        </label>
                                    ))}
                                </div>
                            </fieldset>
                        </div>

                        <RecoveryTree
                            projectId={projectId}
                            disabled={planning || applying}
                            onSelectionChange={handleTreeSelection}
                        />

                        {scopeKind === 'agent' &&
                            agents.length === 0 &&
                            !projectLoading &&
                            projectError === null && (
                                <p className="recovery-panel__hint">{t('recovery.noAgents')}</p>
                            )}
                        {scopeKind === 'session' &&
                            sessions.length === 0 &&
                            !projectLoading &&
                            projectError === null && (
                                <p className="recovery-panel__hint">{t('recovery.noSessions')}</p>
                            )}
                        {scopeKind === 'sessionTree' &&
                            sessions.length === 0 &&
                            !projectLoading &&
                            projectError === null && (
                                <p className="recovery-panel__hint">{t('recovery.noSessions')}</p>
                            )}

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
                                    // The registry is re-read with the journal: a
                                    // project registered elsewhere must show up
                                    // here without leaving the screen.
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
                                        status.lockHeld
                                            ? 'recovery-badge--conflict'
                                            : 'recovery-badge--idempotent'
                                    }`}
                                >
                                    {status.lockHeld ? t('recovery.lockHeld') : t('recovery.lockFree')}
                                </span>
                            </div>
                            {status.lockHeld && status.lockHolderPid !== null && (
                                <p className="recovery-panel__hint">
                                    {`${t('recovery.lockHolder')}: pid ${status.lockHolderPid} · ${t(
                                        'recovery.lockHeldFor',
                                    )} ${formatLockAge(status.lockHolderAgeMs)}`}
                                </p>
                            )}
                            {status.lockHeld && status.lockHolderPid === null && (
                                <p className="recovery-panel__hint">
                                    {t('recovery.lockHolderUnknown')}
                                </p>
                            )}
                            {lockHint !== null && (
                                <p className="recovery-panel__hint" role="status">
                                    {t(lockHint)}
                                </p>
                            )}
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
                                        {t(
                                            plan.direction === 'undo'
                                                ? 'recovery.directionUndo'
                                                : 'recovery.directionRedo',
                                        )}
                                    </span>
                                    {plan.changeSetIds.length > 0 && (
                                        <Link
                                            className="recovery-button recovery-button--ghost"
                                            to={reviewTargetForChangeSet(
                                                plan.projectId,
                                                plan.changeSetIds[0]!,
                                            )}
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
                                        {plan.resolvedScope.value !== null
                                            ? `: ${plan.resolvedScope.value}`
                                            : ''}
                                    </dd>
                                </div>
                            </dl>

                            {plan.files.length === 0 ? (
                                <div className="recovery-empty-card">
                                    <p>{t('recovery.planEmpty')}</p>
                                    <p className="recovery-panel__hint">
                                        {t('recovery.planEmptyHint')}
                                    </p>
                                </div>
                            ) : (
                                <div className="recovery-plan-grid">
                                    <div>
                                        <h3 className="recovery-subtitle">
                                            {t('recovery.filesTitle')}
                                        </h3>
                                        <ul className="recovery-file-list">
                                            {plan.files.map((file) => {
                                                const selected =
                                                    selectedFile?.path === file.path;
                                                // Formatting lives in the model helper;
                                                // the component only picks the locale text.
                                                const targetMode = formatTargetMode(
                                                    file.targetMode,
                                                );
                                                // A mode is shown only where the apply
                                                // step writes permission bits: restore
                                                // rows that are not already at target.
                                                const modeBadge =
                                                    appliesTargetMode(
                                                        file.action,
                                                        file.isIdempotent,
                                                    ) && targetMode.kind !== 'none'
                                                        ? targetMode.kind === 'legacy'
                                                            ? {
                                                                  label: t(
                                                                      'recovery.modeLegacy',
                                                                  ),
                                                                  hint: t(
                                                                      'recovery.modeLegacyHint',
                                                                  ),
                                                              }
                                                            : {
                                                                  label: targetMode.text,
                                                                  hint: t('recovery.modeHint'),
                                                              }
                                                        : null;
                                                return (
                                                    <li key={file.path}>
                                                        <button
                                                            type="button"
                                                            className={`recovery-file${
                                                                selected
                                                                    ? ' recovery-file--selected'
                                                                    : ''
                                                            }`}
                                                            aria-pressed={selected}
                                                            aria-controls="recovery-diff-panel"
                                                            onClick={() =>
                                                                setSelectedPath(file.path)
                                                            }
                                                        >
                                                            <span className="recovery-file__path">
                                                                {file.path}
                                                            </span>
                                                            <span
                                                                className={`recovery-badge recovery-badge--${statusClass(
                                                                    file.action,
                                                                )}`}
                                                            >
                                                                {t(ACTION_LABEL[file.action])}
                                                            </span>
                                                            {modeBadge !== null && (
                                                                <span
                                                                    className="recovery-badge recovery-badge--mode"
                                                                    title={modeBadge.hint}
                                                                    aria-label={`${t(
                                                                        'recovery.modeLabel',
                                                                    )}: ${modeBadge.label}`}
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
                                                        {file.hasConflict &&
                                                            file.conflictReason !== null && (
                                                                <p className="recovery-file__reason">
                                                                    {file.conflictReason}
                                                                </p>
                                                            )}
                                                    </li>
                                                );
                                            })}
                                        </ul>
                                    </div>

                                    <div className="recovery-diff-panel" id="recovery-diff-panel">
                                        <h3 className="recovery-subtitle">
                                            {t('recovery.diffTitle')}
                                        </h3>
                                        {selectedFile !== null ? (
                                            <>
                                                <p className="recovery-panel__hint">
                                                    {t('recovery.selectedFile')}:{' '}
                                                    <span className="recovery-mono">
                                                        {selectedFile.path}
                                                    </span>
                                                </p>
                                                {selectedFile.diffPreview.trim() !== '' ? (
                                                    <pre
                                                        className="recovery-diff"
                                                        tabIndex={0}
                                                        aria-label={t('recovery.diffTitle')}
                                                    >
                                                        {parseDiffPreview(
                                                            selectedFile.diffPreview,
                                                        ).map((line, index) => (
                                                            <span
                                                                key={`${index}-${line.kind}`}
                                                                className={`recovery-diff__line recovery-diff__line--${line.kind}`}
                                                            >
                                                                <span
                                                                    className="recovery-diff__number"
                                                                    aria-hidden="true"
                                                                >
                                                                    {index + 1}
                                                                </span>
                                                                {line.text}
                                                                {'\n'}
                                                            </span>
                                                        ))}
                                                    </pre>
                                                ) : (
                                                    <p className="recovery-empty">
                                                        {t('recovery.fileNoPreview')}
                                                    </p>
                                                )}
                                                {selectedFile.merge !== null &&
                                                    selectedFile.merge.hunks.length > 0 && (
                                                        <div className="recovery-hunks">
                                                            <h4 className="recovery-subtitle">
                                                                {t('recovery.hunksTitle')}
                                                            </h4>
                                                            <p className="recovery-panel__hint">
                                                                {t('recovery.hunksWarning')}
                                                            </p>
                                                            <ul className="recovery-hunk-list">
                                                                {selectedFile.merge.hunks.map(
                                                                    (hunk) => {
                                                                        const checked = (
                                                                            hunkSelection[
                                                                                selectedFile.path
                                                                            ] ??
                                                                            planHunkSelection[
                                                                                selectedFile.path
                                                                            ] ??
                                                                            []
                                                                        ).includes(hunk.index);
                                                                        return (
                                                                            <li
                                                                                key={hunk.index}
                                                                                className={`recovery-hunk${
                                                                                    hunk.safe
                                                                                        ? ''
                                                                                        : ' recovery-hunk--unsafe'
                                                                                }`}
                                                                            >
                                                                                <label className="recovery-check">
                                                                                    <input
                                                                                        type="checkbox"
                                                                                        checked={
                                                                                            hunk.safe &&
                                                                                            checked
                                                                                        }
                                                                                        disabled={
                                                                                            !hunk.safe
                                                                                        }
                                                                                        onChange={() =>
                                                                                            toggleHunk(
                                                                                                selectedFile.path,
                                                                                                hunk.index,
                                                                                            )
                                                                                        }
                                                                                    />
                                                                                    <span className="recovery-mono">
                                                                                        {
                                                                                            hunk.header
                                                                                        }
                                                                                    </span>
                                                                                </label>
                                                                                <pre className="recovery-hunk__diff">
                                                                                    {hunk.diff}
                                                                                </pre>
                                                                                {!hunk.safe && (
                                                                                    <p className="recovery-file__reason">
                                                                                        {hunk.reason ??
                                                                                            t(
                                                                                                'recovery.hunkUnsafe',
                                                                                            )}
                                                                                    </p>
                                                                                )}
                                                                            </li>
                                                                        );
                                                                    },
                                                                )}
                                                            </ul>
                                                            {hunkSelectionDirty && (
                                                                <p
                                                                    className="recovery-panel__hint"
                                                                    role="status"
                                                                >
                                                                    {t('recovery.hunksDirty')}
                                                                </p>
                                                            )}
                                                            <button
                                                                type="button"
                                                                className="recovery-button recovery-button--ghost"
                                                                onClick={() =>
                                                                    void handlePreview(
                                                                        hunkSelection,
                                                                    )
                                                                }
                                                                disabled={
                                                                    projectId === null ||
                                                                    planning ||
                                                                    applying
                                                                }
                                                            >
                                                                {t('recovery.hunksPreview')}
                                                            </button>
                                                        </div>
                                                    )}
                                            </>
                                        ) : (
                                            <p className="recovery-empty">
                                                {t('recovery.selectFileHint')}
                                            </p>
                                        )}
                                    </div>
                                </div>
                            )}

                            {plan.conflicts.length > 0 && (
                                <div className="recovery-conflicts">
                                    <h3 className="recovery-subtitle">
                                        {t('recovery.conflictsTitle')}
                                    </h3>
                                    <p className="recovery-panel__hint">
                                        {t('recovery.conflictsHint')}
                                    </p>
                                    {plan.conflicts.map((conflict, index) => (
                                        <ConflictField
                                            key={conflict.path}
                                            conflict={conflict}
                                            index={index}
                                            resolution={
                                                resolutions[conflict.path] ?? 'keep_current'
                                            }
                                            onChange={(resolution) =>
                                                handleResolutionChange(conflict.path, resolution)
                                            }
                                        />
                                    ))}
                                    {restoreAnyway && (
                                        <>
                                            <p className="recovery-panel__hint">
                                                {t('recovery.conflictsGlobalHint')}
                                            </p>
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
                                        onChange={(event) =>
                                            setConfirmChecked(event.target.checked)
                                        }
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
                                            {abortSelected
                                                ? t('recovery.abortSelectedHint')
                                                : t('recovery.applyDisabledHint')}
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
                                <span
                                    className={`recovery-badge recovery-badge--${statusClass(
                                        outcome.result,
                                    )}`}
                                >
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
                                    <dd className="recovery-mono">
                                        {outcome.operationId ?? t('recovery.outcomeNoOperation')}
                                    </dd>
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
                                <p className="recovery-panel__hint">
                                    {t('recovery.outcomeNoFiles')}
                                </p>
                            ) : (
                                <ul className="recovery-result-list">
                                    {Object.entries(outcome.fileResults).map(([path, result]) => {
                                        const recorded =
                                            outcome.conflicts.find(
                                                (conflict) => conflict.path === path,
                                            )?.reason ?? null;
                                        const reason =
                                            recorded ??
                                            (result === 'skipped'
                                                ? t('recovery.outcomeSkippedHint')
                                                : null);
                                        return (
                                            <li key={path}>
                                                <span className="recovery-mono">{path}</span>
                                                <span
                                                    className={`recovery-badge recovery-badge--${statusClass(
                                                        result,
                                                    )}`}
                                                >
                                                    {t(FILE_RESULT_LABEL[result])}
                                                </span>
                                                {reason !== null && (
                                                    <span className="recovery-file__reason">
                                                        {reason}
                                                    </span>
                                                )}
                                            </li>
                                        );
                                    })}
                                </ul>
                            )}
                            <h3 className="recovery-subtitle">
                                {t('recovery.safetySnapshotsTitle')}
                            </h3>
                            {outcome.safetySnapshotCount === 0 ? (
                                <p className="recovery-panel__hint">
                                    {t('recovery.safetySnapshotsNone')}
                                </p>
                            ) : (
                                <ul className="recovery-result-list">
                                    {Object.entries(outcome.safetySnapshots).map(
                                        ([path, hash]) => (
                                            <li key={path}>
                                                <span className="recovery-mono">{path}</span>
                                                <span className="recovery-mono">
                                                    {truncateFingerprint(hash, 16)}
                                                </span>
                                            </li>
                                        ),
                                    )}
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
                            // A failed read must not masquerade as an empty history.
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
                                                    <span
                                                        className={`recovery-badge recovery-badge--${statusClass(
                                                            operation.status,
                                                        )}`}
                                                    >
                                                        {t(STATUS_LABEL[operation.status])}
                                                    </span>
                                                </td>
                                                <td>{operation.fileCount}</td>
                                                <td>
                                                    <time dateTime={operation.createdAt}>
                                                        {formatTimestamp(
                                                            operation.createdAt,
                                                            locale,
                                                        )}
                                                    </time>
                                                </td>
                                                <td>
                                                    <time dateTime={operation.finishedAt ?? undefined}>
                                                        {formatTimestamp(
                                                            operation.finishedAt,
                                                            locale,
                                                        )}
                                                    </time>
                                                </td>
                                                <td
                                                    className="recovery-table__error"
                                                    title={operation.errorMessage ?? ''}
                                                >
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
                                                <span className="recovery-mono">
                                                    #{operation.id}
                                                </span>
                                                <span
                                                    className={`recovery-badge recovery-badge--${statusClass(
                                                        operation.status,
                                                    )}`}
                                                >
                                                    {t(STATUS_LABEL[operation.status])}
                                                </span>
                                                <span>
                                                    {operation.fileCount}{' '}
                                                    {t('recovery.historyFiles')}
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
