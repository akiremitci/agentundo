/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: DashboardPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Dashboard overview of workspace metrics, recorded activity and recovery readiness
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';

import {
    BarChart,
    BreakdownChart,
    ChartCard,
    ChartNote,
    TrendChart,
    type ChartPoint,
} from '../components/charts';
import { DashboardMetric } from '../components/dashboard/DashboardMetric';
import { DashboardPanel } from '../components/dashboard/DashboardPanel';
import { activitySeries, fileCompositionSlices } from '../components/dashboard/dashboardSeries';
import {
    IconActivity,
    IconHistory,
    IconProjects,
    IconRecovery,
    IconRefresh,
    IconReview,
} from '../components/icons';
import { Badge, Button, EmptyState, Field, PageHeader, Select, Skeleton } from '../components/ui';
import { useI18n, type TranslationKey } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    ActivityEntryDto,
    ProjectSummary,
    RecoveryOperationDto,
    RecoveryOperationKind,
    RecoveryOperationStatus,
    RecoverySessionDto,
    RecoveryStatusDto,
} from '../ipc/types';
import { activityCounts } from './activityModel';
import {
    DASHBOARD_HISTORY_LIMIT,
    dashboardActivityRequest,
    pickDashboardProject,
    previewRows,
    recoveryRouteForProject,
    recoveryStatusCounts,
} from './dashboardModel';
import { formatTimestamp } from './recoveryModel';

/** Translation key of every journaled operation kind. */
const OPERATION_KIND_LABEL: Readonly<Record<RecoveryOperationKind, TranslationKey>> = {
    undo: 'recovery.kindUndo',
    redo: 'recovery.kindRedo',
};

/** Translation key of every journaled operation status. */
const OPERATION_STATUS_LABEL: Readonly<Record<RecoveryOperationStatus, TranslationKey>> = {
    planned: 'recovery.statusPlanned',
    applying: 'recovery.statusApplying',
    applied: 'recovery.statusApplied',
    failed: 'recovery.statusFailed',
    rolled_back: 'recovery.statusRolledBack',
};

/** Badge tone of every journaled operation status. */
const OPERATION_STATUS_TONE: Readonly<
    Record<RecoveryOperationStatus, 'neutral' | 'info' | 'success' | 'warning' | 'danger'>
> = {
    planned: 'neutral',
    applying: 'info',
    applied: 'success',
    failed: 'danger',
    rolled_back: 'warning',
};

/** Badge tone of every recorded file change kind. */
const ACTIVITY_COUNT_TONE: Readonly<
    Record<'created' | 'modified' | 'deleted', 'success' | 'accent' | 'danger'>
> = {
    created: 'success',
    modified: 'accent',
    deleted: 'danger',
};

/**
 * Cross-project activity summary state.
 *
 * The overview is not bound to one project, so one payload covers the whole
 * widget: the total comes from the backend and the entries are only the newest
 * window it returned.
 */
interface ActivityViewState {
    /** Entries of the newest page, newest first. */
    readonly entries: readonly ActivityEntryDto[];
    /** Number of recorded operations across every project. */
    readonly total: number;
    /** Agent names recorded on any session. */
    readonly agents: readonly string[];
    /** Whether the read is still in flight. */
    readonly loading: boolean;
    /** Readable backend failure, or `null`. */
    readonly error: string | null;
}

/**
 * Recovery summary state of one project.
 *
 * The identifier is stored next to the payload so a response can never be
 * rendered under a different project selection, even for a single frame.
 */
interface RecoveryViewState {
    /** Project the payload belongs to. */
    readonly projectId: number;
    /** Journal summary, or `null` while loading or after a failure. */
    readonly status: RecoveryStatusDto | null;
    /** Newest journaled operations, newest first. */
    readonly history: readonly RecoveryOperationDto[];
    /** Sessions that recorded changes in the project. */
    readonly sessions: readonly RecoverySessionDto[];
    /** Whether the read is still in flight. */
    readonly loading: boolean;
    /** Readable backend failure, or `null`. */
    readonly error: string | null;
}

/** Activity state before the first read settles. */
const INITIAL_ACTIVITY: ActivityViewState = {
    entries: [],
    total: 0,
    agents: [],
    loading: true,
    error: null,
};

