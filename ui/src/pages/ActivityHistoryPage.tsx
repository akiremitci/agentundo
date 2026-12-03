/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ActivityHistoryPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Activity history screen: chronological change sets, filters and detail
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';

import { ActivityTrend } from '../components/activity/ActivityTrend';
import { LastObserved, StatusPill, type StatusPillVariant } from '../components/status';
import { Skeleton } from '../components/ui';
import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    ActivityChangeSetDto,
    ActivityEntryDto,
    IntegrationLiveEventDto,
    ProjectSummary,
} from '../ipc/types';
import {
    ACTIVITY_FILE_DEBOUNCE_MS,
    ACTIVITY_FILE_KIND_LABEL,
    activityCounts,
    activitySideDisplay,
    activityTracking,
    EMPTY_ACTIVITY_FILTERS,
    EMPTY_ACTIVITY_TEXT_FILTERS,
    hasActiveFilters,
    loadedRange,
    recoveryRouteFor,
    toActivityRequest,
    toTextFilterPatch,
    type ActivityFilters,
    type ActivityTextFilters,
} from './activityModel';
import { reviewTargetForChangeSet } from './aiReviewModel';
import { formatTimestamp } from './recoveryModel';

/**
 * Detail panel state of one selected entry.
 *
 * The identifier is stored next to the payload so a response can never be
 * rendered under a different selection, even for a single frame.
 */
interface ActivityDetailState {
    /** Change set the payload belongs to. */
    readonly changeSetId: number;
    /** Loaded detail, or `null` while loading or after a failure. */
    readonly detail: ActivityChangeSetDto | null;
    /** Whether the read is still in flight. */
    readonly loading: boolean;
    /** Readable backend failure, or `null`. */
    readonly error: string | null;
}

function messageOf(cause: unknown): string {
    if (cause instanceof Error) {
        return cause.message;
    }
    return String(cause);
}

