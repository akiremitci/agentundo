/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProjectsPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Project registry screen: list, select, inspect, register and safe removal
 */

import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';

import { ProjectFilter } from '../components/projects/ProjectFilter';
import { ProjectOverview } from '../components/projects/ProjectOverview';
import { RecoveryReadinessChart } from '../components/projects/RecoveryReadinessChart';
import { IconSearch } from '../components/icons';
import { LastObserved } from '../components/status';
import { EmptyState, Skeleton } from '../components/ui';
import { useI18n, type TranslationKey } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    ProjectSummary,
    RecoveryOperationDto,
    RecoveryOperationKind,
    RecoveryOperationStatus,
    RecoveryStatusDto,
} from '../ipc/types';
import {
    formatRegisteredAt,
    isSelectedProjectAvailable,
    PROJECT_HISTORY_LIMIT,
    projectRootProblem,
} from './projectsModel';
import { formatLockAge, formatTimestamp, lockLivenessHint } from './recoveryModel';

/** Field-level validation key of the project folder input. */
type RootErrorKey = 'projects.rootRequired' | 'projects.rootNotAbsolute';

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

/**
 * Detail panel state of one selected project.
 *
 * The identifier is stored next to the payload so a response can never be
 * rendered under a different selection, even for a single frame.
 */
