/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LiveMonitoringPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Live Monitoring command center: counters, agents, charts, stream, health
 */

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Link } from 'react-router-dom';

import { useI18n } from '../i18n';
import type { TranslationKey } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    LiveAgentDto,
    LiveDistributionDto,
    LiveEventDto,
    LiveSnapshotDto,
    LiveWindowKey,
    ProjectSummary,
} from '../ipc/types';
import { reviewTargetForAgent } from './aiReviewModel';
import {
    agentDisplayName,
    bucketValue,
    buildAgentGraph,
    compactNumber,
    eventMatchesFilter,
    eventRecoveryTarget,
    formatDuration,
    LIVE_WINDOWS,
    liveEventsRequest,
    liveRecoveryRoute,
    liveSnapshotRequest,
    liveWindowRange,
    mergeLiveEvents,
    type LiveAgentNode,
    type LiveChartMetric,
} from './liveModel';

/** Polling interval of the screen, matching the adapter cadence. */
const REFRESH_MS = 5_000;

function useEventKeys() {
    const { t } = useI18n();
    return useCallback(
        (kind: string): string => {
            switch (kind) {
                case 'tool.detected':
                    return t('live.eventToolDetected');
                case 'adapter.connected':
                    return t('live.eventAdapterConnected');
                case 'adapter.disconnected':
                    return t('live.eventAdapterDisconnected');
                case 'adapter.error':
                    return t('live.eventAdapterError');
                case 'agent.started':
                    return t('live.eventAgentStarted');
                case 'session.started':
                    return t('live.eventSessionStarted');
                case 'session.ended':
                    return t('live.eventSessionEnded');
                case 'task.started':
                    return t('live.eventTaskStarted');
                case 'task.completed':
                    return t('live.eventTaskCompleted');
                case 'task.failed':
                    return t('live.eventTaskFailed');
                case 'model.changed':
                    return t('live.eventModelChanged');
                case 'provider.changed':
                    return t('live.eventProviderChanged');
                case 'router.changed':
                    return t('live.eventRouterChanged');
                case 'execution_segment.started':
                    return t('live.eventSegmentStarted');
                case 'execution_segment.ended':
                    return t('live.eventSegmentEnded');
                case 'file.changed':
                    return t('live.eventFileChanged');
                case 'operation.recorded':
                    return t('live.eventOperationRecorded');
                case 'recovery.applied':
                    return t('live.eventRecoveryApplied');
                case 'recovery.conflict':
                    return t('live.eventRecoveryConflict');
                case 'watcher.state.changed':
                    return t('live.eventWatcherState');
                case 'run.state.changed':
                    return t('live.eventRunState');
                case 'usage.reported':
                    return t('live.eventUsageReported');
                default:
                    return t('live.eventOther');
            }
        },
        [t],
    );
}

/** All event kinds the stream can contain, in filter order. */
const EVENT_KIND_ORDER: readonly string[] = [
    'tool.detected',
    'adapter.connected',
    'adapter.disconnected',
    'adapter.error',
    'agent.started',
    'session.started',
    'session.ended',
    'task.started',
    'task.completed',
    'task.failed',
    'model.changed',
    'provider.changed',
    'router.changed',
    'execution_segment.started',
    'execution_segment.ended',
    'run.state.changed',
    'file.changed',
    'operation.recorded',
    'recovery.applied',
    'recovery.conflict',
    'usage.reported',
    'watcher.state.changed',
];

function messageOf(cause: unknown): string {
    return cause instanceof Error ? cause.message : String(cause);
}

interface CounterRow {
    readonly key: string;
    readonly labelKey: TranslationKey;
    readonly value: (counts: LiveSnapshotDto['counts'] | undefined) => number | undefined;
}

