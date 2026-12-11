/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LiveMonitoringPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Live Monitoring command center: agent network, counters, charts, stream, health
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router-dom';

import { AgentCard } from '../components/live/AgentCard';
import { AgentNetwork } from '../components/live/AgentNetwork';
import { LiveCharts } from '../components/live/LiveCharts';
import { LiveCounters } from '../components/live/LiveCounters';
import { LiveDistributions } from '../components/live/LiveDistributions';
import { LiveEventFeed } from '../components/live/LiveEventFeed';
import { LiveHealth } from '../components/live/LiveHealth';
import { eventActivityByAgent, networkAgentKey } from '../components/live/liveSeries';
import { ModelSwitchTimeline } from '../components/live/ModelSwitchTimeline';
import {
    IconActivity,
    IconPause,
    IconPlay,
    IconRefresh,
} from '../components/icons';
import { Button, EmptyState, Field, PageHeader, Select } from '../components/ui';
import { StatusPill } from '../components/status';
import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    LiveAgentDto,
    LiveEventDto,
    LiveSnapshotDto,
    LiveWindowKey,
    ProjectSummary,
} from '../ipc/types';
import {
    buildAgentGraph,
    eventMatchesFilter,
    LIVE_WINDOWS,
    liveEventsRequest,
    liveSnapshotRequest,
    liveWindowRange,
    mergeLiveEvents,
    type LiveAgentNode,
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
                case 'operation.applied':
                    return t('live.eventOperationApplied');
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
    'operation.applied',
    'operation.recorded',
    'recovery.applied',
    'recovery.conflict',
    'usage.reported',
    'watcher.state.changed',
];

function messageOf(cause: unknown): string {
    return cause instanceof Error ? cause.message : String(cause);
}