/** Activity history screen. */
export function ActivityHistoryPage() {
    const { t, locale } = useI18n();

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [agents, setAgents] = useState<readonly string[]>([]);
    const [registryError, setRegistryError] = useState<string | null>(null);

    const [filters, setFilters] = useState<ActivityFilters>(EMPTY_ACTIVITY_FILTERS);
    /** Raw text of the debounced filters, applied after the delay. */
    const [textInputs, setTextInputs] = useState<ActivityTextFilters>(
        EMPTY_ACTIVITY_TEXT_FILTERS,
    );

    const [entries, setEntries] = useState<readonly ActivityEntryDto[]>([]);
    const [total, setTotal] = useState(0);
    const [loading, setLoading] = useState(true);
    const [loadingMore, setLoadingMore] = useState(false);
    const [listError, setListError] = useState<string | null>(null);
    /** Presentation-only density of the history rows; no data is re-read. */
    const [density, setDensity] = useState<'comfortable' | 'compact'>('comfortable');

    const [selectedId, setSelectedId] = useState<number | null>(null);
    const [detail, setDetail] = useState<ActivityDetailState | null>(null);

    /**
     * Whether a tool adapter reported new activity since this list was read.
     *
     * The list is not reloaded automatically: replacing rows while the user is
     * reading or has a detail panel open would be disorienting. The banner
     * offers an explicit refresh instead.
     */
    const [liveActivityPending, setLiveActivityPending] = useState(false);

    /**
     * Monotonic token of the newest list read.
     *
     * Changing a filter while a page is in flight must discard the older
     * response, otherwise page one of the previous filters could replace the
     * results the user is already looking at.
     */
    const listRequestRef = useRef(0);
    /**
     * Monotonic token of the newest "load more" attempt.
     *
     * The list token above is bumped by any query, including an append, so it
     * cannot decide who may clear the append's own loading flag: a query started
     * while an append is in flight would otherwise leave the flag set forever and
     * make the rest of the history unreachable. This token belongs to the append
     * attempts only, so exactly one of them — the newest — owns the flag.
     */
    const loadMoreRequestRef = useRef(0);
    /** Monotonic token of the newest detail read. */
    const detailRequestRef = useRef(0);

    const loadProjects = useCallback(async () => {
        try {
            const list = await ipc.listProjects();
            setProjects(list);
            setRegistryError(null);
        } catch (cause) {
            setRegistryError(messageOf(cause));
        }
    }, []);

    useEffect(() => {
        void loadProjects();
    }, [loadProjects]);

    // The agent options follow the project filter: scoping the dropdown to the
    // selected project keeps an option the filtered history cannot contain out
    // of reach.
    useEffect(() => {
        let active = true;
        const projectId = filters.projectId;
        ipc
            .activityAgents(projectId)
            .then((names) => {
                if (!active) {
                    return;
                }
                setAgents(names);
                setFilters((current) =>
                    current.agent !== null && !names.includes(current.agent)
                        ? { ...current, agent: null }
                        : current,
                );
            })
            .catch((cause: unknown) => {
                if (active) {
                    setRegistryError(messageOf(cause));
                }
            });
        return () => {
            active = false;
        };
    }, [filters.projectId]);

    const loadPage = useCallback(async (nextFilters: ActivityFilters) => {
        const request = listRequestRef.current + 1;
        listRequestRef.current = request;
        // A new query supersedes any pending append: its response is discarded by
        // the token above, and the append's loading flag is cleared here too, so
        // the discarded call does not have to be the one that resets it.
        loadMoreRequestRef.current += 1;
        setLoadingMore(false);
        setLoading(true);
        setListError(null);
        // A new query describes a different list; dropping the old rows keeps
        // the "showing X of Y" indicator from describing a page that is gone.
        setEntries([]);
        setTotal(0);
        try {
            const page = await ipc.activityPage(toActivityRequest(nextFilters, 0));
            if (listRequestRef.current !== request) {
                return;
            }
            setEntries(page.entries);
            setTotal(page.total);
        } catch (cause) {
            if (listRequestRef.current !== request) {
                return;
            }
            setEntries([]);
            setTotal(0);
            setListError(messageOf(cause));
        } finally {
            if (listRequestRef.current === request) {
                setLoading(false);
            }
        }
    }, []);

    useEffect(() => {
        void loadPage(filters);
    }, [filters, loadPage]);

    // Adapter events are a signal, not a replacement for the recorded history:
    // the banner points at the refresh, which reads the same backend list.
    useEffect(() => {
        if (!isTauriRuntime()) {
            return;
        }
        let stop: (() => void) | undefined;
        let cancelled = false;
        void import('@tauri-apps/api/event')
            .then(({ listen }) =>
                listen<IntegrationLiveEventDto>('agentundo://integration-event', (event) => {
                    if (
                        event.payload.kind === 'file.changed' ||
                        event.payload.kind === 'operation.recorded'
                    ) {
                        setLiveActivityPending(true);
                    }
                }),
            )
            .then((unlisten) => {
                if (cancelled) {
                    unlisten();
                } else {
                    stop = unlisten;
                }
            })
            .catch(() => {
                // A missing event bridge must not break the activity screen.
            });
        return () => {
            cancelled = true;
            stop?.();
        };
    }, []);

    // The text filters are debounced as one group: every keystroke would
    // otherwise issue its own query. A blank field resets that filter instead of
    // matching nothing.
    useEffect(() => {
        const timer = window.setTimeout(() => {
            const next = toTextFilterPatch(textInputs);
            setFilters((current) =>
                current.filePath === next.filePath &&
                current.provider === next.provider &&
                current.model === next.model &&
                current.taskRef === next.taskRef
                    ? current
                    : { ...current, ...next },
            );
        }, ACTIVITY_FILE_DEBOUNCE_MS);
        return () => window.clearTimeout(timer);
    }, [textInputs]);

    const loadDetail = useCallback(async (changeSetId: number) => {
        const request = detailRequestRef.current + 1;
        detailRequestRef.current = request;
        setDetail({ changeSetId, detail: null, loading: true, error: null });
        try {
            const payload = await ipc.activityDetail(changeSetId);
            if (detailRequestRef.current !== request) {
                return;
            }
            setDetail({ changeSetId, detail: payload, loading: false, error: null });
        } catch (cause) {
            if (detailRequestRef.current !== request) {
                return;
            }
            setDetail({
                changeSetId,
                detail: null,
                loading: false,
                error: messageOf(cause),
            });
        }
    }, []);

    useEffect(() => {
        if (selectedId === null) {
            // Invalidate any in-flight read so it cannot resurrect a panel the
            // user just closed by filtering the entry away.
            detailRequestRef.current += 1;
            setDetail(null);
            return;
        }
        void loadDetail(selectedId);
    }, [selectedId, loadDetail]);

    const clearSelection = () => {
        setSelectedId(null);
    };

    const applyFilters = (next: ActivityFilters) => {
        // A different query describes a different list, so the panel of the old
        // selection must close with it.
        clearSelection();
        setFilters(next);
    };

    const handleProjectChange = (value: string) => {
        const next = Number(value);
        applyFilters({
            ...filters,
            projectId: Number.isInteger(next) && next > 0 ? next : null,
            // The agent options are rescoped, so the old agent may not apply.
            agent: null,
        });
    };

    const handleAgentChange = (value: string) => {
        applyFilters({ ...filters, agent: value === '' ? null : value });
    };

    const handleTextFilterChange = (field: keyof ActivityTextFilters, value: string) => {
        setTextInputs((current) => ({ ...current, [field]: value }));
    };

    const handleResetFilters = () => {
        setTextInputs(EMPTY_ACTIVITY_TEXT_FILTERS);
        applyFilters(EMPTY_ACTIVITY_FILTERS);
    };

    const handleLoadMore = async () => {
        const request = listRequestRef.current + 1;
        listRequestRef.current = request;
        const attempt = loadMoreRequestRef.current + 1;
        loadMoreRequestRef.current = attempt;
        setLoadingMore(true);
        setListError(null);
        try {
            const page = await ipc.activityPage(
                toActivityRequest(filters, entries.length),
            );
            // A query started while this append was in flight describes a
            // different list, so its rows must never be extended by this page.
            if (listRequestRef.current !== request) {
                return;
            }
            setEntries((current) => [...current, ...page.entries]);
            setTotal(page.total);
        } catch (cause) {
            if (listRequestRef.current !== request) {
                return;
            }
            setListError(messageOf(cause));
        } finally {
            // The flag belongs to the append attempts only, so a stale page can
            // be discarded without leaving the button permanently disabled.
            if (loadMoreRequestRef.current === attempt) {
                setLoadingMore(false);
            }
        }
    };

    const projectName = (projectId: number): string =>
        projects.find((project) => project.id === projectId)?.name ?? `#${projectId}`;

    const detailView =
        selectedId !== null && detail !== null && detail.changeSetId === selectedId
            ? detail
            : null;
    const selectedEntry =
        selectedId === null
            ? null
            : (entries.find((entry) => entry.changeSetId === selectedId) ?? null);
    const range = loadedRange(entries.length);
    const canLoadMore = !loading && !loadingMore && entries.length < total;
    const latestEntry = entries[0] ?? null;
    const historyState: { variant: StatusPillVariant; label: string } = listError !== null
        ? { variant: 'danger', label: t('activity.stateUnavailable') }
        : loading
          ? { variant: 'info', label: t('activity.stateLoading') }
          : { variant: 'success', label: t('activity.stateAvailable') };

    const sideText = (mode: number | null, size: number | null): string => {
        const side = activitySideDisplay(mode, size);
        if (side.kind === 'absent') {
            return t('activity.absent');
        }
        const modeText = side.kind === 'octal' ? side.text : '—';
        const legacy = side.kind === 'legacy';
        const text = legacy ? t('activity.legacyMode') : modeText;
        return size === null ? text : `${text} · ${size} B`;
    };

    return (
        <section
            className={density === 'compact' ? 'activity activity--compact' : 'activity'}
            aria-labelledby="activity-title"
        >
            <span className="section__eyebrow">{t('activity.eyebrow')}</span>
            <h1 className="section__title" id="activity-title">
                {t('sections.activity.title')}
            </h1>
            <p className="section__description">{t('sections.activity.description')}</p>
            <Link
                className="review-button review-button--ghost"
                to="/improvement"
                state={
                    filters.projectId !== 0
                        ? {
                              projectId: filters.projectId,
                              mode: 'direct',
                              scope: { kind: 'project', value: '' },
                          }
                        : undefined
                }
            >
                {t('improvement.openLink')}
            </Link>

            {!isTauriRuntime() && (
                <p className="recovery-note" role="note">
                    {t('activity.browserPreviewNote')}
                </p>
            )}

            {registryError !== null && (
                <div className="recovery-alert" role="alert">
                    <div>
                        <strong>{t('activity.errorTitle')}</strong>
                        <p>{registryError}</p>
                    </div>
                    <button
                        type="button"
                        className="recovery-button recovery-button--ghost"
                        onClick={() => setRegistryError(null)}
                    >
                        {t('activity.dismissError')}
                    </button>
                </div>
            )}

            <ActivityTrend entries={entries} loading={loading} />

            <div className="recovery-controls">
                <div className="recovery-panel__header">
                    <h2 className="recovery-panel__title">{t('activity.filtersTitle')}</h2>
                    {hasActiveFilters(filters) ? (
                        <div className="recovery-actions">
                            <span className="recovery-badge recovery-badge--selected">
                                {t('activity.filtersActive')}
                            </span>
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={handleResetFilters}
                            >
                                {t('activity.resetFilters')}
                            </button>
                        </div>
                    ) : null}
                </div>
                <p className="recovery-panel__hint">{t('activity.filtersHint')}</p>

                <div className="recovery-controls__grid">
                    <label className="recovery-field">
                        <span>{t('activity.projectLabel')}</span>
                        <select
                            value={filters.projectId ?? ''}
                            onChange={(event) => handleProjectChange(event.target.value)}
                        >
                            <option value="">{t('activity.allProjects')}</option>
                            {projects.map((project) => (
                                <option key={project.id} value={project.id}>
                                    {project.name}
                                </option>
                            ))}
                        </select>
                    </label>

                    <label className="recovery-field">
                        <span>{t('activity.agentLabel')}</span>
                        <select
                            value={filters.agent ?? ''}
                            onChange={(event) => handleAgentChange(event.target.value)}
                        >
                            <option value="">{t('activity.allAgents')}</option>
                            {agents.map((agent) => (
                                <option key={agent} value={agent}>
                                    {agent}
                                </option>
                            ))}
                        </select>
                    </label>

                    <label className="recovery-field">
                        <span>{t('activity.filters.provider')}</span>
                        <input
                            type="text"
                            value={textInputs.provider}
                            placeholder={t('activity.providerPlaceholder')}
                            onChange={(event) =>
                                handleTextFilterChange('provider', event.target.value)
                            }
                        />
                    </label>

                    <label className="recovery-field">
                        <span>{t('activity.filters.model')}</span>
                        <input
                            type="text"
                            value={textInputs.model}
                            placeholder={t('activity.modelPlaceholder')}
                            onChange={(event) =>
                                handleTextFilterChange('model', event.target.value)
                            }
                        />
                    </label>

                    <label className="recovery-field">
                        <span>{t('activity.filters.taskRef')}</span>
                        <input
                            type="text"
                            value={textInputs.taskRef}
                            placeholder={t('activity.taskPlaceholder')}
                            onChange={(event) =>
                                handleTextFilterChange('taskRef', event.target.value)
                            }
                        />
                    </label>

                    <label className="recovery-field">
                        <span>{t('activity.fileLabel')}</span>
                        <input
                            type="text"
                            value={textInputs.filePath}
                            placeholder={t('activity.filePlaceholder')}
                            onChange={(event) =>
                                handleTextFilterChange('filePath', event.target.value)
                            }
                        />
                    </label>

                    <label className="recovery-field">
                        <span>{t('activity.densityLabel')}</span>
                        <select
                            value={density}
                            onChange={(event) =>
                                setDensity(
                                    event.target.value === 'compact' ? 'compact' : 'comfortable',
                                )
                            }
                        >
                            <option value="comfortable">{t('activity.densityComfortable')}</option>
                            <option value="compact">{t('activity.densityCompact')}</option>
                        </select>
                    </label>
                </div>
            </div>

            <div className="activity-workspace">
                <section className="recovery-panel" aria-labelledby="activity-list-title">
                    <div className="recovery-panel__header">
                        <h2 className="recovery-panel__title" id="activity-list-title">
                            {t('activity.listTitle')}
                        </h2>
                        <div className="activity-list__meta">
                            <StatusPill variant={historyState.variant} label={historyState.label} />
                            <LastObserved
                                observedAt={latestEntry?.createdAt}
                                label={t('activity.latestObserved')}
                            />
                            {range !== null && (
                                <span className="activity-range" role="status">
                                    {`${t('activity.showing')} ${range.from}–${range.to} ${t(
                                        'activity.of',
                                    )} ${total}`}
                                </span>
                            )}
                        </div>
                    </div>

                    {liveActivityPending && (
                        <div className="recovery-alert" role="status">
                            <div>
                                <p>{t('activity.liveActivityRecorded')}</p>
                            </div>
                            <div className="settings-actions">
                                <button
                                    type="button"
                                    className="recovery-button"
                                    onClick={() => {
                                        setLiveActivityPending(false);
                                        void loadPage(filters);
                                    }}
                                >
                                    {t('activity.liveActivityRefresh')}
                                </button>
                                <button
                                    type="button"
                                    className="recovery-button recovery-button--ghost"
                                    onClick={() => setLiveActivityPending(false)}
                                >
                                    {t('activity.liveActivityDismiss')}
                                </button>
                            </div>
                        </div>
                    )}

                    {listError !== null && (
                        <div className="recovery-alert" role="alert">
                            <div>
                                <strong>{t('activity.errorTitle')}</strong>
                                <p>{listError}</p>
                            </div>
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={() => void loadPage(filters)}
                            >
                                {t('activity.detailRetry')}
                            </button>
                        </div>
                    )}

                    {loading ? (
                        <div className="activity-list-skeleton" role="status">
                            <Skeleton variant="text" lines={5} />
                            <p className="recovery-empty">{t('activity.loading')}</p>
                        </div>
                    ) : listError !== null && entries.length === 0 ? (
                        // A failed read must not masquerade as an empty history.
                        <p className="recovery-empty">{t('activity.loadFailedHint')}</p>
                    ) : entries.length === 0 ? (
                        <div className="recovery-empty-card">
                            <p>{t('activity.emptyTitle')}</p>
                            <p className="recovery-panel__hint">
                                {hasActiveFilters(filters)
                                    ? t('activity.emptyFilteredHint')
                                    : t('activity.emptyHint')}
                            </p>
                        </div>
                    ) : (
                        <ul className="activity-list" aria-label={t('activity.listTitle')}>
                            {entries.map((entry) => {
                                const selected = entry.changeSetId === selectedId;
                                const counts = activityCounts(entry);
                                const tracking = activityTracking(entry);
                                return (
                                    <li
                                        key={entry.changeSetId}
                                        className={`activity-list__item${
                                            selected ? ' activity-list__item--selected' : ''
                                        }`}
                                    >
                                        <button
                                            type="button"
                                            className="activity-list__select"
                                            aria-pressed={selected}
                                            onClick={() => setSelectedId(entry.changeSetId)}
                                        >
                                            <span className="activity-list__identity">
                                                <span className="activity-list__headline">
                                                    <time dateTime={entry.createdAt}>
                                                        {formatTimestamp(entry.createdAt, locale)}
                                                    </time>
                                                    <span className="activity-list__project">
                                                        {projectName(entry.projectId)}
                                                    </span>
                                                    <span className="activity-list__agent">
                                                        {entry.agentName ?? t('activity.noAgent')}
                                                    </span>
                                                </span>
                                                <span className="activity-list__ids recovery-mono">
                                                    {`${t('activity.sessionId')} #${entry.sessionId} · ${t(
                                                        'activity.operationId',
                                                    )} #${entry.operationId}`}
                                                </span>
                                                {tracking.length > 0 && (
                                                    <span className="activity-list__tracking">
                                                        {tracking.map((part) => (
                                                            <span
                                                                key={part.key}
                                                                className="activity-list__tracking-part"
                                                            >
                                                                {`${t(part.labelKey)}: ${part.value}`}
                                                            </span>
                                                        ))}
                                                    </span>
                                                )}
                                            </span>
                                            <span className="activity-list__counts">
                                                {counts.length === 0 ? (
                                                    <span className="recovery-badge">
                                                        {t('activity.noFiles')}
                                                    </span>
                                                ) : (
                                                    counts.map((count) => (
                                                        <span
                                                            key={count.kind}
                                                            className={`recovery-badge activity-count activity-count--${count.kind}`}
                                                            title={`${count.count} ${t(count.labelKey)}`}
                                                        >
                                                            <span aria-hidden="true">
                                                                {`${count.sign}${count.count}`}
                                                            </span>
                                                            <span className="sr-only">
                                                                {`${count.count} ${t(count.labelKey)}`}
                                                            </span>
                                                        </span>
                                                    ))
                                                )}
                                            </span>
                                        </button>
                                    </li>
                                );
                            })}
                        </ul>
                    )}

                    {canLoadMore && (
                        <div className="recovery-actions">
                            <button
                                type="button"
                                className="recovery-button"
                                onClick={() => void handleLoadMore()}
                            >
                                {t('activity.loadMore')}
                            </button>
                        </div>
                    )}
                    {loadingMore && (
                        <span className="recovery-loading" role="status">
                            {t('activity.loadingMore')}
                        </span>
                    )}
                </section>

                <section className="recovery-panel" aria-labelledby="activity-detail-title">
                    <div className="recovery-panel__header">
                        <h2 className="recovery-panel__title" id="activity-detail-title">
                            {t('activity.detailTitle')}
                        </h2>
                        {selectedEntry !== null && (
                            <div className="review-actions">
                                <Link
                                    className="recovery-button recovery-button--primary"
                                    to={recoveryRouteFor(selectedEntry)}
                                >
                                    {t('activity.openInRecovery')}
                                </Link>
                                <Link
                                    className="recovery-button recovery-button--ghost"
                                    to={reviewTargetForChangeSet(
                                        selectedEntry.projectId,
                                        selectedEntry.changeSetId,
                                    )}
                                >
                                    {t('activity.openInReview')}
                                </Link>
                            </div>
                        )}
                    </div>

                    {selectedEntry === null ? (
                        <p className="recovery-empty">{t('activity.detailHint')}</p>
                    ) : detailView !== null && detailView.loading ? (
                        <p className="recovery-empty" role="status">
                            {t('activity.detailLoading')}
                        </p>
                    ) : detailView !== null && detailView.error !== null ? (
                        <div className="recovery-alert" role="alert">
                            <div>
                                <strong>{t('activity.errorTitle')}</strong>
                                <p>{detailView.error}</p>
                            </div>
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={() => void loadDetail(selectedEntry.changeSetId)}
                            >
                                {t('activity.detailRetry')}
                            </button>
                        </div>
                    ) : detailView !== null && detailView.detail !== null ? (
                        <>
                            <dl className="recovery-meta">
                                <div>
                                    <dt>{t('activity.detailProject')}</dt>
                                    <dd>{projectName(detailView.detail.projectId)}</dd>
                                </div>
                                <div>
                                    <dt>{t('activity.detailSession')}</dt>
                                    <dd className="recovery-mono">
                                        {`#${detailView.detail.sessionId}`}
                                    </dd>
                                </div>
                                <div>
                                    <dt>{t('activity.detailOperation')}</dt>
                                    <dd className="recovery-mono">
                                        {`#${detailView.detail.operationId}`}
                                    </dd>
                                </div>
                                <div>
                                    <dt>{t('activity.detailChangeSet')}</dt>
                                    <dd className="recovery-mono">
                                        {`#${detailView.detail.changeSetId}`}
                                    </dd>
                                </div>
                                <div>
                                    <dt>{t('activity.detailCreatedAt')}</dt>
                                    <dd>
                                        <time dateTime={detailView.detail.createdAt}>
                                            {formatTimestamp(detailView.detail.createdAt, locale)}
                                        </time>
                                    </dd>
                                </div>
                            </dl>

                            <div className="activity-detail__files">
                                <h3 className="recovery-subtitle">
                                    {t('activity.changedFiles')}
                                </h3>
                                {detailView.detail.files.length === 0 ? (
                                    <p className="recovery-empty">
                                        {t('activity.changedFilesEmpty')}
                                    </p>
                                ) : (
                                    <ul
                                        className="activity-files"
                                        aria-label={t('activity.changedFiles')}
                                    >
                                        {detailView.detail.files.map((file) => (
                                            <li key={file.path} className="activity-files__item">
                                                <span
                                                    className="recovery-mono activity-files__path"
                                                    title={file.path}
                                                >
                                                    {file.path}
                                                </span>
                                                <span
                                                    className={`recovery-badge activity-files__kind activity-files__kind--${file.kind}`}
                                                >
                                                    {t(ACTIVITY_FILE_KIND_LABEL[file.kind])}
                                                </span>
                                                <span
                                                    className="activity-files__state recovery-mono"
                                                    title={`${t('activity.before')} → ${t(
                                                        'activity.after',
                                                    )}`}
                                                >
                                                    {`${sideText(
                                                        file.beforeMode,
                                                        file.beforeSize,
                                                    )} → ${sideText(
                                                        file.afterMode,
                                                        file.afterSize,
                                                    )}`}
                                                </span>
                                            </li>
                                        ))}
                                    </ul>
                                )}
                            </div>

                            <p className="recovery-panel__hint">
                                {t('activity.openInRecoveryHint')}
                            </p>
                        </>
                    ) : null}
                </section>
            </div>
        </section>
    );
}
