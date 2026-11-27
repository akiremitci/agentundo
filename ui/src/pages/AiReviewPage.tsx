/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AiReviewPage.tsx
 * Author: Ahmet Kiremitci
 * Description: AI review screen: scope, preview, progress, findings, diff and history
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useLocation } from 'react-router-dom';

import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    AiReviewDetailDto,
    AiReviewEventDto,
    AiReviewFileDiffDto,
    AiReviewFindingDto,
    AiReviewPreviewDto,
    AiReviewPreviewRequestDto,
    AiReviewSummaryDto,
    ProjectSummary,
} from '../ipc/types';
import {
    canStart,
    categoryLabelKey,
    categoryOptions,
    DEFAULT_SCOPE,
    diffRows,
    EMPTY_FINDING_FILTERS,
    FINDING_STATUSES,
    findingStatusLabelKey,
    findingTargetsHunk,
    filterFindings,
    formatReviewTime,
    hasActiveFilters,
    isScopeReady,
    isUrgentSeverity,
    needsChargeAcceptance,
    referenceLabelKey,
    recoveryRouteForFinding,
    REVIEW_CATEGORIES,
    REVIEW_SCOPE_KINDS,
    reviewFileKey,
    reviewPrefillFromState,
    reviewProgressPercent,
    reviewStatusLabelKey,
    scopeOption,
    SEVERITY_ORDER,
    severityLabelKey,
    sortFindings,
    toScopeRequest,
    totalFindings,
    type FindingFilters,
    type ReviewScopeSelection,
} from './aiReviewModel';

/** Event emitted by the desktop shell while a review runs. */
const REVIEW_EVENT = 'agentundo://review-event';

/** Default selected categories: the broad review plus the two safety ones. */
const DEFAULT_CATEGORIES: readonly string[] = ['general', 'security', 'bugs'];

function messageOf(cause: unknown): string {
    return cause instanceof Error ? cause.message : String(cause);
}

/** Running review state shown above the findings. */
interface RunningState {
    readonly reviewId: number;
    readonly status: string;
    readonly batchIndex: number;
    readonly batchTotal: number;
    readonly findings: number;
    readonly message: string | null;
}

/** Severity distribution bars. */
function SeverityBars({
    counts,
    label,
}: {
    readonly counts: Readonly<Record<string, number>>;
    readonly label: (severity: string) => string;
}) {
    const total = Object.values(counts).reduce((sum, value) => sum + value, 0);
    return (
        <div className="review-severity">
            {SEVERITY_ORDER.map((severity) => {
                const value = counts[severity] ?? 0;
                const share = total === 0 ? 0 : Math.round((value / total) * 100);
                return (
                    <div className="review-severity__row" key={severity} data-severity={severity}>
                        <span className="review-severity__label">{label(severity)}</span>
                        <span className="review-severity__track" aria-hidden="true">
                            <span className="review-severity__bar" style={{ width: `${share}%` }} />
                        </span>
                        <span className="review-severity__value">{value}</span>
                    </div>
                );
            })}
        </div>
    );
}

/** One finding row of the list. */
function FindingRow({
    finding,
    selected,
    onSelect,
}: {
    readonly finding: AiReviewFindingDto;
    readonly selected: boolean;
    readonly onSelect: () => void;
}) {
    const { t } = useI18n();
    return (
        <li>
            <button
                type="button"
                className={selected ? 'review-finding review-finding--selected' : 'review-finding'}
                data-severity={finding.severity}
                aria-current={selected ? 'true' : undefined}
                onClick={onSelect}
            >
                <span className={`review-badge review-badge--${finding.severity}`}>
                    {t(severityLabelKey(finding.severity))}
                </span>
                <span className="review-finding__body">
                    <span className="review-finding__title">{finding.title}</span>
                    <span className="review-finding__meta">
                        {finding.path ?? t('review.detailTitle')}
                        {finding.lineStart !== null ? ` · ${t('review.lines').replace('{start}', String(finding.lineStart)).replace('{end}', String(finding.lineEnd ?? finding.lineStart))}` : ''}
                    </span>
                </span>
                <span className="review-finding__status">
                    {t(findingStatusLabelKey(finding.status))}
                </span>
            </button>
        </li>
    );
}

/** Diff panel of the selected finding or file. */
function DiffPanel({
    diff,
    loading,
    error,
    finding,
    onRetry,
}: {
    readonly diff: AiReviewFileDiffDto | null;
    readonly loading: boolean;
    readonly error: string | null;
    readonly finding: AiReviewFindingDto | null;
    readonly onRetry: () => void;
}) {
    const { t } = useI18n();
    const rows = useMemo(() => (diff === null ? [] : diffRows(diff.hunks)), [diff]);
    return (
        <section className="review-panel review-diff" aria-label={t('review.diffTitle')}>
            <div className="review-panel__head">
                <h3 className="review-panel__title">{t('review.diffTitle')}</h3>
                <span className="review-panel__hint">{t('review.diffHint')}</span>
            </div>
            {diff !== null && (
                <p className="review-diff__path">
                    {diff.path} · <span>{diff.language}</span>
                </p>
            )}
            {loading ? (
                <p className="review-note">{t('review.diffLoading')}</p>
            ) : error !== null ? (
                <div className="review-empty">
                    <p>{t('review.diffError')}</p>
                    <p className="review-error">{error}</p>
                    <button type="button" className="review-button" onClick={onRetry}>
                        {t('review.retry')}
                    </button>
                </div>
            ) : diff === null ? (
                <p className="review-note">{t('review.selectFindingHint')}</p>
            ) : rows.length === 0 ? (
                <p className="review-note">{t('review.noHunks')}</p>
            ) : (
                <ol className="review-diff__rows">
                    {rows.map((row) => {
                        const highlighted =
                            finding !== null &&
                            diff !== null &&
                            findingTargetsHunk(finding, diff.changeSetId, row.hunkIndex);
                        return (
                            <li
                                key={row.key}
                                className={`review-diff__row review-diff__row--${row.kind}${highlighted ? ' review-diff__row--target' : ''}`}
                            >
                                <span className="review-diff__line">{row.oldLine ?? ''}</span>
                                <span className="review-diff__line">{row.newLine ?? ''}</span>
                                <code>{row.text}</code>
                            </li>
                        );
                    })}
                </ol>
            )}
        </section>
    );
}