const COUNTER_ROWS: readonly CounterRow[] = [
    { key: 'monitored', labelKey: 'live.monitoredProjects', value: (counts) => counts?.monitoredProjects },
    { key: 'detected', labelKey: 'live.detectedTools', value: (counts) => counts?.detectedTools },
    { key: 'connected', labelKey: 'live.connectedTools', value: (counts) => counts?.connectedTools },
    { key: 'activeTools', labelKey: 'live.activeTools', value: (counts) => counts?.activeTools },
    { key: 'activeAgents', labelKey: 'live.activeAgents', value: (counts) => counts?.activeAgents },
    { key: 'activeSubagents', labelKey: 'live.activeSubagents', value: (counts) => counts?.activeSubagents },
    { key: 'activeModels', labelKey: 'live.activeModels', value: (counts) => counts?.activeModels },
    { key: 'activeSessions', labelKey: 'live.activeSessions', value: (counts) => counts?.activeSessions },
    { key: 'activeTasks', labelKey: 'live.activeTasks', value: (counts) => counts?.activeTasks },
    { key: 'changedFiles', labelKey: 'live.changedFiles', value: (counts) => counts?.changedFiles },
    { key: 'operations', labelKey: 'live.recordedOperations', value: (counts) => counts?.recordedOperations },
    { key: 'added', labelKey: 'live.linesAdded', value: (counts) => counts?.linesAdded },
    { key: 'removed', labelKey: 'live.linesRemoved', value: (counts) => counts?.linesRemoved },
    { key: 'switches', labelKey: 'live.modelSwitches', value: (counts) => counts?.modelSwitches },
    { key: 'conflicts', labelKey: 'live.recoveryConflicts', value: (counts) => counts?.recoveryConflicts },
];

function clockText(at: number): string {
    if (!Number.isFinite(at) || at <= 0) {
        return '—';
    }
    return new Date(at).toLocaleTimeString();
}

function agentStateKey(state: string): string {
    switch (state) {
        case 'working':
            return 'live.stateWorking';
        case 'waiting':
            return 'live.stateWaiting';
        case 'testing':
            return 'live.stateTesting';
        case 'reviewing':
            return 'live.stateReviewing';
        case 'completed':
            return 'live.stateCompleted';
        case 'error':
            return 'live.stateError';
        case 'last_observed':
            return 'live.stateLastObserved';
        default:
            return 'live.stateUnknown';
    }
}

/** One compact bar chart of the selected series metric. */
function SeriesChart({
    buckets,
    metric,
    label,
    valueSuffix,
    secondary,
    emptyLabel,
}: {
    readonly buckets: LiveSnapshotDto['series'];
    readonly metric: LiveChartMetric;
    readonly label: string;
    readonly valueSuffix: string;
    readonly secondary?: LiveChartMetric;
    readonly emptyLabel: string;
}) {
    const values = buckets.map((bucket) => bucketValue(bucket, metric));
    const secondaryValues = secondary
        ? buckets.map((bucket) => bucketValue(bucket, secondary))
        : [];
    const peak = Math.max(1, ...values, ...secondaryValues);
    const total = values.reduce((sum, value) => sum + value, 0);
    if (buckets.length === 0) {
        return (
            <figure className="live-chart">
                <figcaption>
                    {label} · <span className="live-chart__unit">{valueSuffix}</span>
                </figcaption>
                <p className="live-empty">{emptyLabel}</p>
            </figure>
        );
    }
    const width = 320;
    const height = 90;
    const step = buckets.length > 1 ? width / (buckets.length - 1) : width;
    const point = (value: number, index: number): string =>
        `${(index * step).toFixed(1)},${(height - (value / peak) * height).toFixed(1)}`;
    const primaryLine = values.map(point).join(' ');
    const secondaryLine = secondaryValues.map(point).join(' ');
    return (
        <figure className="live-chart">
            <figcaption>
                {label} · <span className="live-chart__unit">{valueSuffix}</span>
                <span className="live-chart__total">{compactNumber(total)}</span>
            </figcaption>
            <svg viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label} preserveAspectRatio="none">
                <polyline className="live-chart__line" points={primaryLine} />
                {secondary ? (
                    <polyline className="live-chart__line live-chart__line--muted" points={secondaryLine} />
                ) : null}
            </svg>
        </figure>
    );
}