function messageOf(cause: unknown): string {
    if (cause instanceof Error) {
        return cause.message;
    }
    return String(cause);
}

/**
 * Compact created/modified/deleted badges of one activity entry.
 *
 * The sign is part of the text and the full label is announced by the screen
 * reader span, so the counts never depend on colour alone.
 */
function ActivityCountBadges({ entry }: { readonly entry: ActivityEntryDto }) {
    const { t } = useI18n();
    const counts = activityCounts(entry);

    if (counts.length === 0) {
        return (
            <span className="dashboard-latest__counts">
                <Badge tone="neutral">{t('activity.noFiles')}</Badge>
            </span>
        );
    }

    return (
        <span className="dashboard-latest__counts">
            {counts.map((count) => (
                <Badge
                    key={count.kind}
                    tone={ACTIVITY_COUNT_TONE[count.kind]}
                    className="dashboard-count"
                    title={`${count.count} ${t(count.labelKey)}`}
                >
                    <span aria-hidden="true">{`${count.sign}${count.count}`}</span>
                    <span className="sr-only">{`${count.count} ${t(count.labelKey)}`}</span>
                </Badge>
            ))}
        </span>
    );
}

/** One journaled operation row: time, identifier, kind and lifecycle status. */
function RecoveryOperationRow({ operation }: { readonly operation: RecoveryOperationDto }) {
    const { t, locale } = useI18n();

    return (
        <li className="dashboard-latest__item">
            <time className="dashboard-latest__time" dateTime={operation.createdAt}>
                {formatTimestamp(operation.createdAt, locale)}
            </time>
            <span className="dashboard-mono">{`#${operation.id}`}</span>
            <span>{t(OPERATION_KIND_LABEL[operation.kind])}</span>
            <Badge tone={OPERATION_STATUS_TONE[operation.status]}>
                {t(OPERATION_STATUS_LABEL[operation.status])}
            </Badge>
        </li>
    );
}

/** Placeholder that keeps a panel footprint while its read is in flight. */
function PanelSkeleton({ label, lines }: { readonly label: string; readonly lines: number }) {
    return (
        <div className="dashboard-panel__loading" role="status" aria-busy="true">
            <span className="sr-only">{label}</span>
            <Skeleton variant="text" lines={lines} />
        </div>
    );
}