export function AiReviewPage() {
    const { t, locale } = useI18n();
    const location = useLocation();
    const prefill = useRef(reviewPrefillFromState(location.state));

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [projectId, setProjectId] = useState(
        prefill.current?.projectId ?? 0,
    );
    const [profiles, setProfiles] = useState<readonly { id: string; name: string }[]>([]);
    const [profileId, setProfileId] = useState<string>('');
    const [providers, setProviders] = useState<Awaited<ReturnType<typeof ipc.providerList>>>([]);
    const [providerId, setProviderId] = useState(0);
    const [model, setModel] = useState('');
    const [categories, setCategories] = useState<readonly string[]>(DEFAULT_CATEGORIES);
    const [scope, setScope] = useState<ReviewScopeSelection>(
        prefill.current?.scope ?? DEFAULT_SCOPE,
    );
    const [scopeValue, setScopeValue] = useState(prefill.current?.scope.value ?? '');

    const [preview, setPreview] = useState<AiReviewPreviewDto | null>(null);
    const [previewing, setPreviewing] = useState(false);
    const [previewError, setPreviewError] = useState<string | null>(null);
    const [confirmed, setConfirmed] = useState(false);
    const [chargeAccepted, setChargeAccepted] = useState(false);
    const [starting, setStarting] = useState(false);
    const [startError, setStartError] = useState<string | null>(null);

    const [running, setRunning] = useState<RunningState | null>(null);
    const [history, setHistory] = useState<readonly AiReviewSummaryDto[]>([]);
    const [detail, setDetail] = useState<AiReviewDetailDto | null>(null);
    const [selectedReviewId, setSelectedReviewId] = useState<number | null>(null);
    const [selectedFindingId, setSelectedFindingId] = useState<number | null>(null);
    const [filters, setFilters] = useState<FindingFilters>(EMPTY_FINDING_FILTERS);
    const [statusChoice, setStatusChoice] = useState<AiReviewFindingDto['status']>('open');
    const [statusNote, setStatusNote] = useState('');
    const [savingStatus, setSavingStatus] = useState(false);
    const [diff, setDiff] = useState<AiReviewFileDiffDto | null>(null);
    const [diffLoading, setDiffLoading] = useState(false);
    const [diffError, setDiffError] = useState<string | null>(null);
    const [error, setError] = useState<string | null>(null);

    const selectedFinding = useMemo(
        () => detail?.findings.find((finding) => finding.id === selectedFindingId) ?? null,
        [detail, selectedFindingId],
    );

    useEffect(() => {
        let active = true;
        void (async () => {
            try {
                const loaded = await ipc.listProjects();
                if (!active) {
                    return;
                }
                setProjects(loaded);
                setProjectId((current) => {
                    if (current !== 0 && loaded.some((project) => project.id === current)) {
                        return current;
                    }
                    return loaded[0]?.id ?? 0;
                });
            } catch (cause) {
                if (active) {
                    setError(messageOf(cause));
                }
            }
        })();
        return () => {
            active = false;
        };
    }, []);

    useEffect(() => {
        let active = true;
        void (async () => {
            try {
                const loaded = await ipc.providerList();
                if (!active) {
                    return;
                }
                setProviders(loaded);
                const first = loaded.find((provider) => provider.enabled) ?? loaded[0];
                if (first !== undefined) {
                    setProviderId((current) => current || first.id);
                }
            } catch (cause) {
                if (active) {
                    setError(messageOf(cause));
                }
            }
        })();
        return () => {
            active = false;
        };
    }, []);

    useEffect(() => {
        if (projectId === 0) {
            setProfiles([]);
            setHistory([]);
            return;
        }
        let active = true;
        void (async () => {
            try {
                const [loadedProfiles, loadedHistory] = await Promise.all([
                    ipc.listProfiles(projectId),
                    ipc.reviewHistory({ projectId }),
                ]);
                if (!active) {
                    return;
                }
                setProfiles(
                    loadedProfiles.profiles.map((profile) => ({
                        id: profile.id,
                        name: profile.name,
                    })),
                );
                setHistory(loadedHistory);
            } catch (cause) {
                if (active) {
                    setError(messageOf(cause));
                }
            }
        })();
        return () => {
            active = false;
        };
    }, [projectId]);

    useEffect(() => {
        const provider = providers.find((entry) => entry.id === providerId);
        if (provider === undefined) {
            setModel('');
            return;
        }
        const available = provider.models.map((entry) => entry.model);
        setModel((current) => {
            if (current !== '' && available.includes(current)) {
                return current;
            }
            return provider.defaultModel ?? available[0] ?? '';
        });
    }, [providers, providerId]);

    useEffect(() => {
        if (!isTauriRuntime()) {
            return;
        }
        let dispose: (() => void) | undefined;
        let cancelled = false;
        void import('@tauri-apps/api/event')
            .then(({ listen }) =>
                listen<AiReviewEventDto>(REVIEW_EVENT, (event) => {
                    const payload = event.payload;
                    setRunning((current) => {
                        if (current !== null && current.reviewId !== payload.reviewId) {
                            return current;
                        }
                        return {
                            reviewId: payload.reviewId,
                            status: payload.status,
                            batchIndex: payload.batchIndex,
                            batchTotal: payload.batchTotal,
                            findings: payload.findings,
                            message: payload.message,
                        };
                    });
                    if (
                        ['completed', 'failed', 'cancelled', 'interrupted'].includes(
                            payload.status,
                        )
                    ) {
                        void refreshHistory(payload.reviewId);
                    }
                }),
            )
            .then((unlisten) => {
                if (cancelled) {
                    unlisten();
                    return;
                }
                dispose = unlisten;
            });
        return () => {
            cancelled = true;
            dispose?.();
        };
        // `refreshHistory` is stable enough for the lifetime of the screen.
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);

    const refreshHistory = useCallback(
        async (openId?: number) => {
            if (projectId === 0) {
                return;
            }
            try {
                const rows = await ipc.reviewHistory({ projectId });
                setHistory(rows);
                const target = openId ?? rows[0]?.id;
                if (target !== undefined) {
                    await openReview(target);
                }
            } catch (cause) {
                setError(messageOf(cause));
            }
        },
        // `openReview` is defined below and only depends on the same values.
        // eslint-disable-next-line react-hooks/exhaustive-deps
        [projectId],
    );

    const openReview = useCallback(async (reviewId: number) => {
        try {
            const loaded = await ipc.reviewDetail(reviewId);
            setDetail(loaded);
            setSelectedReviewId(reviewId);
            const first = sortFindings(loaded.findings)[0] ?? null;
            setSelectedFindingId(first?.id ?? null);
            setStatusChoice(first?.status ?? 'open');
            setStatusNote('');
        } catch (cause) {
            setError(messageOf(cause));
        }
    }, []);

    useEffect(() => {
        if (detail === null || selectedFinding === null) {
            setDiff(null);
            setDiffError(null);
            return;
        }
        if (selectedFinding.changeSetId === null || selectedFinding.path === null) {
            setDiff(null);
            setDiffError(null);
            return;
        }
        let active = true;
        setDiffLoading(true);
        setDiffError(null);
        void (async () => {
            try {
                const loaded = await ipc.reviewFileDiff(
                    detail.review.id,
                    selectedFinding.changeSetId as number,
                    selectedFinding.path as string,
                );
                if (active) {
                    setDiff(loaded);
                }
            } catch (cause) {
                if (active) {
                    setDiffError(messageOf(cause));
                }
            } finally {
                if (active) {
                    setDiffLoading(false);
                }
            }
        })();
        return () => {
            active = false;
        };
    }, [detail, selectedFinding]);

    const request = useMemo<AiReviewPreviewRequestDto | null>(() => {
        if (projectId === 0 || providerId === 0 || model === '' || categories.length === 0) {
            return null;
        }
        return {
            projectId,
            scope: toScopeRequest({ ...scope, value: scopeValue }),
            categories,
            profileId: profileId === '' ? null : profileId,
            providerId,
            model,
        };
    }, [projectId, scope, scopeValue, categories, profileId, providerId, model]);

    const provider = providers.find((entry) => entry.id === providerId);
    const activeProvider = provider !== undefined && provider.enabled;

    const handlePreview = async () => {
        if (request === null) {
            return;
        }
        setPreviewing(true);
        setPreviewError(null);
        setStartError(null);
        setConfirmed(false);
        setChargeAccepted(false);
        try {
            const loaded = await ipc.reviewPreview(request);
            setPreview(loaded);
        } catch (cause) {
            setPreview(null);
            setPreviewError(messageOf(cause));
        } finally {
            setPreviewing(false);
        }
    };

    const handleStart = async () => {
        if (request === null || preview === null) {
            return;
        }
        setStarting(true);
        setStartError(null);
        try {
            const started = await ipc.reviewStart({
                ...request,
                confirmExternal: confirmed,
                allowUnverifiedModel: chargeAccepted,
            });
            setRunning({
                reviewId: started.reviewId,
                status: 'running',
                batchIndex: 0,
                batchTotal: started.batchCount,
                findings: 0,
                message: null,
            });
        } catch (cause) {
            setStartError(messageOf(cause));
        } finally {
            setStarting(false);
        }
    };

    const handleCancel = async () => {
        if (running === null) {
            return;
        }
        try {
            await ipc.reviewCancel(running.reviewId);
            setRunning((current) =>
                current === null ? null : { ...current, status: 'cancelled' },
            );
        } catch (cause) {
            setStartError(messageOf(cause));
        }
    };

    const handleStatusSave = async () => {
        if (selectedFinding === null) {
            return;
        }
        setSavingStatus(true);
        try {
            const updated = await ipc.findingStatus({
                findingId: selectedFinding.id,
                status: statusChoice,
                note: statusNote.trim() === '' ? null : statusNote.trim(),
            });
            setDetail((current) =>
                current === null
                    ? current
                    : {
                          ...current,
                          findings: current.findings.map((finding) =>
                              finding.id === updated.id ? updated : finding,
                          ),
                      },
            );
            setStatusNote('');
            void refreshHistory(selectedReviewId ?? undefined);
        } catch (cause) {
            setError(messageOf(cause));
        } finally {
            setSavingStatus(false);
        }
    };

    const toggleCategory = (category: string) => {
        setCategories((current) =>
            current.includes(category)
                ? current.filter((entry) => entry !== category)
                : [...current, category],
        );
        setPreview(null);
        setConfirmed(false);
    };

    const scopeKind = scopeOption(scope.kind);
    const previewFiles = preview?.files ?? [];
    const counts = useMemo(
        () =>
            (detail?.findings ?? []).reduce<Record<string, number>>((accumulator, finding) => {
                accumulator[finding.severity] = (accumulator[finding.severity] ?? 0) + 1;
                return accumulator;
            }, {}),
        [detail],
    );
    const visibleFindings = useMemo(
        () => sortFindings(filterFindings(detail?.findings ?? [], filters)),
        [detail, filters],
    );
    const categoriesInDetail = useMemo(
        () => categoryOptions(detail?.findings ?? []),
        [detail],
    );
    const progress = running === null
        ? 0
        : reviewProgressPercent(
              running.batchIndex,
              running.batchTotal,
              ['completed', 'failed', 'cancelled', 'interrupted'].includes(running.status),
          );

    return (
        <section className="review" aria-labelledby="review-title">
            <header className="review-hero">
                <div>
                    <p className="review-eyebrow">{t('review.eyebrow')}</p>
                    <h1 id="review-title">{t('sections.review.title')}</h1>
                    <p>{t('sections.review.description')}</p>
                </div>
                <Link className="review-button review-button--ghost" to="/providers">
                    {t('review.manageProviders')}
                </Link>
            </header>

            {error !== null && (
                <div className="review-error-banner" role="alert">
                    <span>{error}</span>
                    <button type="button" className="review-button review-button--ghost" onClick={() => setError(null)}>
                        {t('review.retry')}
                    </button>
                </div>
            )}

            {projects.length === 0 ? (
                <div className="review-empty-state">
                    <h2>{t('review.noProjects')}</h2>
                    <p>{t('review.browserPreviewNote')}</p>
                </div>
            ) : (
                <>
                    <div className="review-controls">
                        <section className="review-panel" aria-label={t('review.scopeTitle')}>
                            <div className="review-panel__head">
                                <h2 className="review-panel__title">{t('review.scopeTitle')}</h2>
                                <span className="review-panel__hint">{t('review.scopeHint')}</span>
                            </div>
                            <div className="review-form">
                                <label className="review-field">
                                    <span>{t('review.projectLabel')}</span>
                                    <select
                                        value={projectId === 0 ? '' : String(projectId)}
                                        onChange={(event) => {
                                            setProjectId(Number(event.target.value));
                                            setPreview(null);
                                            setConfirmed(false);
                                            setDetail(null);
                                            setSelectedReviewId(null);
                                            setSelectedFindingId(null);
                                        }}
                                    >
                                        {projects.map((entry) => (
                                            <option key={entry.id} value={entry.id}>
                                                {entry.name}
                                            </option>
                                        ))}
                                    </select>
                                </label>
                                <label className="review-field">
                                    <span>{t('review.scopeTitle')}</span>
                                    <select
                                        value={scope.kind}
                                        onChange={(event) => {
                                            const kind = event.target.value as ReviewScopeSelection['kind'];
                                            setScope({ kind, value: '' });
                                            setScopeValue('');
                                            setPreview(null);
                                            setConfirmed(false);
                                        }}
                                    >
                                        {REVIEW_SCOPE_KINDS.map((option) => (
                                            <option key={option.kind} value={option.kind}>
                                                {t(option.labelKey)}
                                            </option>
                                        ))}
                                    </select>
                                </label>
                                {!scopeKind.valueless && (
                                    <label className="review-field">
                                        <span>{t(scopeKind.labelKey)}</span>
                                        <input
                                            type="text"
                                            value={scopeValue}
                                            placeholder={t(scopeKind.placeholderKey)}
                                            onChange={(event) => {
                                                setScopeValue(event.target.value);
                                                setPreview(null);
                                                setConfirmed(false);
                                            }}
                                        />
                                    </label>
                                )}
                            </div>

                            <h3 className="review-panel__title">{t('review.categoriesTitle')}</h3>
                            <p className="review-note">{t('review.categoriesHint')}</p>
                            <div className="review-categories">
                                {REVIEW_CATEGORIES.map((category) => (
                                    <label className="review-check" key={category}>
                                        <input
                                            type="checkbox"
                                            checked={categories.includes(category)}
                                            onChange={() => toggleCategory(category)}
                                        />
                                        <span>{t(categoryLabelKey(category))}</span>
                                    </label>
                                ))}
                            </div>

                            <div className="review-form">
                                <label className="review-field">
                                    <span>{t('review.profileTitle')}</span>
                                    <select
                                        value={profileId}
                                        onChange={(event) => {
                                            setProfileId(event.target.value);
                                            setPreview(null);
                                        }}
                                    >
                                        <option value="">{t('review.profileAuto')}</option>
                                        {profiles.map((entry) => (
                                            <option key={entry.id} value={entry.id}>
                                                {entry.name}
                                            </option>
                                        ))}
                                    </select>
                                    <small>{t('review.profileHint')}</small>
                                </label>
                                <label className="review-field">
                                    <span>{t('review.providerTitle')}</span>
                                    <select
                                        value={providerId === 0 ? '' : String(providerId)}
                                        onChange={(event) => {
                                            setProviderId(Number(event.target.value));
                                            setPreview(null);
                                            setConfirmed(false);
                                        }}
                                    >
                                        <option value="">{t('review.selectProvider')}</option>
                                        {providers.map((entry) => (
                                            <option key={entry.id} value={entry.id} disabled={!entry.enabled}>
                                                {entry.label}
                                            </option>
                                        ))}
                                    </select>
                                </label>
                                <label className="review-field">
                                    <span>{t('review.selectModel')}</span>
                                    <select
                                        value={model}
                                        onChange={(event) => {
                                            setModel(event.target.value);
                                            setPreview(null);
                                            setConfirmed(false);
                                        }}
                                    >
                                        <option value="">{t('review.selectModel')}</option>
                                        {(provider?.models ?? []).map((entry) => (
                                            <option key={entry.model} value={entry.model}>
                                                {entry.model}
                                                {entry.verifiedFree ? ` · ${t('review.modelFreeVerified')}` : ''}
                                            </option>
                                        ))}
                                    </select>
                                </label>
                            </div>
                            {provider !== undefined && (
                                <p className="review-note">
                                    {provider.isLocal ? t('review.localEndpoint') : t('review.externalEndpoint')}
                                    {' · '}
                                    {provider.models.find((entry) => entry.model === model)?.verifiedFree
                                        ? t('review.modelFreeVerified')
                                        : t('review.modelUnverified')}
                                </p>
                            )}
                            {providers.length === 0 && (
                                <p className="review-note">
                                    {t('review.noProviders')}{' '}
                                    <Link to="/providers">{t('review.manageProviders')}</Link>
                                </p>
                            )}
                            <div className="review-actions">
                                <button
                                    type="button"
                                    className="review-button"
                                    disabled={
                                        previewing ||
                                        request === null ||
                                        !isScopeReady({ ...scope, value: scopeValue }) ||
                                        !activeProvider
                                    }
                                    onClick={() => void handlePreview()}
                                >
                                    {previewing ? t('review.previewing') : t('review.previewAction')}
                                </button>
                            </div>
                            {previewError !== null && (
                                <div className="review-empty" role="alert">
                                    <strong>{t('review.previewErrorTitle')}</strong>
                                    <p className="review-error">{previewError}</p>
                                </div>
                            )}
                        </section>

                        <section className="review-panel" aria-label={t('review.previewTitle')}>
                            <div className="review-panel__head">
                                <h2 className="review-panel__title">{t('review.previewTitle')}</h2>
                                <span className="review-panel__hint">{t('review.previewHint')}</span>
                            </div>
                            {preview === null ? (
                                <p className="review-note">{t('review.previewEmpty')}</p>
                            ) : (
                                <>
                                    <dl className="review-facts">
                                        <div>
                                            <dt>{t('review.changeSets')}</dt>
                                            <dd>{preview.changeSetCount}</dd>
                                        </div>
                                        <div>
                                            <dt>{t('review.files')}</dt>
                                            <dd>{preview.fileCount}</dd>
                                        </div>
                                        <div>
                                            <dt>{t('review.estimatedTokens')}</dt>
                                            <dd>{preview.estimate.inputTokens.toLocaleString(locale)}</dd>
                                        </div>
                                        <div>
                                            <dt>{t('review.estimatedCost')}</dt>
                                            <dd>
                                                {preview.estimate.priceKnown && preview.estimate.cost !== null
                                                    ? `${preview.estimate.cost} ${preview.estimate.currency ?? ''}`
                                                    : t('review.costUnknown')}
                                            </dd>
                                        </div>
                                        <div>
                                            <dt>{t('review.providerTitle')}</dt>
                                            <dd>{preview.providerLabel}</dd>
                                        </div>
                                        <div>
                                            <dt>{t('review.historyModel')}</dt>
                                            <dd>{preview.model}</dd>
                                        </div>
                                        <div>
                                            <dt>{t('review.profileTitle')}</dt>
                                            <dd>{preview.profileName ?? t('review.profileNone')}</dd>
                                        </div>
                                        <div>
                                            <dt>{t('review.categoriesTitle')}</dt>
                                            <dd>{preview.categories.map((category) => t(categoryLabelKey(category))).join(', ')}</dd>
                                        </div>
                                    </dl>

                                    <p className="review-note">
                                        <strong>{t('review.dataScope')}: </strong>
                                        {preview.providerIsLocal
                                            ? t('review.dataScopeLocal')
                                            : t('review.dataScopeExternal')}
                                    </p>

                                    <div className="review-lists">
                                        <div>
                                            <h3 className="review-panel__title">{t('review.files')}</h3>
                                            <ul className="review-files">
                                                {previewFiles.map((file) => (
                                                    <li key={reviewFileKey(file.changeSetId, file.path)}>
                                                        <span className="review-files__path">{file.path}</span>
                                                        <span className="review-files__meta">
                                                            {file.changeKind} · {file.language} · +{file.insertions} −{file.deletions}
                                                        </span>
                                                    </li>
                                                ))}
                                            </ul>
                                        </div>
                                        <div>
                                            <h3 className="review-panel__title">{t('review.secretsTitle')}</h3>
                                            <p className="review-note">{t('review.secretsHint')}</p>
                                            {preview.secrets.length === 0 ? (
                                                <p className="review-note">—</p>
                                            ) : (
                                                <ul className="review-warnings">
                                                    {preview.secrets.map((secret) => (
                                                        <li key={secret.kind}>
                                                            <strong>{secret.kind}</strong> × {secret.count}
                                                            <span>{secret.paths.join(', ')}</span>
                                                        </li>
                                                    ))}
                                                </ul>
                                            )}
                                            <h3 className="review-panel__title">{t('review.omittedTitle')}</h3>
                                            <p className="review-note">{t('review.omittedHint')}</p>
                                            {preview.omitted.length === 0 ? (
                                                <p className="review-note">—</p>
                                            ) : (
                                                <ul className="review-warnings">
                                                    {preview.omitted.map((entry, index) => (
                                                        <li key={`${entry.path}:${index}`}>
                                                            <strong>{entry.path}</strong>
                                                            <span>{entry.reason}</span>
                                                        </li>
                                                    ))}
                                                </ul>
                                            )}
                                        </div>
                                    </div>

                                    <div className="review-consent">
                                        <label className="review-check">
                                            <input
                                                type="checkbox"
                                                checked={confirmed}
                                                onChange={(event) => setConfirmed(event.target.checked)}
                                            />
                                            <span>{t('review.confirmPreview')}</span>
                                        </label>
                                        {needsChargeAcceptance(preview) && (
                                            <label className="review-check review-check--warning">
                                                <input
                                                    type="checkbox"
                                                    checked={chargeAccepted}
                                                    onChange={(event) => setChargeAccepted(event.target.checked)}
                                                />
                                                <span>{t('review.acceptCharge')}</span>
                                            </label>
                                        )}
                                    </div>
                                    <div className="review-actions">
                                        <button
                                            type="button"
                                            className="review-button review-button--primary"
                                            disabled={starting || !canStart(preview, confirmed, chargeAccepted)}
                                            onClick={() => void handleStart()}
                                        >
                                            {starting ? t('review.starting') : t('review.start')}
                                        </button>
                                        {running !== null && running.status === 'running' && (
                                            <button
                                                type="button"
                                                className="review-button review-button--ghost"
                                                onClick={() => void handleCancel()}
                                            >
                                                {t('review.cancel')}
                                            </button>
                                        )}
                                    </div>
                                    {!confirmed && (
                                        <p className="review-note">{t('review.consentMissing')}</p>
                                    )}
                                    {startError !== null && (
                                        <p className="review-error" role="alert">
                                            {t('review.startError')}: {startError}
                                        </p>
                                    )}
                                </>
                            )}
                            {running !== null && (
                                <div className="review-progress">
                                    <div className="review-progress__head">
                                        <span>{t('review.running')}</span>
                                        <span>{progress}%</span>
                                    </div>
                                    <span className="review-progress__track" aria-hidden="true">
                                        <span className="review-progress__bar" style={{ width: `${progress}%` }} />
                                    </span>
                                    <p className="review-note">
                                        {t('review.batchProgress')
                                            .replace('{index}', String(Math.min(running.batchIndex + 1, running.batchTotal)))
                                            .replace('{total}', String(running.batchTotal))}
                                        {' · '}
                                        {t('review.findingsSoFar').replace('{count}', String(running.findings))}
                                        {' · '}
                                        {t(reviewStatusLabelKey(running.status))}
                                    </p>
                                    <p className="review-note">{t('review.cancelHint')}</p>
                                </div>
                            )}
                        </section>
                    </div>

                    <div className="review-workspace">
                        <section className="review-panel review-history" aria-label={t('review.historyTitle')}>
                            <div className="review-panel__head">
                                <h2 className="review-panel__title">{t('review.historyTitle')}</h2>
                                <span className="review-panel__hint">{t('review.historyHint')}</span>
                            </div>
                            {history.length === 0 ? (
                                <p className="review-note">{t('review.noHistoryRows')}</p>
                            ) : (
                                <ul className="review-history__list">
                                    {history.map((review) => (
                                        <li key={review.id}>
                                            <button
                                                type="button"
                                                className={
                                                    selectedReviewId === review.id
                                                        ? 'review-history__row review-history__row--selected'
                                                        : 'review-history__row'
                                                }
                                                onClick={() => void openReview(review.id)}
                                            >
                                                <span className="review-history__when">
                                                    {formatReviewTime(review.startedAt, locale)}
                                                </span>
                                                <span className="review-history__model">
                                                    {review.actualModel ?? review.model}
                                                    {review.actualModel !== null && review.actualModel !== review.model
                                                        ? ` (${review.model})`
                                                        : ''}
                                                </span>
                                                <span className="review-history__count">
                                                    {totalFindings(review.severityCounts)}
                                                </span>
                                                <span className={`review-badge review-badge--run-${review.status}`}>
                                                    {t(reviewStatusLabelKey(review.status))}
                                                </span>
                                                {review.stale && (
                                                    <span className="review-badge review-badge--stale" title={t('review.staleHint')}>
                                                        {t('review.stale')}
                                                    </span>
                                                )}
                                                {review.partial && (
                                                    <span className="review-badge review-badge--partial" title={t('review.partialHint')}>
                                                        {t('review.partial')}
                                                    </span>
                                                )}
                                            </button>
                                        </li>
                                    ))}
                                </ul>
                            )}
                        </section>

                        <section className="review-panel review-findings" aria-label={t('review.findingsTitle')}>
                            <div className="review-panel__head">
                                <h2 className="review-panel__title">{t('review.findingsTitle')}</h2>
                                <span className="review-panel__hint">{t('review.findingsHint')}</span>
                            </div>
                            {detail === null ? (
                                <p className="review-note">{t('review.selectFindingHint')}</p>
                            ) : (
                                <>
                                    <div className="review-summary">
                                        <SeverityBars counts={counts} label={(severity) => t(severityLabelKey(severity))} />
                                        <dl className="review-facts review-facts--compact">
                                            <div>
                                                <dt>{t('review.historyStatus')}</dt>
                                                <dd>{t(reviewStatusLabelKey(detail.review.status))}</dd>
                                            </div>
                                            <div>
                                                <dt>{t('review.tokens')}</dt>
                                                <dd>
                                                    {detail.review.tokensInput}/{detail.review.tokensOutput}
                                                </dd>
                                            </div>
                                            <div>
                                                <dt>{t('review.reviewModel')}</dt>
                                                <dd>{detail.review.actualModel ?? detail.review.model}</dd>
                                            </div>
                                            <div>
                                                <dt>{t('review.changeSets')}</dt>
                                                <dd>{detail.files.length}</dd>
                                            </div>
                                        </dl>
                                    </div>
                                    {detail.review.error !== null && (
                                        <p className="review-error">{t('review.errorLabel')}: {detail.review.error}</p>
                                    )}
                                    <div className="review-filters">
                                        <label className="review-field">
                                            <span>{t('review.filterSeverity')}</span>
                                            <select
                                                value={filters.severity}
                                                onChange={(event) =>
                                                    setFilters({
                                                        ...filters,
                                                        severity: event.target.value as FindingFilters['severity'],
                                                    })
                                                }
                                            >
                                                <option value="all">{t('review.all')}</option>
                                                {SEVERITY_ORDER.map((severity) => (
                                                    <option key={severity} value={severity}>
                                                        {t(severityLabelKey(severity))}
                                                    </option>
                                                ))}
                                            </select>
                                        </label>
                                        <label className="review-field">
                                            <span>{t('review.filterStatus')}</span>
                                            <select
                                                value={filters.status}
                                                onChange={(event) =>
                                                    setFilters({
                                                        ...filters,
                                                        status: event.target.value as FindingFilters['status'],
                                                    })
                                                }
                                            >
                                                <option value="all">{t('review.all')}</option>
                                                {FINDING_STATUSES.map((status) => (
                                                    <option key={status} value={status}>
                                                        {t(findingStatusLabelKey(status))}
                                                    </option>
                                                ))}
                                            </select>
                                        </label>
                                        <label className="review-field">
                                            <span>{t('review.filterCategory')}</span>
                                            <select
                                                value={filters.category}
                                                onChange={(event) => setFilters({ ...filters, category: event.target.value })}
                                            >
                                                <option value="all">{t('review.all')}</option>
                                                {categoriesInDetail.map((category) => (
                                                    <option key={category} value={category}>
                                                        {t(categoryLabelKey(category))}
                                                    </option>
                                                ))}
                                            </select>
                                        </label>
                                        <label className="review-field">
                                            <span>{t('review.filterText')}</span>
                                            <input
                                                type="search"
                                                value={filters.text}
                                                placeholder={t('review.filterTextPlaceholder')}
                                                onChange={(event) => setFilters({ ...filters, text: event.target.value })}
                                            />
                                        </label>
                                        {hasActiveFilters(filters) && (
                                            <button
                                                type="button"
                                                className="review-button review-button--ghost"
                                                onClick={() => setFilters(EMPTY_FINDING_FILTERS)}
                                            >
                                                {t('review.clearFilters')}
                                            </button>
                                        )}
                                    </div>
                                    {visibleFindings.length === 0 ? (
                                        <p className="review-note">
                                            {detail.findings.length === 0 ? t('review.noFindings') : t('review.noFilteredFindings')}
                                        </p>
                                    ) : (
                                        <ul className="review-findings__list">
                                            {visibleFindings.map((finding) => (
                                                <FindingRow
                                                    key={finding.id}
                                                    finding={finding}
                                                    selected={finding.id === selectedFindingId}
                                                    onSelect={() => {
                                                        setSelectedFindingId(finding.id);
                                                        setStatusChoice(finding.status);
                                                        setStatusNote('');
                                                    }}
                                                />
                                            ))}
                                        </ul>
                                    )}
                                    <p className="review-note">{t('review.reviewNote')}</p>
                                    <p className="review-note">{t('review.deleteHint')}</p>
                                </>
                            )}
                        </section>
                    </div>

                    {detail !== null && selectedFinding !== null && (
                        <div className="review-detail">
                            <section className="review-panel review-finding-detail" aria-label={t('review.detailTitle')}>
                                <div className="review-panel__head">
                                    <h2 className="review-panel__title">{t('review.detailTitle')}</h2>
                                    <span className={`review-badge review-badge--${selectedFinding.severity}`}>
                                        {t(severityLabelKey(selectedFinding.severity))}
                                    </span>
                                </div>
                                <h3 className={isUrgentSeverity(selectedFinding.severity) ? 'review-detail__title review-detail__title--urgent' : 'review-detail__title'}>
                                    {selectedFinding.title}
                                </h3>
                                <p className="review-detail__meta">
                                    {t(categoryLabelKey(selectedFinding.category))}
                                    {selectedFinding.path !== null ? ` · ${selectedFinding.path}` : ''}
                                    {selectedFinding.lineStart !== null
                                        ? ` · ${t('review.lines').replace('{start}', String(selectedFinding.lineStart)).replace('{end}', String(selectedFinding.lineEnd ?? selectedFinding.lineStart))}`
                                        : ''}
                                </p>
                                <p>{selectedFinding.description}</p>
                                {selectedFinding.evidence !== null && (
                                    <>
                                        <h4>{t('review.evidence')}</h4>
                                        <pre className="review-quote">{selectedFinding.evidence}</pre>
                                    </>
                                )}
                                {selectedFinding.explanation !== null && (
                                    <>
                                        <h4>{t('review.explanation')}</h4>
                                        <p>{selectedFinding.explanation}</p>
                                    </>
                                )}
                                {selectedFinding.suggestedFix !== null && (
                                    <>
                                        <h4>{t('review.suggestedFix')}</h4>
                                        <pre className="review-quote">{selectedFinding.suggestedFix}</pre>
                                    </>
                                )}
                                <dl className="review-facts review-facts--compact">
                                    <div>
                                        <dt>{t('review.reference')}</dt>
                                        <dd>{t(referenceLabelKey(selectedFinding.referenceStatus))}</dd>
                                    </div>
                                    <div>
                                        <dt>{t('review.confidence')}</dt>
                                        <dd>
                                            {selectedFinding.confidence === null
                                                ? '—'
                                                : `${Math.round(selectedFinding.confidence * 100)}%`}
                                        </dd>
                                    </div>
                                    <div>
                                        <dt>{t('review.reviewModel')}</dt>
                                        <dd>{selectedFinding.reviewModel}</dd>
                                    </div>
                                    <div>
                                        <dt>{t('review.changeSet')}</dt>
                                        <dd>{selectedFinding.changeSetId ?? '—'}</dd>
                                    </div>
                                    <div>
                                        <dt>{t('review.hunk')}</dt>
                                        <dd>{selectedFinding.hunkIndex ?? '—'}</dd>
                                    </div>
                                    <div>
                                        <dt>{t('review.historyWhen')}</dt>
                                        <dd>{formatReviewTime(selectedFinding.createdAt, locale)}</dd>
                                    </div>
                                </dl>

                                <div className="review-status-form">
                                    <label className="review-field">
                                        <span>{t('review.statusAction')}</span>
                                        <select
                                            value={statusChoice}
                                            onChange={(event) =>
                                                setStatusChoice(event.target.value as AiReviewFindingDto['status'])
                                            }
                                        >
                                            {FINDING_STATUSES.map((status) => (
                                                <option key={status} value={status}>
                                                    {t(findingStatusLabelKey(status))}
                                                </option>
                                            ))}
                                        </select>
                                    </label>
                                    <label className="review-field">
                                        <span>{t('review.statusNote')}</span>
                                        <input
                                            type="text"
                                            value={statusNote}
                                            onChange={(event) => setStatusNote(event.target.value)}
                                        />
                                    </label>
                                    <button
                                        type="button"
                                        className="review-button"
                                        disabled={savingStatus || statusChoice === selectedFinding.status}
                                        onClick={() => void handleStatusSave()}
                                    >
                                        {t('review.saveStatus')}
                                    </button>
                                </div>
                                <p className="review-note">{t('review.resolvedNote')}</p>
                                {recoveryRouteForFinding(detail.review.projectId, selectedFinding) !== null && (
                                    <Link
                                        className="review-button review-button--ghost"
                                        to={recoveryRouteForFinding(detail.review.projectId, selectedFinding) as string}
                                    >
                                        {t('review.recoveryLink')}
                                    </Link>
                                )}
                                <Link
                                    className="review-button"
                                    to="/improvement"
                                    state={{
                                        projectId: detail.review.projectId,
                                        mode: 'finding',
                                        findingIds: [selectedFinding.id],
                                        reviewId: detail.review.id,
                                        scope: { kind: 'project', value: '' },
                                    }}
                                >
                                    {t('improvement.improveFinding')}
                                </Link>
                            </section>
                            <DiffPanel
                                diff={diff}
                                loading={diffLoading}
                                error={diffError}
                                finding={selectedFinding}
                                onRetry={() => setSelectedFindingId(selectedFinding.id)}
                            />
                        </div>
                    )}
                </>
            )}
        </section>
    );
}