interface ProjectDetailState {
    /** Project the payload belongs to. */
    readonly projectId: number;
    /** Recovery readiness, or `null` while loading or after a failure. */
    readonly status: RecoveryStatusDto | null;
    /** Newest recovery operations, newest first. */
    readonly history: readonly RecoveryOperationDto[];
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

/** Converts a status value into a CSS modifier. */
function statusClass(value: string): string {
    return value.replaceAll('_', '-');
}

/** Projects registry screen. */
export function ProjectsPage() {
    const { t, locale } = useI18n();

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [loading, setLoading] = useState(true);
    const [loadError, setLoadError] = useState<string | null>(null);
    /** Client-side filter over the already loaded registry; no IPC read. */
    const [search, setSearch] = useState('');

    const [root, setRoot] = useState('');
    const [name, setName] = useState('');
    const [rootError, setRootError] = useState<RootErrorKey | null>(null);
    const [registering, setRegistering] = useState(false);
    const [formError, setFormError] = useState<string | null>(null);
    const [notice, setNotice] = useState<string | null>(null);

    const [removing, setRemoving] = useState<ProjectSummary | null>(null);
    const [removePending, setRemovePending] = useState(false);
    const [removeError, setRemoveError] = useState<string | null>(null);
    const [requestError, setRequestError] = useState<string | null>(null);

    /**
     * Identifiers the user removed in this session.
     *
     * The backend reactivates a removed root under its original identifier, so a
     * registration that returns one of these ids is a restoration rather than a
     * new entry. Nothing extra is read from the backend for this hint.
     */
    const [removedIds, setRemovedIds] = useState<readonly number[]>([]);

    /**
     * Currently inspected project. The user selects it explicitly; nothing in
     * the registry flow selects a project on the user's behalf.
     */
    const [selectedId, setSelectedId] = useState<number | null>(null);
    const [detail, setDetail] = useState<ProjectDetailState | null>(null);

    /**
     * Monotonic token of the newest detail read.
     *
     * Selecting another project while a read is in flight must discard the
     * older response, otherwise a slow project A could overwrite project B.
     */
    const detailRequestRef = useRef(0);

    const dialogRef = useRef<HTMLDivElement>(null);
    const cancelButtonRef = useRef<HTMLButtonElement>(null);
    /**
     * Whether a removal is pending, readable from the key handler.
     *
     * The dialog effect must not re-run when the pending flag flips: re-running
     * it would move focus and restore it mid-removal. A ref carries the current
     * value into the already installed handler instead.
     */
    const removePendingRef = useRef(removePending);
    removePendingRef.current = removePending;

    const loadProjects = useCallback(async () => {
        setLoading(true);
        setLoadError(null);
        try {
            const list = await ipc.listProjects();
            setProjects(list);
            // A selection survives a refresh only while its project is still
            // listed; a removed entry must not leave a dangling detail panel.
            setSelectedId((current) =>
                isSelectedProjectAvailable(list, current) ? current : null,
            );
        } catch (cause) {
            setLoadError(messageOf(cause));
        } finally {
            setLoading(false);
        }
    }, []);

    const loadDetail = useCallback(async (projectId: number) => {
        const request = detailRequestRef.current + 1;
        detailRequestRef.current = request;
        setDetail({ projectId, status: null, history: [], loading: true, error: null });
        try {
            const [status, history] = await Promise.all([
                ipc.recoveryStatus(projectId),
                ipc.recoveryHistory(projectId, PROJECT_HISTORY_LIMIT),
            ]);
            if (detailRequestRef.current !== request) {
                return;
            }
            setDetail({ projectId, status, history, loading: false, error: null });
        } catch (cause) {
            if (detailRequestRef.current !== request) {
                return;
            }
            setDetail({
                projectId,
                status: null,
                history: [],
                loading: false,
                error: messageOf(cause),
            });
        }
    }, []);

    useEffect(() => {
        void loadProjects();
    }, [loadProjects]);

    useEffect(() => {
        if (selectedId === null) {
            // Invalidate any in-flight read so it cannot resurrect a panel the
            // user just closed by removing or deselecting the project.
            detailRequestRef.current += 1;
            setDetail(null);
            return;
        }
        void loadDetail(selectedId);
    }, [selectedId, loadDetail]);

    // The confirmation dialog is modal: it takes focus when it opens and moves
    // it back to the trigger when it closes, so the keyboard cannot end up
    // behind an open dialog.
    useEffect(() => {
        if (removing === null) {
            return;
        }
        const previousFocus = document.activeElement;
        cancelButtonRef.current?.focus();

        const handleKeyDown = (event: KeyboardEvent) => {
            if (event.key === 'Escape') {
                event.preventDefault();
                // Closing the dialog while the request is in flight would hide
                // the result of a removal the user already started, including a
                // late rejection. The cancel button is disabled for the same
                // reason; Escape must behave like it.
                if (!removePendingRef.current) {
                    setRemoving(null);
                }
                return;
            }
            if (event.key !== 'Tab') {
                return;
            }
            const focusable = dialogRef.current?.querySelectorAll<HTMLElement>(
                'button:not(:disabled)',
            );
            if (!focusable || focusable.length === 0) {
                return;
            }
            const first = focusable[0];
            const last = focusable[focusable.length - 1];
            if (!first || !last) {
                return;
            }
            if (event.shiftKey && document.activeElement === first) {
                event.preventDefault();
                last.focus();
            } else if (!event.shiftKey && document.activeElement === last) {
                event.preventDefault();
                first.focus();
            }
        };

        document.addEventListener('keydown', handleKeyDown);
        return () => {
            document.removeEventListener('keydown', handleKeyDown);
            if (previousFocus instanceof HTMLElement) {
                previousFocus.focus();
            }
        };
    }, [removing]);

    const handleRegister = async (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        const problem = projectRootProblem(root);
        if (problem !== null) {
            setRootError(problem === 'empty' ? 'projects.rootRequired' : 'projects.rootNotAbsolute');
            return;
        }

        setRootError(null);
        setFormError(null);
        setNotice(null);
        setRequestError(null);
        setRegistering(true);
        try {
            const trimmedName = name.trim();
            const registered = await ipc.registerProject(
                root.trim(),
                trimmedName === '' ? undefined : trimmedName,
            );
            setRoot('');
            setName('');
            setNotice(
                removedIds.includes(registered.id)
                    ? t('projects.noticeRestored')
                    : t('projects.noticeRegistered'),
            );
            await loadProjects();
        } catch (cause) {
            setFormError(messageOf(cause));
        } finally {
            setRegistering(false);
        }
    };

    const handleRemove = async () => {
        if (removing === null) {
            return;
        }
        setRemovePending(true);
        setRemoveError(null);
        try {
            const result = await ipc.removeProject(removing.id);
            if (result.removed) {
                setRemovedIds((current) =>
                    current.includes(result.id) ? current : [...current, result.id],
                );
                setNotice(t('projects.noticeRemoved'));
            } else {
                // The project was already gone from the registry; nothing
                // changed, and saying so is more honest than a silent refresh.
                setNotice(t('projects.noticeAlreadyRemoved'));
            }
            // Closing the panel here keeps the removal immediate; the registry
            // refresh below reconciles any other stale selection as well.
            setSelectedId((current) => (current === result.id ? null : current));
            setRemoving(null);
            await loadProjects();
        } catch (cause) {
            setRemoveError(messageOf(cause));
        } finally {
            setRemovePending(false);
        }
    };

    const bannerError = requestError ?? loadError;

    // Search only narrows the rows on screen: it never changes the selection,
    // the registry itself, or which project the detail panel reads.
    const needle = search.trim().toLocaleLowerCase(locale);
    const visibleProjects =
        needle === ''
            ? projects
            : projects.filter(
                  (project) =>
                      project.name.toLocaleLowerCase(locale).includes(needle) ||
                      project.root.toLocaleLowerCase(locale).includes(needle),
              );

    const selectedProject =
        selectedId === null ? null : (projects.find((project) => project.id === selectedId) ?? null);
    // The payload is only usable for the selection it was read for; a mismatch
    // means the read for the new selection has not started rendering yet.
    const detailView =
        selectedProject !== null && detail !== null && detail.projectId === selectedProject.id
            ? detail
            : null;
    const detailStatus = detailView?.status ?? null;
    const detailHistory = detailView?.history ?? [];
    const detailLoading = selectedProject !== null && (detailView === null || detailView.loading);
    const detailLockHint = detailStatus === null ? null : lockLivenessHint(detailStatus);

    return (
        <section className="section projects" aria-labelledby="projects-title">
            <span className="section__eyebrow">{t('projects.eyebrow')}</span>
            <h1 className="section__title" id="projects-title">
                {t('sections.projects.title')}
            </h1>
            <p className="section__description">{t('sections.projects.description')}</p>

            {!isTauriRuntime() && (
                <p className="recovery-note" role="note">
                    {t('projects.browserPreviewNote')}
                </p>
            )}

            {bannerError !== null && (
                <div className="recovery-alert" role="alert">
                    <div>
                        <strong>{t('projects.errorTitle')}</strong>
                        <p>{bannerError}</p>
                    </div>
                    <button
                        type="button"
                        className="recovery-button recovery-button--ghost"
                        onClick={() => {
                            setLoadError(null);
                            setRequestError(null);
                        }}
                    >
                        {t('projects.dismissError')}
                    </button>
                </div>
            )}

            {notice !== null && (
                <p className="recovery-notice" role="status">
                    {notice}
                </p>
            )}

            <ProjectOverview
                projects={projects}
                status={detailStatus}
                loading={loading}
                hasSelection={selectedProject !== null}
            />

            <form
                className="recovery-controls"
                onSubmit={(event) => void handleRegister(event)}
                aria-labelledby="projects-register-title"
                noValidate
            >
                <h2 className="recovery-panel__title" id="projects-register-title">
                    {t('projects.registerTitle')}
                </h2>
                <p className="recovery-panel__hint">{t('projects.registerHint')}</p>

                <div className="recovery-controls__grid">
                    <label className="recovery-field">
                        <span>{t('projects.rootLabel')}</span>
                        <input
                            type="text"
                            value={root}
                            placeholder={t('projects.rootPlaceholder')}
                            aria-invalid={rootError !== null}
                            aria-describedby={rootError !== null ? 'projects-root-error' : undefined}
                            onChange={(event) => {
                                setRoot(event.target.value);
                                setRootError(null);
                                setFormError(null);
                            }}
                        />
                    </label>

                    <label className="recovery-field">
                        <span>{t('projects.nameLabel')}</span>
                        <input
                            type="text"
                            value={name}
                            placeholder={t('projects.namePlaceholder')}
                            onChange={(event) => setName(event.target.value)}
                        />
                    </label>
                </div>

                {rootError !== null && (
                    <p className="recovery-field__error" id="projects-root-error" role="alert">
                        {t(rootError)}
                    </p>
                )}

                {formError !== null && (
                    <p className="recovery-field__error" role="alert">
                        {formError}
                    </p>
                )}

                <div className="recovery-actions">
                    <button
                        type="submit"
                        className="recovery-button recovery-button--primary"
                        disabled={registering}
                        aria-busy={registering}
                    >
                        {registering ? t('projects.registering') : t('projects.register')}
                    </button>
                    <button
                        type="button"
                        className="recovery-button"
                        disabled={loading}
                        onClick={() => void loadProjects()}
                    >
                        {t('projects.refresh')}
                    </button>
                </div>
            </form>

            <section className="recovery-panel" aria-labelledby="projects-list-title">
                <div className="recovery-panel__header">
                    <h2 className="recovery-panel__title" id="projects-list-title">
                        {t('projects.listTitle')}
                    </h2>
                    {projects.length > 0 && (
                        <span className="recovery-badge">
                            {projects.length} {t('projects.listCount')}
                        </span>
                    )}
                </div>

                {projects.length > 0 && (
                    <ProjectFilter
                        value={search}
                        onChange={setSearch}
                        matched={visibleProjects.length}
                        total={projects.length}
                    />
                )}

                {loading ? (
                    <div className="projects-list-skeleton" role="status">
                        <Skeleton variant="text" lines={4} />
                        <p className="recovery-empty">{t('projects.loading')}</p>
                    </div>
                ) : loadError !== null && projects.length === 0 ? (
                    // A failed read must not masquerade as an empty registry.
                    <p className="recovery-empty">{t('projects.loadFailedHint')}</p>
                ) : projects.length === 0 ? (
                    <div className="recovery-empty-card">
                        <p>{t('projects.emptyTitle')}</p>
                        <p className="recovery-panel__hint">{t('projects.emptyHint')}</p>
                    </div>
                ) : visibleProjects.length === 0 ? (
                    <EmptyState
                        icon={<IconSearch size={22} />}
                        title={t('projects.searchEmpty')}
                        compact
                    />
                ) : (
                    <ul className="projects-list">
                        {visibleProjects.map((project) => {
                            const selected = project.id === selectedId;
                            return (
                                <li
                                    key={project.id}
                                    className={`projects-list__item${
                                        selected ? ' projects-list__item--selected' : ''
                                    }`}
                                >
                                    {/*
                                     * A real button keeps Enter and Space selection
                                     * free, and `aria-pressed` reports the state the
                                     * screen already shows through the row styling.
                                     */}
                                    <button
                                        type="button"
                                        className="projects-list__select"
                                        aria-pressed={selected}
                                        onClick={() => setSelectedId(project.id)}
                                    >
                                        <span className="projects-list__identity">
                                            <span className="projects-list__name">
                                                {project.name}
                                            </span>
                                            <span
                                                className="projects-list__root recovery-mono"
                                                title={project.root}
                                            >
                                                {project.root}
                                            </span>
                                            <LastObserved
                                                className="projects-list__observed"
                                                observedAt={project.updatedAt}
                                                label={t('projects.registryUpdated')}
                                            />
                                        </span>
                                        <span className="projects-list__meta">
                                            <span className="recovery-badge">
                                                {t('projects.registeredAt')}:{' '}
                                                {formatRegisteredAt(project.createdAt, locale)}
                                            </span>
                                            {selected && (
                                                <span className="recovery-badge recovery-badge--selected">
                                                    {t('projects.selectedBadge')}
                                                </span>
                                            )}
                                        </span>
                                    </button>
                                    <button
                                        type="button"
                                        className="recovery-button recovery-button--ghost"
                                        onClick={() => {
                                            setRemoveError(null);
                                            setRemoving(project);
                                        }}
                                        aria-label={`${t('projects.remove')}: ${project.name}`}
                                    >
                                        {t('projects.remove')}
                                    </button>
                                </li>
                            );
                        })}
                    </ul>
                )}
            </section>

            {!loading && projects.length > 0 && (
                <section className="recovery-panel" aria-labelledby="projects-detail-title">
                    <div className="recovery-panel__header">
                        <h2 className="recovery-panel__title" id="projects-detail-title">
                            {t('projects.detailTitle')}
                        </h2>
                        {detailStatus !== null && (
                            <span
                                className={`recovery-badge ${
                                    detailStatus.lockHeld
                                        ? 'recovery-badge--conflict'
                                        : 'recovery-badge--idempotent'
                                }`}
                            >
                                {detailStatus.lockHeld
                                    ? t('recovery.lockHeld')
                                    : t('recovery.lockFree')}
                            </span>
                        )}
                    </div>

                    {selectedProject === null ? (
                        <p className="recovery-empty">{t('projects.detailHint')}</p>
                    ) : (
                        <>
                            <div className="projects-detail__section">
                                <h3 className="recovery-subtitle">
                                    {t('projects.detailRegistryTitle')}
                                </h3>
                                <dl className="recovery-meta">
                                    <div>
                                        <dt>{t('projects.detailName')}</dt>
                                        <dd>{selectedProject.name}</dd>
                                    </div>
                                    <div>
                                        <dt>{t('projects.detailRoot')}</dt>
                                        <dd
                                            className="recovery-mono"
                                            title={selectedProject.root}
                                        >
                                            {selectedProject.root}
                                        </dd>
                                    </div>
                                    <div>
                                        <dt>{t('projects.registeredAt')}</dt>
                                        <dd>
                                            <time dateTime={selectedProject.createdAt}>
                                                {formatRegisteredAt(
                                                    selectedProject.createdAt,
                                                    locale,
                                                )}
                                            </time>
                                        </dd>
                                    </div>
                                    <div>
                                        <dt>{t('projects.detailUpdatedAt')}</dt>
                                        <dd>
                                            <time dateTime={selectedProject.updatedAt}>
                                                {formatRegisteredAt(
                                                    selectedProject.updatedAt,
                                                    locale,
                                                )}
                                            </time>
                                        </dd>
                                    </div>
                                </dl>
                            </div>

                            {detailLoading ? (
                                <p className="recovery-empty" role="status">
                                    {t('projects.detailLoading')}
                                </p>
                            ) : detailView !== null && detailView.error !== null ? (
                                <div className="recovery-alert" role="alert">
                                    <div>
                                        <strong>{t('projects.detailErrorTitle')}</strong>
                                        <p>{detailView.error}</p>
                                    </div>
                                    <button
                                        type="button"
                                        className="recovery-button recovery-button--ghost"
                                        onClick={() => void loadDetail(selectedProject.id)}
                                    >
                                        {t('projects.detailRetry')}
                                    </button>
                                </div>
                            ) : detailStatus !== null ? (
                                <>
                                    {detailStatus.lockHeld && (
                                        <div className="projects-detail__warning" role="status">
                                            <p>{t('projects.detailLockWarning')}</p>
                                            {detailStatus.lockHolderPid !== null ? (
                                                <p className="recovery-panel__hint">
                                                    {`${t('recovery.lockHolder')}: pid ${
                                                        detailStatus.lockHolderPid
                                                    } · ${t('recovery.lockHeldFor')} ${formatLockAge(
                                                        detailStatus.lockHolderAgeMs,
                                                    )}`}
                                                </p>
                                            ) : (
                                                <p className="recovery-panel__hint">
                                                    {t('recovery.lockHolderUnknown')}
                                                </p>
                                            )}
                                            {detailLockHint !== null && (
                                                <p className="recovery-panel__hint">
                                                    {t(detailLockHint)}
                                                </p>
                                            )}
                                        </div>
                                    )}

                                    <div className="projects-detail__section">
                                        <h3 className="recovery-subtitle">
                                            {t('projects.detailRecoveryTitle')}
                                        </h3>
                                        <dl className="recovery-status">
                                            {(
                                                [
                                                    ['recovery.statusTotal', detailStatus.total],
                                                    ['recovery.statusApplied', detailStatus.applied],
                                                    ['recovery.statusFailed', detailStatus.failed],
                                                    [
                                                        'recovery.statusRolledBack',
                                                        detailStatus.rolledBack,
                                                    ],
                                                    [
                                                        'recovery.statusApplying',
                                                        detailStatus.applying,
                                                    ],
                                                    ['recovery.statusPlanned', detailStatus.planned],
                                                ] as const
                                            ).map(([key, value]) => (
                                                <div key={key} className="recovery-status__item">
                                                    <dt>{t(key)}</dt>
                                                    <dd>{value}</dd>
                                                </div>
                                            ))}
                                        </dl>

                                        {detailStatus.latest !== null && (
                                            <p className="projects-detail__latest">
                                                <span className="recovery-panel__hint">
                                                    {t('projects.detailLatest')}
                                                </span>{' '}
                                                <span className="recovery-mono">
                                                    #{detailStatus.latest.id}
                                                </span>{' '}
                                                {t(OPERATION_KIND_LABEL[detailStatus.latest.kind])}{' '}
                                                <span
                                                    className={`recovery-badge recovery-badge--${statusClass(
                                                        detailStatus.latest.status,
                                                    )}`}
                                                >
                                                    {t(
                                                        OPERATION_STATUS_LABEL[
                                                            detailStatus.latest.status
                                                        ],
                                                    )}
                                                </span>{' '}
                                                <time dateTime={detailStatus.latest.createdAt}>
                                                    {formatTimestamp(
                                                        detailStatus.latest.createdAt,
                                                        locale,
                                                    )}
                                                </time>
                                            </p>
                                        )}
                                    </div>

                                    {detailStatus.total === 0 ? (
                                        <p className="recovery-empty">
                                            {t('projects.detailEmpty')}
                                        </p>
                                    ) : (
                                        <div className="projects-detail__section">
                                            <h3 className="recovery-subtitle">
                                                {t('projects.detailHistoryTitle')}
                                            </h3>
                                            {detailHistory.length === 0 ? (
                                                <p className="recovery-empty">
                                                    {t('recovery.historyEmpty')}
                                                </p>
                                            ) : (
                                                <ul
                                                    className="projects-history"
                                                    aria-label={t('projects.detailHistoryTitle')}
                                                >
                                                    {detailHistory.map((operation) => (
                                                        <li key={operation.id}>
                                                            <span className="recovery-mono">
                                                                #{operation.id}
                                                            </span>
                                                            <span>
                                                                {t(
                                                                    OPERATION_KIND_LABEL[
                                                                        operation.kind
                                                                    ],
                                                                )}
                                                            </span>
                                                            <span
                                                                className={`recovery-badge recovery-badge--${statusClass(
                                                                    operation.status,
                                                                )}`}
                                                            >
                                                                {t(
                                                                    OPERATION_STATUS_LABEL[
                                                                        operation.status
                                                                    ],
                                                                )}
                                                            </span>
                                                            <time
                                                                className="projects-history__time"
                                                                dateTime={operation.createdAt}
                                                            >
                                                                {formatTimestamp(
                                                                    operation.createdAt,
                                                                    locale,
                                                                )}
                                                            </time>
                                                        </li>
                                                    ))}
                                                </ul>
                                            )}
                                        </div>
                                    )}
                                </>
                            ) : null}
                        </>
                    )}
                </section>
            )}

            {!loading && projects.length > 0 && (
                <RecoveryReadinessChart status={detailStatus} loading={detailLoading} />
            )}

            {removing !== null && (
                <div className="projects-dialog-backdrop">
                    <div
                        className="projects-dialog"
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="projects-dialog-title"
                        aria-describedby="projects-dialog-description"
                        ref={dialogRef}
                    >
                        <h2 className="recovery-panel__title" id="projects-dialog-title">
                            {t('projects.removeDialogTitle')}
                        </h2>
                        <div id="projects-dialog-description">
                            <p className="projects-dialog__lead">
                                {t('projects.removeDialogLead')}
                            </p>
                            <p className="recovery-panel__hint">
                                {t('projects.removeDialogDetail')}
                            </p>
                            <p className="recovery-mono projects-dialog__root">
                                {removing.root}
                            </p>
                        </div>

                        {removeError !== null && (
                            <p className="recovery-field__error" role="alert">
                                {removeError}
                            </p>
                        )}

                        <div className="recovery-actions projects-dialog__actions">
                            <button
                                type="button"
                                className="recovery-button recovery-button--primary"
                                disabled={removePending}
                                aria-busy={removePending}
                                onClick={() => void handleRemove()}
                            >
                                {removePending
                                    ? t('projects.removing')
                                    : t('projects.removeConfirm')}
                            </button>
                            <button
                                type="button"
                                className="recovery-button"
                                ref={cancelButtonRef}
                                disabled={removePending}
                                onClick={() => setRemoving(null)}
                            >
                                {t('projects.removeCancel')}
                            </button>
                        </div>
                    </div>
                </div>
            )}
        </section>
    );
}