/** Dashboard overview screen. */
export function DashboardPage() {
    const { t, locale } = useI18n();

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [projectsLoading, setProjectsLoading] = useState(true);
    const [projectsError, setProjectsError] = useState<string | null>(null);

    const [activity, setActivity] = useState<ActivityViewState>(INITIAL_ACTIVITY);
    const [projectId, setProjectId] = useState<number | null>(null);
    const [recovery, setRecovery] = useState<RecoveryViewState | null>(null);
    /**
     * Counter of completed registry reads.
     *
     * A refresh must re-read the journal even when the selection survives it,
     * and the journal read is driven by the effect on `projectId`. Bumping this
     * counter in the same update as the selection makes that effect re-run
     * exactly once per registry read, and never for a project that is not
     * selected any more.
     */
    const [recoveryEpoch, setRecoveryEpoch] = useState(0);
    /** Set while a user-triggered refresh runs, so the button can report it. */
    const [refreshing, setRefreshing] = useState(false);

    /**
     * Monotonic token of the newest registry read.
     *
     * A refresh must discard the response of an older, slower read, otherwise
     * that read could repopulate the widget with a superseded project list.
     */
    const projectsRequestRef = useRef(0);
    /** Monotonic token of the newest activity read. */
    const activityRequestRef = useRef(0);
    /** Monotonic token of the newest recovery read. */
    const recoveryRequestRef = useRef(0);
    /**
     * Currently selected project, readable from the loaders.
     *
     * `loadProjects` decides whether the selection survives a refresh, and the
     * stale branches must report the current value instead of a state variable
     * captured when the read started.
     */
    const projectIdRef = useRef<number | null>(null);

    const loadProjects = useCallback(async (): Promise<number | null> => {
        const request = projectsRequestRef.current + 1;
        projectsRequestRef.current = request;
        setProjectsLoading(true);
        setProjectsError(null);
        try {
            const list = await ipc.listProjects();
            if (projectsRequestRef.current !== request) {
                return projectIdRef.current;
            }
            setProjects(list);
            const next = pickDashboardProject(list, projectIdRef.current);
            projectIdRef.current = next;
            // The selection and the epoch change in one update, so the recovery
            // effect runs once for `next` instead of once per state variable.
            setProjectId(next);
            setRecoveryEpoch((current) => current + 1);
            return next;
        } catch (cause) {
            if (projectsRequestRef.current !== request) {
                return projectIdRef.current;
            }
            // The previous list is kept: a failed refresh must not make already
            // read projects disappear. The widget reports the failure on top.
            setProjectsError(messageOf(cause));
            return projectIdRef.current;
        } finally {
            if (projectsRequestRef.current === request) {
                setProjectsLoading(false);
            }
        }
    }, []);

    const loadActivity = useCallback(async () => {
        const request = activityRequestRef.current + 1;
        activityRequestRef.current = request;
        setActivity((current) => ({ ...current, loading: true, error: null }));
        try {
            const [page, agents] = await Promise.all([
                ipc.activityPage(dashboardActivityRequest()),
                ipc.activityAgents(null),
            ]);
            if (activityRequestRef.current !== request) {
                return;
            }
            setActivity({
                entries: page.entries,
                total: page.total,
                agents,
                loading: false,
                error: null,
            });
        } catch (cause) {
            if (activityRequestRef.current !== request) {
                return;
            }
            // A failed read must not masquerade as an empty history.
            setActivity({
                entries: [],
                total: 0,
                agents: [],
                loading: false,
                error: messageOf(cause),
            });
        }
    }, []);

    const loadRecovery = useCallback(async (id: number) => {
        const request = recoveryRequestRef.current + 1;
        recoveryRequestRef.current = request;
        setRecovery({
            projectId: id,
            status: null,
            history: [],
            sessions: [],
            loading: true,
            error: null,
        });
        try {
            const [status, history, sessions] = await Promise.all([
                ipc.recoveryStatus(id),
                ipc.recoveryHistory(id, DASHBOARD_HISTORY_LIMIT),
                ipc.recoverySessions(id),
            ]);
            if (recoveryRequestRef.current !== request) {
                return;
            }
            setRecovery({
                projectId: id,
                status,
                history,
                sessions,
                loading: false,
                error: null,
            });
        } catch (cause) {
            if (recoveryRequestRef.current !== request) {
                return;
            }
            setRecovery({
                projectId: id,
                status: null,
                history: [],
                sessions: [],
                loading: false,
                error: messageOf(cause),
            });
        }
    }, []);

    /**
     * Reads the journal of the selected project.
     *
     * Every selection change and every completed registry read (through
     * `recoveryEpoch`) starts exactly one read for the project that is selected
     * at that moment. Because the read is issued from the committed selection
     * instead of from the code path that changed it, no read can ever be issued
     * for a previous selection, and the widget always ends on the payload of the
     * project it shows.
     */
    useEffect(() => {
        if (projectId === null) {
            // Nothing to describe: invalidate any in-flight journal read so it
            // cannot repopulate the widget for a project that is gone.
            recoveryRequestRef.current += 1;
            setRecovery(null);
            return;
        }
        void loadRecovery(projectId);
    }, [projectId, recoveryEpoch, loadRecovery]);

    /**
     * Re-reads the registry and the activity summary.
     *
     * The journal read is deliberately not dispatched here: it follows the
     * selection through the effect above, so it cannot be issued for a project
     * the selection no longer points at, and it starts as soon as the registry
     * read settles instead of waiting for the activity read. The activity read
     * is independent and runs in the same round trip.
     */
    const refreshAll = useCallback(async () => {
        await Promise.all([loadProjects(), loadActivity()]);
    }, [loadActivity, loadProjects]);

    useEffect(() => {
        void refreshAll();
    }, [refreshAll]);

    const handleRefresh = async () => {
        setRefreshing(true);
        try {
            await refreshAll();
        } finally {
            setRefreshing(false);
        }
    };

    const handleProjectChange = (value: string) => {
        const next = Number(value);
        if (!Number.isInteger(next) || next <= 0) {
            return;
        }
        // The journal read follows `projectId` through the effect above, so the
        // selection is the only thing to update here.
        projectIdRef.current = next;
        setProjectId(next);
    };

    const projectNames = new Map(projects.map((project) => [project.id, project.name]));
    const projectLabel = (id: number): string => projectNames.get(id) ?? `#${id}`;
    const selectedProject =
        projectId === null ? null : (projects.find((project) => project.id === projectId) ?? null);

    // A payload is only usable for the project it was read for. A missing view
    // for a selected project means the read driven by the effect above is
    // scheduled or in flight, so showing the loader is accurate rather than a
    // dead end: no code path changes the selection without dispatching a read.
    const recoveryView =
        projectId !== null && recovery !== null && recovery.projectId === projectId
            ? recovery
            : null;
    const recoveryStatus = recoveryView?.status ?? null;
    const recoveryHistory = recoveryView?.history ?? [];
    const recoveryLoading =
        projectId !== null && (recoveryView === null || recoveryView.loading);

    /**
     * Whether the registry read failed without a previously read list to show.
     *
     * The failure is reported instead of the empty state, so a failed read can
     * never masquerade as an empty registry.
     */
    const projectsUnavailable = projectsError !== null && projects.length === 0;

    const activityPreview = previewRows(activity.entries);
    const recoveryPreview = previewRows(recoveryHistory);
    /** Whether the activity widget holds more operations than it lists. */
    const activityHasMore =
        activityPreview.length > 0 && activity.total > activityPreview.length;

    // Every chart point is a count of recorded change sets and of the files they
    // recorded; nothing is estimated. The composition answers a different
    // question from the trend, so both read the same loaded window.
    const trend = activitySeries(activity.entries, locale);
    const composition = fileCompositionSlices(activity.entries, t);
    const statusCounts = recoveryStatus === null ? [] : recoveryStatusCounts(recoveryStatus);
    const journalPoints: readonly ChartPoint[] = statusCounts
        .filter((counter) => counter.labelKey !== 'recovery.statusTotal')
        .map((counter) => ({
            label: t(counter.labelKey),
            values: { count: counter.value },
        }));
    const latestActivity = activityPreview[0];
    const trendScope =
        trend.points.length > 0
            ? t('dashboard.trendScope')
                  .replace('{loaded}', String(activityPreview.length))
                  .replace('{total}', String(activity.total))
            : null;

    return (
        <section className="dashboard" aria-labelledby="dashboard-title">
            <PageHeader
                id="dashboard-title"
                eyebrow={t('dashboard.eyebrow')}
                title={t('sections.dashboard.title')}
                description={t('sections.dashboard.description')}
                actions={
                    <Button
                        variant="secondary"
                        icon={<IconRefresh size={16} />}
                        loading={refreshing}
                        onClick={() => void handleRefresh()}
                    >
                        {refreshing ? t('dashboard.refreshing') : t('dashboard.refresh')}
                    </Button>
                }
            />

            {!isTauriRuntime() && (
                <p className="dashboard__note" role="note">
                    {t('dashboard.browserPreviewNote')}
                </p>
            )}

            <section className="dashboard__metrics" aria-label={t('dashboard.metricsLabel')}>
                <DashboardMetric
                    label={t('dashboard.metricsProjects')}
                    value={projects.length}
                    icon={<IconProjects size={16} />}
                    loading={projectsLoading}
                    secondary={projects[0]?.name ?? t('dashboard.metricsNone')}
                />
                <DashboardMetric
                    label={t('dashboard.metricsOperations')}
                    value={activity.total}
                    icon={<IconActivity size={16} />}
                    loading={activity.loading}
                    secondary={
                        activity.error !== null
                            ? t('dashboard.metricsUnavailable')
                            : latestActivity === undefined
                              ? t('dashboard.noRecords')
                              : `${t('dashboard.latestRecord')}: ${formatTimestamp(
                                    latestActivity.createdAt,
                                    locale,
                                )}`
                    }
                    sparkline={{
                        values: trend.operations,
                        label: t('dashboard.metricsOperations'),
                        tone: 'accent',
                    }}
                />
                <DashboardMetric
                    label={t('dashboard.agentsRecorded')}
                    value={activity.agents.length}
                    icon={<IconReview size={16} />}
                    loading={activity.loading}
                    secondary={
                        activity.error !== null
                            ? t('dashboard.metricsUnavailable')
                            : activity.agents.length === 0
                              ? t('dashboard.metricsNone')
                              : activity.agents.join(' · ')
                    }
                />
                <DashboardMetric
                    label={t('dashboard.metricsJournal')}
                    value={recoveryStatus?.total ?? 0}
                    icon={<IconRecovery size={16} />}
                    loading={projectsLoading || recoveryLoading}
                    secondary={
                        projects.length === 0
                            ? t('dashboard.metricsNoProject')
                            : recoveryStatus === null
                              ? t('dashboard.metricsUnavailable')
                              : t('dashboard.metricsApplied').replace(
                                    '{count}',
                                    String(recoveryStatus.applied),
                                )
                    }
                />
            </section>

            <div className="dashboard__charts">
                <ChartCard
                    className="dashboard__chart"
                    title={t('dashboard.trendTitle')}
                    subtitle={t('dashboard.trendHint')}
                    footer={
                        trendScope === null ? undefined : <ChartNote text={trendScope} />
                    }
                >
                    {activity.error !== null ? (
                        <ChartNote text={t('dashboard.chartUnavailable')} />
                    ) : (
                        <TrendChart
                            series={[
                                {
                                    id: 'operations',
                                    label: t('dashboard.seriesOperations'),
                                },
                                { id: 'files', label: t('dashboard.seriesFiles') },
                            ]}
                            points={trend.points}
                            variant="area"
                            height={220}
                            loading={activity.loading}
                        />
                    )}
                </ChartCard>

                <ChartCard
                    className="dashboard__chart"
                    title={t('dashboard.compositionTitle')}
                    subtitle={t('dashboard.compositionHint')}
                >
                    {activity.error !== null ? (
                        <ChartNote text={t('dashboard.chartUnavailable')} />
                    ) : (
                        <BreakdownChart
                            slices={composition}
                            height={220}
                            loading={activity.loading}
                        />
                    )}
                </ChartCard>
            </div>

            <div className="dashboard__panels">
                <DashboardPanel
                    id="dashboard-projects-title"
                    title={t('dashboard.projectsTitle')}
                    actions={
                        !projectsLoading && projects.length > 0 ? (
                            <Badge tone="neutral">
                                {`${projects.length} ${t('dashboard.projectsRegistered')}`}
                            </Badge>
                        ) : undefined
                    }
                >
                    {projectsError !== null && (
                        <div className="dashboard__alert" role="alert">
                            <div>
                                <strong>{t('dashboard.projectsErrorTitle')}</strong>
                                <p>{projectsError}</p>
                            </div>
                            <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => void loadProjects()}
                            >
                                {t('dashboard.retry')}
                            </Button>
                        </div>
                    )}

                    {projectsLoading ? (
                        <PanelSkeleton label={t('dashboard.projectsLoading')} lines={4} />
                    ) : projectsUnavailable ? null : projects.length === 0 ? (
                        <EmptyState
                            compact
                            icon={<IconProjects size={22} />}
                            title={t('dashboard.projectsEmpty')}
                            description={t('dashboard.projectsEmptyHint')}
                            action={
                                <Link className="au-btn au-btn--primary au-btn--md" to="/projects">
                                    {t('dashboard.openProjects')}
                                </Link>
                            }
                        />
                    ) : (
                        <>
                            <ul
                                className="dashboard-project-list"
                                aria-label={t('dashboard.projectsListLabel')}
                            >
                                {projects.map((project) => (
                                    <li key={project.id} className="dashboard-project-list__item">
                                        <span className="dashboard-project-list__name">
                                            {project.name}
                                        </span>
                                        <span
                                            className="dashboard-project-list__root"
                                            title={project.root}
                                        >
                                            {project.root}
                                        </span>
                                        <time
                                            className="dashboard-project-list__time"
                                            dateTime={project.createdAt}
                                        >
                                            {formatTimestamp(project.createdAt, locale)}
                                        </time>
                                    </li>
                                ))}
                            </ul>
                            <div className="dashboard-panel__footer">
                                <Link
                                    className="au-btn au-btn--secondary au-btn--sm"
                                    to="/projects"
                                >
                                    {t('dashboard.openProjects')}
                                </Link>
                            </div>
                        </>
                    )}
                </DashboardPanel>

                <DashboardPanel
                    id="dashboard-activity-title"
                    title={t('dashboard.activityTitle')}
                    actions={
                        !activity.loading && activity.error === null ? (
                            <Badge tone="neutral">
                                {`${activity.total} ${t('dashboard.operationsRecorded')}`}
                            </Badge>
                        ) : undefined
                    }
                >
                    {activity.loading ? (
                        <PanelSkeleton label={t('dashboard.activityLoading')} lines={5} />
                    ) : activity.error !== null ? (
                        <div className="dashboard__alert" role="alert">
                            <div>
                                <strong>{t('dashboard.activityErrorTitle')}</strong>
                                <p>{activity.error}</p>
                            </div>
                            <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => void loadActivity()}
                            >
                                {t('dashboard.retry')}
                            </Button>
                        </div>
                    ) : activityPreview.length === 0 ? (
                        <EmptyState
                            compact
                            icon={<IconHistory size={22} />}
                            title={t('dashboard.activityEmpty')}
                            description={t('dashboard.activityEmptyHint')}
                        />
                    ) : (
                        <>
                            <ul
                                className="dashboard-latest"
                                aria-label={t('dashboard.latestOperations')}
                            >
                                {activityPreview.map((entry) => (
                                    <li
                                        key={entry.changeSetId}
                                        className="dashboard-latest__item"
                                    >
                                        <time
                                            className="dashboard-latest__time"
                                            dateTime={entry.createdAt}
                                        >
                                            {formatTimestamp(entry.createdAt, locale)}
                                        </time>
                                        <span className="dashboard-latest__project">
                                            {projectLabel(entry.projectId)}
                                        </span>
                                        <span className="dashboard-latest__agent">
                                            {entry.agentName ?? t('activity.noAgent')}
                                        </span>
                                        <ActivityCountBadges entry={entry} />
                                    </li>
                                ))}
                            </ul>
                            {activityHasMore && (
                                <p className="dashboard-panel__note">
                                    {`${t('dashboard.showingNewest')} ${activityPreview.length} ${t(
                                        'dashboard.ofTotal',
                                    )} ${activity.total}`}
                                </p>
                            )}
                        </>
                    )}

                    <div className="dashboard-panel__footer">
                        <Link className="au-btn au-btn--secondary au-btn--sm" to="/activity">
                            {t('dashboard.openActivity')}
                        </Link>
                    </div>
                </DashboardPanel>

                <DashboardPanel
                    id="dashboard-recovery-title"
                    title={t('dashboard.recoveryTitle')}
                    actions={
                        recoveryStatus !== null ? (
                            <Badge
                                tone={recoveryStatus.lockHeld ? 'danger' : 'success'}
                            >
                                {recoveryStatus.lockHeld
                                    ? t('recovery.lockHeld')
                                    : t('recovery.lockFree')}
                            </Badge>
                        ) : undefined
                    }
                >
                    {projectsLoading && projects.length === 0 ? (
                        <PanelSkeleton label={t('dashboard.recoveryLoading')} lines={4} />
                    ) : projectsUnavailable ? null : projects.length === 0 ? (
                        <EmptyState
                            compact
                            icon={<IconRecovery size={22} />}
                            title={t('dashboard.recoveryNoProject')}
                            action={
                                <Link className="au-btn au-btn--primary au-btn--md" to="/projects">
                                    {t('dashboard.openProjects')}
                                </Link>
                            }
                        />
                    ) : (
                        <>
                            <Field label={t('dashboard.recoveryProjectLabel')}>
                                <Select
                                    value={projectId ?? ''}
                                    onChange={(event) =>
                                        handleProjectChange(event.target.value)
                                    }
                                >
                                    {projects.map((project) => (
                                        <option key={project.id} value={project.id}>
                                            {project.name}
                                        </option>
                                    ))}
                                </Select>
                            </Field>

                            {recoveryLoading ? (
                                <PanelSkeleton
                                    label={t('dashboard.recoveryLoading')}
                                    lines={4}
                                />
                            ) : recoveryView === null || recoveryView.error !== null ? (
                                <div className="dashboard__alert" role="alert">
                                    <div>
                                        <strong>{t('dashboard.recoveryErrorTitle')}</strong>
                                        <p>
                                            {recoveryView?.error ??
                                                t('dashboard.recoveryErrorHint')}
                                        </p>
                                    </div>
                                    <Button
                                        variant="ghost"
                                        size="sm"
                                        onClick={() => {
                                            if (projectId !== null) {
                                                void loadRecovery(projectId);
                                            }
                                        }}
                                    >
                                        {t('dashboard.retry')}
                                    </Button>
                                </div>
                            ) : recoveryStatus !== null ? (
                                <>
                                    <dl className="dashboard-facts">
                                        <div>
                                            <dt>{t('dashboard.recoveryRoot')}</dt>
                                            <dd
                                                className="dashboard-mono"
                                                title={selectedProject?.root ?? ''}
                                            >
                                                {selectedProject?.root ?? '—'}
                                            </dd>
                                        </div>
                                        <div>
                                            <dt>{t('dashboard.recoverySessions')}</dt>
                                            <dd>{recoveryView.sessions.length}</dd>
                                        </div>
                                        <div>
                                            <dt>{t('dashboard.recoveryChangeSet')}</dt>
                                            <dd className="dashboard-mono">
                                                {recoveryStatus.latestChangeSetId === null
                                                    ? '—'
                                                    : `#${recoveryStatus.latestChangeSetId}`}
                                            </dd>
                                        </div>
                                    </dl>

                                    <dl className="dashboard-journal">
                                        {statusCounts.map(({ labelKey, value }) => (
                                            <div key={labelKey} className="dashboard-journal__item">
                                                <dt>{t(labelKey)}</dt>
                                                <dd>{value}</dd>
                                            </div>
                                        ))}
                                    </dl>

                                    <h3 className="dashboard-panel__subtitle">
                                        {t('dashboard.journalTitle')}
                                    </h3>
                                    <BarChart
                                        series={[
                                            {
                                                id: 'count',
                                                label: t('dashboard.journalSeries'),
                                            },
                                        ]}
                                        points={journalPoints}
                                        height={180}
                                        legend={false}
                                    />

                                    {recoveryStatus.total === 0 ? (
                                        <p className="dashboard-panel__note">
                                            {t('dashboard.recoveryEmpty')}
                                        </p>
                                    ) : (
                                        <>
                                            <h3 className="dashboard-panel__subtitle">
                                                {t('dashboard.latestRecovery')}
                                            </h3>
                                            <ul
                                                className="dashboard-latest"
                                                aria-label={t('dashboard.latestRecovery')}
                                            >
                                                {recoveryPreview.map((operation) => (
                                                    <RecoveryOperationRow
                                                        key={operation.id}
                                                        operation={operation}
                                                    />
                                                ))}
                                            </ul>
                                            {recoveryStatus.total > recoveryPreview.length && (
                                                <p className="dashboard-panel__note">
                                                    {`${t(
                                                        'dashboard.showingNewest',
                                                    )} ${recoveryPreview.length} ${t(
                                                        'dashboard.ofTotal',
                                                    )} ${recoveryStatus.total}`}
                                                </p>
                                            )}
                                        </>
                                    )}
                                </>
                            ) : null}

                            <div className="dashboard-panel__footer">
                                <Link
                                    className="au-btn au-btn--secondary au-btn--sm"
                                    to={
                                        projectId === null
                                            ? '/recovery'
                                            : recoveryRouteForProject(projectId)
                                    }
                                >
                                    {t('dashboard.openRecovery')}
                                </Link>
                            </div>
                            <p className="dashboard-panel__note">
                                {t('dashboard.recoveryReadOnlyHint')}
                            </p>
                        </>
                    )}
                </DashboardPanel>
            </div>
        </section>
    );
}