/** One distribution list with proportional bars. */
function DistributionList({
    rows,
    label,
    metric,
    emptyLabel,
}: {
    readonly rows: readonly LiveDistributionDto[];
    readonly label: string;
    readonly metric: 'changeSets' | 'changedFiles' | 'tokens';
    readonly emptyLabel: string;
}) {
    const values = rows.map((row) =>
        metric === 'tokens' ? row.tokensInput + row.tokensOutput : row[metric],
    );
    const peak = Math.max(1, ...values);
    return (
        <section className="live-panel live-panel--small" aria-label={label}>
            <h3 className="live-panel__title">{label}</h3>
            {rows.length === 0 ? (
                <p className="live-empty">{emptyLabel}</p>
            ) : (
                <ul className="live-distribution">
                    {rows.map((row, index) => (
                        <li key={row.key}>
                            <span className="live-distribution__label">{row.label}</span>
                            <span className="live-distribution__track" aria-hidden="true">
                                <span
                                    className="live-distribution__bar"
                                    style={{ width: `${Math.max(2, ((values[index] ?? 0) / peak) * 100)}%` }}
                                />
                            </span>
                            <span className="live-distribution__value">{compactNumber(values[index] ?? 0)}</span>
                        </li>
                    ))}
                </ul>
            )}
        </section>
    );
}

/** Renders one agent card. */
function AgentCard({
    agent,
    children,
    depth,
}: {
    readonly agent: LiveAgentDto;
    readonly children?: ReactNode;
    readonly depth: number;
}) {
    const { t } = useI18n();
    const target = eventRecoveryTarget({
        id: 0,
        key: `agent:${agent.segmentId}`,
        kind: 'agent',
        projectId: agent.projectId,
        tool: agent.tool,
        agent: agent.agentName,
        provider: agent.provider,
        model: agent.model,
        router: agent.router,
        sessionId: agent.sessionId,
        changeSetId: null,
        agentId: agent.agentId,
        segmentId: agent.segmentId,
        at: agent.startedAt,
        observedAt: agent.startedAt,
        severity: 'info',
        message: null,
        source: 'recorded',
    });
    const route = liveRecoveryRoute(agent.projectId, target);
    return (
        <li className="live-agent" data-depth={depth > 0 ? depth : undefined}>
            <article
                className={agent.active ? 'live-card live-card--active' : 'live-card'}
                aria-label={agentDisplayName(agent)}
            >
                <header className="live-card__header">
                    <span className="live-card__tool">{agent.toolDisplay ?? agent.tool ?? '—'}</span>
                    <span className={agent.active ? 'live-state live-state--active' : 'live-state'}>
                        {agent.active && <span className="live-pulse" aria-hidden="true" />}
                        {t(agentStateKey(agent.state) as TranslationKey)}
                    </span>
                </header>
                <h3 className="live-card__name">{agentDisplayName(agent)}</h3>
                <dl className="live-card__facts">
                    <div>
                        <dt>{t('live.parentAgent')}</dt>
                        <dd>{agent.parentAgentId === null ? '—' : `#${agent.parentAgentId}`}</dd>
                    </div>
                    <div>
                        <dt>{t('live.currentModel')}</dt>
                        <dd>{agent.model ?? t('live.noModel')}</dd>
                    </div>
                    <div>
                        <dt>{t('live.provider')}</dt>
                        <dd>{agent.provider ?? t('live.noProvider')}</dd>
                    </div>
                    <div>
                        <dt>{t('live.router')}</dt>
                        <dd>{agent.router ?? t('live.noRouter')}</dd>
                    </div>
                    <div>
                        <dt>{t('live.requestedModel')}</dt>
                        <dd>{agent.requestedModel ?? t('live.notSupported')}</dd>
                    </div>
                    <div>
                        <dt>{t('live.currentTask')}</dt>
                        <dd>{agent.taskRef ?? t('live.noTask')}</dd>
                    </div>
                    <div>
                        <dt>{t('live.currentSession')}</dt>
                        <dd>#{agent.sessionId}</dd>
                    </div>
                    <div>
                        <dt>{t('live.segment')}</dt>
                        <dd>#{agent.segmentId}</dd>
                    </div>
                    <div>
                        <dt>{t('live.runtime')}</dt>
                        <dd>{formatDuration(agent.durationMs)}</dd>
                    </div>
                    <div>
                        <dt>{t('live.lastObserved')}</dt>
                        <dd>{clockText(agent.lastObservedAt ?? agent.startedAt)}</dd>
                    </div>
                    <div>
                        <dt>{t('live.changedFilesCard')}</dt>
                        <dd>{compactNumber(agent.changedFiles)}</dd>
                    </div>
                    <div>
                        <dt>{t('live.lineStats')}</dt>
                        <dd>
                            +{compactNumber(agent.insertions)} / −{compactNumber(agent.deletions)}
                        </dd>
                    </div>
                    <div>
                        <dt>{t('live.tokens')}</dt>
                        <dd>
                            {agent.tokensInput + agent.tokensOutput > 0
                                ? compactNumber(agent.tokensInput + agent.tokensOutput)
                                : t('live.tokensNotReported')}
                        </dd>
                    </div>
                </dl>
                {route !== null && (
                    <Link className="live-card__link" to={route}>
                        {t('live.viewRecovery')}
                    </Link>
                )}
                {agent.agentId !== null && (
                    <Link
                        className="live-card__link"
                        to={reviewTargetForAgent(agent.projectId, agent.agentId)}
                    >
                        {t('live.viewReview')}
                    </Link>
                )}
            </article>
            {children}
        </li>
    );
}