/** Flattens a node tree into recorded agent cards, parents before children. */
function flattenNodes(nodes: readonly LiveAgentNode[]): LiveAgentDto[] {
    const result: LiveAgentDto[] = [];
    const visit = (items: readonly LiveAgentNode[]): void => {
        for (const node of items) {
            result.push(node.agent);
            visit(node.children);
        }
    };
    visit(nodes);
    return result;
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
    const [refreshing, setRefreshing] = useState(false);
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
                // A failed read is reported; it never clears recorded data
                // already shown, and it never masquerades as an empty window.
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

    const handleRefresh = useCallback(async () => {
        setRefreshing(true);
        try {
            await refresh();
        } finally {
            setRefreshing(false);
        }
    }, [refresh]);

    const graph = useMemo(() => buildAgentGraph(snapshot?.agents ?? []), [snapshot]);
    const counts = snapshot?.counts;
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

    /* Real activity only: a count of recorded events that reached each agent. */
    const activityByAgent = useMemo(
        () => eventActivityByAgent(snapshot?.agents ?? [], streamEvents),
        [snapshot, streamEvents],
    );

    const recordedAgents = useMemo(
        () => graph.flatMap((group) => flattenNodes(group.roots)),
        [graph],
    );

    return (
        <section className="live" aria-labelledby="live-title" ref={sectionRef}>
            <PageHeader
                id="live-title"
                eyebrow={t('live.eyebrow')}
                title={t('live.title')}
                description={t('live.description')}
                actions={
                    <div className="live-actions">
                        <StatusPill
                            size="md"
                            variant={streamPaused ? 'neutral' : 'success'}
                            label={streamPaused ? t('live.paused') : t('live.live')}
                        />
                        <Button
                            variant="secondary"
                            size="sm"
                            icon={streamPaused ? <IconPlay size={15} /> : <IconPause size={15} />}
                            onClick={() => setStreamPaused((value) => !value)}
                        >
                            {streamPaused ? t('live.resume') : t('live.pause')}
                        </Button>
                        <Button variant="secondary" size="sm" onClick={toggleFullscreen}>
                            {fullscreen ? t('live.exitFullscreen') : t('live.fullscreen')}
                        </Button>
                        <Button
                            variant="secondary"
                            size="sm"
                            icon={<IconRefresh size={15} />}
                            loading={refreshing}
                            onClick={() => void handleRefresh()}
                        >
                            {t('live.refresh')}
                        </Button>
                    </div>
                }
            />

            {!isTauriRuntime() && (
                <p className="live-note live-banner" role="note">
                    {t('live.browserPreview')}
                </p>
            )}

            {error !== null && (
                <div className="live-alert" role="alert">
                    <div>
                        <strong>{t('live.health')}</strong>
                        <p>{error}</p>
                    </div>
                    <Button variant="ghost" size="sm" onClick={() => setError(null)}>
                        {t('live.clearFilters')}
                    </Button>
                </div>
            )}

            <section className="live-toolbar" aria-label={t('live.filters')}>
                <Field label={t('live.window')}>
                    <Select
                        value={windowKey}
                        onChange={(event) => setWindowKey(event.target.value as LiveWindowKey)}
                    >
                        {LIVE_WINDOWS.map((item) => (
                            <option key={item.key} value={item.key}>
                                {t(item.labelKey)}
                            </option>
                        ))}
                    </Select>
                </Field>
                <Field label={t('live.project')}>
                    <Select
                        value={projectId ?? ''}
                        onChange={(event) =>
                            setProjectId(
                                event.target.value === '' ? null : Number(event.target.value),
                            )
                        }
                    >
                        <option value="">{t('live.allProjects')}</option>
                        {projects.map((project) => (
                            <option key={project.id} value={project.id}>
                                {project.name}
                            </option>
                        ))}
                    </Select>
                </Field>
                <Field label={t('live.tool')}>
                    <Select value={tool} onChange={(event) => setTool(event.target.value)}>
                        <option value="">{t('live.allTools')}</option>
                        {filterOptions.tools.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </Select>
                </Field>
                <Field label={t('live.agent')}>
                    <Select value={agent} onChange={(event) => setAgent(event.target.value)}>
                        <option value="">{t('live.allAgents')}</option>
                        {filterOptions.agents.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </Select>
                </Field>
                <Field label={t('live.model')}>
                    <Select value={model} onChange={(event) => setModel(event.target.value)}>
                        <option value="">{t('live.allModels')}</option>
                        {filterOptions.models.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </Select>
                </Field>
                <Field label={t('live.provider')}>
                    <Select value={provider} onChange={(event) => setProvider(event.target.value)}>
                        <option value="">{t('live.allProviders')}</option>
                        {filterOptions.providers.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </Select>
                </Field>
                <Field label={t('live.router')}>
                    <Select value={router} onChange={(event) => setRouter(event.target.value)}>
                        <option value="">{t('live.allRouters')}</option>
                        {filterOptions.routers.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                        <option value="unknown">{t('live.unknown')}</option>
                    </Select>
                </Field>
                <Field label={t('live.task')}>
                    <Select value={task} onChange={(event) => setTask(event.target.value)}>
                        <option value="">{t('live.allTasks')}</option>
                        {filterOptions.tasks.map((value) => (
                            <option key={value} value={value}>
                                {value}
                            </option>
                        ))}
                    </Select>
                </Field>
                <Field label={t('live.eventTypes')}>
                    <Select value={eventType} onChange={(event) => setEventType(event.target.value)}>
                        <option value="">{t('live.allEvents')}</option>
                        {EVENT_KIND_ORDER.map((kind) => (
                            <option key={kind} value={kind}>
                                {eventLabel(kind)}
                            </option>
                        ))}
                    </Select>
                </Field>
                {activeFilters && (
                    <div className="live-toolbar__actions">
                        <Button variant="ghost" size="sm" onClick={resetFilters}>
                            {t('live.clearFilters')}
                        </Button>
                    </div>
                )}
            </section>
            <p className="live-scope">{t('live.scopeNote')}</p>

            {noData ? (
                <EmptyState
                    icon={<IconActivity size={24} />}
                    title={t('live.emptyTitle')}
                    description={t('live.emptyBody')}
                    action={
                        <Link className="au-btn au-btn--primary au-btn--md" to="/projects">
                            {t('live.emptyAction')}
                        </Link>
                    }
                />
            ) : (
                <>
                    <LiveCounters counts={counts} loading={loading} />

                    {graph.length > 0 && (
                        <section className="live-panel" aria-label={t('live.networkLabel')}>
                            <div className="live-panel__head">
                                <h2 className="live-panel__title">{t('live.networkLabel')}</h2>
                                <span className="live-panel__hint">{t('live.networkHint')}</span>
                            </div>
                            <AgentNetwork
                                groups={graph}
                                activity={activityByAgent}
                                paused={streamPaused}
                            />
                        </section>
                    )}

                    <section className="live-panel" aria-label={t('live.agents')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.agents')}</h2>
                            <span className="live-panel__hint">{t('live.agentsHint')}</span>
                        </div>
                        {graph.length === 0 ? (
                            <EmptyState
                                compact
                                icon={<IconActivity size={22} />}
                                title={t('live.noAgents')}
                                description={t('live.noAgentsBody')}
                            />
                        ) : (
                            <div className="live-agent-grid">
                                {recordedAgents.map((agentCard) => (
                                    <AgentCard
                                        key={networkAgentKey(agentCard)}
                                        agent={agentCard}
                                        activity={
                                            activityByAgent.get(networkAgentKey(agentCard)) ?? 0
                                        }
                                    />
                                ))}
                            </div>
                        )}
                    </section>

                    <section className="live-panel" aria-label={t('live.charts')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.charts')}</h2>
                            <span className="live-panel__hint">{t('live.chartsHint')}</span>
                        </div>
                        <LiveCharts snapshot={snapshot} loading={loading} />
                        <LiveDistributions snapshot={snapshot} />
                        <ModelSwitchTimeline switches={snapshot?.modelSwitches ?? []} />
                    </section>

                    <section className="live-panel" aria-label={t('live.stream')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.stream')}</h2>
                            <span className="live-panel__hint">
                                {t('live.streamHint').replace(
                                    '{seconds}',
                                    String(
                                        (snapshot?.health.pollingIntervalMs ?? REFRESH_MS) / 1000,
                                    ),
                                )}
                            </span>
                        </div>
                        <LiveEventFeed
                            events={streamEvents}
                            paused={streamPaused}
                            eventLabel={eventLabel}
                        />
                    </section>

                    <section className="live-panel" aria-label={t('live.health')}>
                        <div className="live-panel__head">
                            <h2 className="live-panel__title">{t('live.health')}</h2>
                        </div>
                        <LiveHealth snapshot={snapshot} />
                        <p className="live-note live-updated">
                            {t('live.updated').replace(
                                '{time}',
                                snapshot === null || snapshot.generatedAt <= 0
                                    ? '—'
                                    : new Date(snapshot.generatedAt).toLocaleTimeString(),
                            )}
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