function AgentTree({ nodes, depth = 0 }: { readonly nodes: readonly LiveAgentNode[]; readonly depth?: number }) {
    return (
        <ul className="live-agents__list">
            {nodes.map((node) => (
                <AgentCard key={`${node.agent.agentId ?? node.agent.agentName}:${node.agent.segmentId}`} agent={node.agent} depth={depth}>
                    {node.children.length > 0 ? <AgentTree nodes={node.children} depth={depth + 1} /> : null}
                </AgentCard>
            ))}
        </ul>
    );
}

/** Live Monitoring screen. */
export function LiveMonitoringPage() {
    const { t } = useI18n();
    const eventLabel = useEventKeys();

    const sectionRef = useRef<HTMLElement | null>(null);
    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [projectId, setProjectId] = useState<number | null>(null);
    const [windowKey, setWindowKey] = useState<LiveWindowKey>('15m');
    const [tool, setTool] = useState('');
    const [agent, setAgent] = useState('');
    const [model, setModel] = useState('');
    const [provider, setProvider] = useState('');
    const [router, setRouter] = useState('');
    const [task, setTask] = useState('');
    const [eventType, setEventType] = useState('');

    const [snapshot, setSnapshot] = useState<LiveSnapshotDto | null>(null);
    const [events, setEvents] = useState<readonly LiveEventDto[]>([]);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const [streamPaused, setStreamPaused] = useState(false);
    const [fullscreen, setFullscreen] = useState(false);
    const [visible, setVisible] = useState(() => document.visibilityState !== 'hidden');

    const filter = useMemo(
        () => ({ tool, agent, model, provider, router, task }),
        [tool, agent, model, provider, router, task],
    );

    const sessionStart = useMemo(() => {
        if (snapshot === null || windowKey !== 'session') {
            return null;
        }
        const starts = snapshot.agents.map((card) => card.sessionStartedAt).filter((at) => at > 0);
        return starts.length === 0 ? null : Math.min(...starts);
    }, [snapshot, windowKey]);

    // Every read is monotonic: a response that belongs to an older window or
    // filter is discarded instead of overwriting the newer state.
    const requestRef = useRef(0);

    const refresh = useCallback(async () => {
        const token = requestRef.current + 1;
        requestRef.current = token;
        const currentRange = liveWindowRange(windowKey, Date.now(), sessionStart);
        try {
            const [next, page] = await Promise.all([
                ipc.liveSnapshot(liveSnapshotRequest(projectId, currentRange, filter)),
                ipc.liveEvents(
                    liveEventsRequest(
                        projectId,
                        currentRange,
                        filter,
                        eventType === '' ? [] : [eventType],
                    ),
                ),
            ]);
            if (requestRef.current !== token) {
                return;
            }
            setSnapshot(next);
            if (!streamPaused) {
                setEvents((current) =>
                    mergeLiveEvents(current, page.events).filter((event) =>
                        eventMatchesFilter(event, filter),
                    ),
                );
            }
            setError(null);
        } catch (cause) {
            if (requestRef.current === token) {
                setError(messageOf(cause));
            }
        } finally {
            if (requestRef.current === token) {
                setLoading(false);
            }
        }
    }, [projectId, windowKey, filter, eventType, sessionStart, streamPaused]);

    useEffect(() => {
        void ipc.listProjects().then(setProjects).catch(() => setProjects([]));
    }, []);

    useEffect(() => {
        if (!visible) {
            return;
        }
        void refresh();
        const timer = window.setInterval(() => {
            void refresh();
        }, REFRESH_MS);
        return () => window.clearInterval(timer);
    }, [refresh, visible]);

    // While the window is hidden the screen stops reading and animating; the
    // backend keeps recording. Reopening triggers one fresh snapshot.
    useEffect(() => {
        const onVisibility = () => setVisible(document.visibilityState !== 'hidden');
        document.addEventListener('visibilitychange', onVisibility);
        return () => document.removeEventListener('visibilitychange', onVisibility);
    }, []);

    useEffect(() => {
        const onFullscreen = () => setFullscreen(document.fullscreenElement !== null);
        document.addEventListener('fullscreenchange', onFullscreen);
        return () => document.removeEventListener('fullscreenchange', onFullscreen);
    }, []);

    const toggleFullscreen = useCallback(() => {
        if (document.fullscreenElement === null) {
            void sectionRef.current?.requestFullscreen?.();
        } else {
            void document.exitFullscreen?.();
        }
    }, []);

    const graph = useMemo(() => buildAgentGraph(snapshot?.agents ?? []), [snapshot]);
    const counts = snapshot?.counts;
    const charts = snapshot?.series ?? [];
    const noData =
        snapshot !== null &&
        counts !== undefined &&
        counts.changeSets === 0 &&
        counts.changedFiles === 0 &&
        graph.length === 0;

    const filterOptions = useMemo(() => {
        const cards = snapshot?.agents ?? [];
        const unique = (values: (string | null)[]): string[] =>
            [...new Set(values.filter((value): value is string => value !== null && value !== ''))].sort();
        return {
            tools: unique(cards.map((card) => card.tool)),
            agents: unique(cards.map((card) => card.agentName)),
            models: unique(cards.map((card) => card.model)),
            providers: unique(cards.map((card) => card.provider)),
            routers: unique(cards.map((card) => card.router)),
            tasks: unique(cards.map((card) => card.taskRef)),
        };
    }, [snapshot]);

    const activeFilters =
        projectId !== null ||
        tool !== '' ||
        agent !== '' ||
        model !== '' ||
        provider !== '' ||
        router !== '' ||
        task !== '' ||
        eventType !== '';

    const resetFilters = () => {
        setProjectId(null);
        setTool('');
        setAgent('');
        setModel('');
        setProvider('');
        setRouter('');
        setTask('');
        setEventType('');
    };

    const streamEvents = useMemo(
        () =>
            events.filter(
                (event) =>
                    (eventType === '' || event.kind === eventType) &&
                    eventMatchesFilter(event, filter),
            ),
        [events, eventType, filter],
    );

    return (
        <section className="live" aria-labelledby="live-title" ref={sectionRef}>
            <header className="live-hero">
                <div>
                    <span className="section__eyebrow">{t('live.eyebrow')}</span>
                    <h1 className="section__title" id="live-title">
                        {t('live.title')}
                    </h1>
                    <p className="section__description">{t('live.description')}</p>
                    <Link className="review-button review-button--ghost" to="/improvement">
                        {t('improvement.openLink')}
                    </Link>
                </div>
                <div className="live-hero__actions">
                    <span className={streamPaused ? 'live-pill live-pill--paused' : 'live-pill'}>
                        <span className="live-pulse" aria-hidden="true" />
                        {streamPaused ? t('live.paused') : t('live.live')}
                    </span>
                    <button type="button" className="recovery-button recovery-button--ghost" onClick={() => setStreamPaused((value) => !value)}>
                        {streamPaused ? t('live.resume') : t('live.pause')}
                    </button>
                    <button type="button" className="recovery-button recovery-button--ghost" onClick={toggleFullscreen}>
                        {fullscreen ? t('live.exitFullscreen') : t('live.fullscreen')}
                    </button>
                    <button type="button" className="recovery-button recovery-button--ghost" onClick={() => void refresh()}>
                        {t('live.refresh')}
                    </button>
                </div>
            </header>

            {!isTauriRuntime() && (
                <p className="recovery-note" role="note">
                    {t('live.browserPreview')}
                </p>
            )}

            {error !== null && (
                <div className="recovery-alert" role="alert">
                    <div>
                        <strong>{t('live.health')}</strong>
                        <p>{error}</p>
                    </div>
                    <button type="button" className="recovery-button recovery-button--ghost" onClick={() => setError(null)}>
                        {t('live.clearFilters')}
                    </button>
                </div>
            )}

            <div className="live-toolbar">
                <label className="recovery-field">
                    <span>{t('live.window')}</span>
                    <select value={windowKey} onChange={(event) => setWindowKey(event.target.value as LiveWindowKey)}>
                        {LIVE_WINDOWS.map((item) => (
                            <option key={item.key} value={item.key}>
                                {t(item.labelKey)}
                            </option>
                        ))}
                    </select>
                </label>
                <label className="recovery-field">
                    <span>{t('live.project')}</span>
                    <select
                        value={projectId ?? ''}
                        onChange={(event) => setProjectId(event.target.value === '' ? null : Number(event.target.value))}
                    >
                        <option value="">{t('live.allProjects')}</option>
                        {projects.map((project) => (
                            <option key={project.id} value={project.id}>
                                {project.name}
                            </option>
                        ))}
                    </select>
                </label>
                <label className="recovery-field">
                    <span>{t('live.tool')}</span>
                    <select value={tool} onChange={(event) => setTool(event.target.value)}>
                        <option value="">{t('live.allTools')}</option>
                        {filterOptions.tools.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </select>
                </label>
                <label className="recovery-field">
                    <span>{t('live.agent')}</span>
                    <select value={agent} onChange={(event) => setAgent(event.target.value)}>
                        <option value="">{t('live.allAgents')}</option>
                        {filterOptions.agents.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </select>
                </label>
                <label className="recovery-field">
                    <span>{t('live.model')}</span>
                    <select value={model} onChange={(event) => setModel(event.target.value)}>
                        <option value="">{t('live.allModels')}</option>
                        {filterOptions.models.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </select>
                </label>
                <label className="recovery-field">
                    <span>{t('live.provider')}</span>
                    <select value={provider} onChange={(event) => setProvider(event.target.value)}>
                        <option value="">{t('live.allProviders')}</option>
                        {filterOptions.providers.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </select>
                </label>
                <label className="recovery-field">
                    <span>{t('live.router')}</span>
                    <select value={router} onChange={(event) => setRouter(event.target.value)}>
                        <option value="">{t('live.allRouters')}</option>
                        {filterOptions.routers.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </select>
                </label>
                <label className="recovery-field">
                    <span>{t('live.task')}</span>
                    <select value={task} onChange={(event) => setTask(event.target.value)}>
                        <option value="">{t('live.allTasks')}</option>
                        {filterOptions.tasks.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                    </select>
                </label>
                <label className="recovery-field">
                    <span>{t('live.eventTypes')}</span>
                    <select value={eventType} onChange={(event) => setEventType(event.target.value)}>
                        <option value="">{t('live.allEvents')}</option>
                        {EVENT_KIND_ORDER.map((kind) => (
                            <option key={kind} value={kind}>
                                {eventLabel(kind)}
                            </option>
                        ))}
                    </select>
                </label>
                {activeFilters && (
                    <button type="button" className="recovery-button recovery-button--ghost" onClick={resetFilters}>
                        {t('live.clearFilters')}
                    </button>
                )}
            </div>
            <p className="live-scope">{t('live.scopeNote')}</p>

            {noData ? (
                <div className="live-empty-state">
                    <h2>{t('live.emptyTitle')}</h2>
                    <p>{t('live.emptyBody')}</p>
                    <Link className="recovery-button" to="/projects">
                        {t('live.emptyAction')}
                    </Link>
                </div>
            ) : (
                <>
                    <section className="live-panel" aria-label={t('live.counters')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.counters')}</h2>
                            <span className="live-panel__hint">{t('live.countersHint')}</span>
                        </div>
                        <div className="live-counters">
                            {COUNTER_ROWS.map((row) => (
                                <div className="live-counter" key={row.key}>
                                    <span className="live-counter__value">
                                        {loading && snapshot === null
                                            ? '—'
                                            : compactNumber(row.value(counts) ?? 0)}
                                    </span>
                                    <span className="live-counter__label">{t(row.labelKey)}</span>
                                </div>
                            ))}
                            <div className="live-counter">
                                <span className="live-counter__value">
                                    {counts?.tokenUsage.supported
                                        ? compactNumber(counts.tokenUsage.input + counts.tokenUsage.output)
                                        : t('live.tokensNotReported')}
                                </span>
                                <span className="live-counter__label">{t('live.tokenUsage')}</span>
                            </div>
                        </div>
                        {counts !== undefined && counts.incompleteLineStats > 0 && (
                            <p className="live-note">
                                {t('live.incompleteStats').replace('{count}', String(counts.incompleteLineStats))}
                            </p>
                        )}
                    </section>

                    <section className="live-panel" aria-label={t('live.agents')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.agents')}</h2>
                            <span className="live-panel__hint">{t('live.agentsHint')}</span>
                        </div>
                        {graph.length === 0 ? (
                            <div className="live-empty">
                                <strong>{t('live.noAgents')}</strong>
                                <p>{t('live.noAgentsBody')}</p>
                            </div>
                        ) : (
                            <div className="live-agents">
                                {graph.map((group) => (
                                    <section className="live-agents__group" key={group.tool} aria-label={group.label}>
                                        <header className="live-agents__group-head">
                                            <span className="live-tool-badge">{group.label}</span>
                                            <span className="live-agents__meta">
                                                {group.activeCount}/{group.agentCount}
                                            </span>
                                        </header>
                                        <AgentTree nodes={group.roots} />
                                    </section>
                                ))}
                            </div>
                        )}
                    </section>

                    <section className="live-panel" aria-label={t('live.charts')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.charts')}</h2>
                            <span className="live-panel__hint">{t('live.chartsHint')}</span>
                        </div>
                        <div className="live-charts">
                            <SeriesChart
                                buckets={charts}
                                metric="changedFiles"
                                label={t('live.fileActivity')}
                                valueSuffix={t('live.metricFiles')}
                                emptyLabel={t('live.noEvents')}
                            />
                            <SeriesChart
                                buckets={charts}
                                metric="insertions"
                                secondary="deletions"
                                label={t('live.linesOverTime')}
                                valueSuffix={t('live.metricLines')}
                                emptyLabel={t('live.noEvents')}
                            />
                            <SeriesChart
                                buckets={charts}
                                metric="operations"
                                label={t('live.operationActivity')}
                                valueSuffix={t('live.metricOperations')}
                                emptyLabel={t('live.noEvents')}
                            />
                            {counts?.tokenUsage.supported ? (
                                <SeriesChart
                                    buckets={charts}
                                    metric="tokens"
                                    label={t('live.tokenChart')}
                                    valueSuffix={t('live.metricTokens')}
                                    emptyLabel={t('live.tokensNotReported')}
                                />
                            ) : null}
                        </div>

                        <div className="live-distributions">
                            <DistributionList
                                rows={snapshot?.tools ?? []}
                                label={t('live.toolDistribution')}
                                metric="changeSets"
                                emptyLabel={t('live.noEvents')}
                            />
                            <DistributionList
                                rows={snapshot?.agentDistribution ?? []}
                                label={t('live.agentDistribution')}
                                metric="changeSets"
                                emptyLabel={t('live.noAgents')}
                            />
                            <DistributionList
                                rows={snapshot?.modelDistribution ?? []}
                                label={t('live.modelDistributionTokens')}
                                metric="tokens"
                                emptyLabel={t('live.noModel')}
                            />
                        </div>

                        <div className="live-switches">
                            <h3 className="live-panel__title">{t('live.modelSwitchTimeline')}</h3>
                            {(snapshot?.modelSwitches.length ?? 0) === 0 ? (
                                <p className="live-empty">{t('live.noSwitches')}</p>
                            ) : (
                                <ol className="live-switch-list">
                                    {snapshot?.modelSwitches.map((item) => (
                                        <li key={`${item.segmentId}:${item.atMs}`}>
                                            <span className="live-switch-list__time">{clockText(item.atMs)}</span>
                                            <span className="live-switch-list__agent">
                                                {item.agentName ?? `#${item.agentId ?? '—'}`}
                                            </span>
                                            <span className="live-switch-list__change">
                                                {item.fromModel ?? '—'} → {item.toModel ?? '—'}
                                            </span>
                                        </li>
                                    ))}
                                </ol>
                            )}
                        </div>
                    </section>

                    <section className="live-panel" aria-label={t('live.stream')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.stream')}</h2>
                            <span className="live-panel__hint">
                                {t('live.streamHint').replace(
                                    '{seconds}',
                                    String((snapshot?.health.pollingIntervalMs ?? REFRESH_MS) / 1000),
                                )}
                            </span>
                        </div>
                        <ul className={streamPaused ? 'live-stream live-stream--paused' : 'live-stream'}>
                            {streamEvents.length === 0 ? (
                                <li className="live-empty">
                                    <strong>{t('live.noEvents')}</strong>
                                    <p>{t('live.noEventsBody')}</p>
                                </li>
                            ) : (
                                streamEvents.map((event) => (
                                    <li className="live-event" key={event.key} data-severity={event.severity}>
                                        <span className={`live-event__dot live-event__dot--${event.severity}`} aria-hidden="true" />
                                        <div className="live-event__body">
                                            <div className="live-event__head">
                                                <span className="live-event__kind">{eventLabel(event.kind)}</span>
                                                <span className="live-event__when" title={`${t('live.observedTime')}: ${clockText(event.observedAt)}`}>
                                                    {clockText(event.at)}
                                                </span>
                                            </div>
                                            <p className="live-event__meta">
                                                {[event.tool, event.agent, event.model, event.provider, event.router]
                                                    .filter((value): value is string => value !== null)
                                                    .join(' · ') || '—'}
                                                {event.message !== null ? ` — ${event.message}` : ''}
                                            </p>
                                        </div>
                                    </li>
                                ))
                            )}
                        </ul>
                    </section>

                    <section className="live-panel" aria-label={t('live.health')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.health')}</h2>
                        </div>
                        <div className="live-health">
                            <dl className="live-health__facts">
                                <div>
                                    <dt>{t('live.watcherState')}</dt>
                                    <dd>{snapshot?.health.watcherState ?? '—'}</dd>
                                </div>
                                <div>
                                    <dt>{t('live.watcherEnabled')}</dt>
                                    <dd>
                                        {snapshot?.health.watcherEnabled
                                            ? t('live.watcherEnabled')
                                            : t('live.watcherDisabled')}
                                    </dd>
                                </div>
                                <div>
                                    <dt>{t('live.watchedProjects')}</dt>
                                    <dd>{snapshot?.health.watchedProjects ?? 0}</dd>
                                </div>
                                <div>
                                    <dt>{t('live.lastPoll')}</dt>
                                    <dd>{snapshot?.health.lastSuccessfulPoll ? clockText(snapshot.health.lastSuccessfulPoll) : '—'}</dd>
                                </div>
                                <div>
                                    <dt>{t('live.pollingInterval')}</dt>
                                    <dd>{((snapshot?.health.pollingIntervalMs ?? REFRESH_MS) / 1000).toFixed(0)}s</dd>
                                </div>
                                <div>
                                    <dt>{t('live.pendingEvents')}</dt>
                                    <dd>{snapshot?.health.pendingEvents ?? t('live.notSupported')}</dd>
                                </div>
                            </dl>
                            <div className="live-adapters">
                                {(snapshot?.health.adapters ?? []).map((adapter) => (
                                    <article className="live-adapter" key={adapter.tool}>
                                        <header>
                                            <span>{adapter.displayName}</span>
                                            <span className={`live-adapter__status live-adapter__status--${adapter.status}`}>
                                                {adapter.status}
                                            </span>
                                        </header>
                                        <p>
                                            {adapter.support === 'full'
                                                ? t('live.supportFull')
                                                : adapter.support === 'partial'
                                                  ? t('live.supportPartial')
                                                  : t('live.supportDetectionOnly')}
                                        </p>
                                        {adapter.lastError !== null ? (
                                            <p className="live-adapter__error">{adapter.lastError}</p>
                                        ) : null}
                                    </article>
                                ))}
                            </div>
                        </div>
                        <h3 className="live-panel__title">{t('live.resources')}</h3>
                        <p className="live-note">{t('live.resourcesUnavailable')}</p>
                        <h3 className="live-panel__title">{t('live.limitations')}</h3>
                        <ul className="live-limitations">
                            {(snapshot?.health.limitations ?? []).map((limitation) => (
                                <li key={limitation}>{limitation}</li>
                            ))}
                        </ul>
                        <p className="live-note">
                            {t('live.updated').replace('{time}', clockText(snapshot?.generatedAt ?? 0))}
                        </p>
                    </section>
                </>
            )}
            {noData && counts !== undefined && counts.incompleteLineStats > 0 && (
                <p className="live-note">
                    {t('live.incompleteStats').replace('{count}', String(counts.incompleteLineStats))}
                </p>
            )}
        </section>
    );
}
