/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: CodeImprovementPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Code improvement screen: scope, preview, proposals, apply, undo and history
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useLocation } from 'react-router-dom';

import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    ImprovementApplicationDto,
    ImprovementApplyPreviewDto,
    ImprovementApplyRequestDto,
    ImprovementChangePlanDto,
    ImprovementDetailDto,
    ImprovementEventDto,
    ImprovementPreviewDto,
    ImprovementProposalDto,
    ImprovementRequestDto,
    ImprovementSessionDto,
} from '../ipc/improvement';
import type {
    AiReviewDetailDto,
    AiReviewScopeKind,
    AiReviewSummaryDto,
    ProjectSummary,
} from '../ipc/types';
import {
    DEFAULT_SCOPE,
    isScopeReady,
    REVIEW_SCOPE_KINDS,
    scopeOption,
    toScopeRequest,
    type ReviewScopeSelection,
} from './aiReviewModel';
import {
    applicationStatusLabelKey,
    DEFAULT_IMPROVEMENT_CATEGORIES,
    IMPROVEMENT_CATEGORIES,
    improvementCategoryLabelKey,
    improvementDiffRows,
    improvementProgressPercent,
    improvementStatusLabelKey,
    isApplicable,
    isTerminalStatus,
    mergeImprovementEvent,
    proposalStatusLabelKey,
    riskLabelKey,
    toApplySelections,
} from './improvementModel';

/** Event emitted by the desktop shell while an improvement runs. */
const IMPROVEMENT_EVENT = 'agentundo://improvement-event';

function messageOf(cause: unknown): string {
    return cause instanceof Error ? cause.message : String(cause);
}

/** Running improvement state shown above the proposals. */
interface RunningState {
    readonly sessionId: number;
    readonly status: string;
    readonly batchIndex: number;
    readonly batchTotal: number;
    readonly proposals: number;
    readonly message: string | null;
}

/** Navigation state used to open the screen from a finding or a change set. */
interface ImprovementPrefill {
    readonly projectId: number;
    readonly mode: 'finding' | 'direct';
    readonly findingIds: readonly number[];
    readonly reviewId: number | null;
    readonly scope: ReviewScopeSelection | null;
}

function prefillFromState(state: unknown): ImprovementPrefill | null {
    if (typeof state !== 'object' || state === null) {
        return null;
    }
    const record = state as Record<string, unknown>;
    const projectId = record.projectId;
    if (typeof projectId !== 'number') {
        return null;
    }
    const mode = record.mode === 'finding' ? 'finding' : 'direct';
    const findingIds = Array.isArray(record.findingIds)
        ? record.findingIds.filter((value): value is number => typeof value === 'number')
        : [];
    const reviewId = typeof record.reviewId === 'number' ? record.reviewId : null;
    const scopeValue = record.scope;
    let scope: ReviewScopeSelection | null = null;
    if (typeof scopeValue === 'object' && scopeValue !== null) {
        const entry = scopeValue as Record<string, unknown>;
        if (
            typeof entry.kind === 'string' &&
            REVIEW_SCOPE_KINDS.some((option) => option.kind === entry.kind) &&
            typeof entry.value === 'string'
        ) {
            scope = { kind: entry.kind as AiReviewScopeKind, value: entry.value };
        }
    }
    return { projectId, mode, findingIds, reviewId, scope };
}

/** Diff block used by proposals and applications. */
function DiffBlock({ text }: { readonly text: string }) {
    const rows = improvementDiffRows(text);
    return (
        <pre className="review-diff">
            {rows.map((row, index) => (
                <span key={index} className={`review-diff__row review-diff__row--${row.kind}`}>
                    {row.text}
                    {'\n'}
                </span>
            ))}
        </pre>
    );
}

/**
 * Code improvement screen.
 *
 * The screen never writes a file by itself: every apply goes through the
 * backend recovery engine, and every selection is bound to a fingerprint that
 * was previewed before it.
 */
export function CodeImprovementPage() {
    const { t, locale } = useI18n();
    const location = useLocation();
    const prefill = useRef(prefillFromState(location.state));

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [projectId, setProjectId] = useState(prefill.current?.projectId ?? 0);
    const [profiles, setProfiles] = useState<readonly { id: string; name: string }[]>([]);
    const [profileId, setProfileId] = useState('');
    const [providers, setProviders] = useState<Awaited<ReturnType<typeof ipc.providerList>>>([]);
    const [providerId, setProviderId] = useState(0);
    const [model, setModel] = useState('');

    const [mode, setMode] = useState<'finding' | 'direct'>(prefill.current?.mode ?? 'direct');
    const [reviews, setReviews] = useState<readonly AiReviewSummaryDto[]>([]);
    const [reviewId, setReviewId] = useState(prefill.current?.reviewId ?? 0);
    const [reviewDetail, setReviewDetail] = useState<AiReviewDetailDto | null>(null);
    const [findingIds, setFindingIds] = useState<readonly number[]>(
        prefill.current?.findingIds ?? [],
    );
    const [categories, setCategories] = useState<readonly string[]>(
        DEFAULT_IMPROVEMENT_CATEGORIES,
    );
    const [instruction, setInstruction] = useState('');
    const [scope, setScope] = useState<ReviewScopeSelection>(
        prefill.current?.scope ?? DEFAULT_SCOPE,
    );
    const [scopeValue, setScopeValue] = useState(prefill.current?.scope?.value ?? '');

    const [preview, setPreview] = useState<ImprovementPreviewDto | null>(null);
    const [previewing, setPreviewing] = useState(false);
    const [previewError, setPreviewError] = useState<string | null>(null);
    const [confirmed, setConfirmed] = useState(false);
    const [chargeAccepted, setChargeAccepted] = useState(false);
    const [starting, setStarting] = useState(false);
    const [startError, setStartError] = useState<string | null>(null);

    const [running, setRunning] = useState<RunningState | null>(null);
    const [history, setHistory] = useState<readonly ImprovementSessionDto[]>([]);
    const [detail, setDetail] = useState<ImprovementDetailDto | null>(null);
    const [selectedProposalId, setSelectedProposalId] = useState<number | null>(null);
    const [hunkSelection, setHunkSelection] = useState<Record<number, readonly number[]>>({});
    const [decisionBusy, setDecisionBusy] = useState<number | null>(null);
    const [applyPreview, setApplyPreview] = useState<ImprovementApplyPreviewDto | null>(null);
    const [applyConfirmed, setApplyConfirmed] = useState(false);
    const [applyBusy, setApplyBusy] = useState(false);
    const [applyMessage, setApplyMessage] = useState<string | null>(null);
    const [applyError, setApplyError] = useState<string | null>(null);

    const [plan, setPlan] = useState<ImprovementChangePlanDto | null>(null);
    const [planAction, setPlanAction] = useState<'undo' | 'redo'>('undo');
    const [planApplicationId, setPlanApplicationId] = useState<number | null>(null);
    const [planConfirmed, setPlanConfirmed] = useState(false);
    const [planBusy, setPlanBusy] = useState(false);
    const [planError, setPlanError] = useState<string | null>(null);
    const [changeMessage, setChangeMessage] = useState<string | null>(null);
    const [error, setError] = useState<string | null>(null);

    const selectedProposal = useMemo(
        () => detail?.proposals.find((proposal) => proposal.id === selectedProposalId) ?? null,
        [detail, selectedProposalId],
    );

    const activeProvider = providers.find((entry) => entry.id === providerId);
    const providerEnabled = activeProvider !== undefined && activeProvider.enabled;

    const request = useMemo<ImprovementRequestDto | null>(() => {
        if (
            projectId === 0 ||
            providerId === 0 ||
            model === '' ||
            categories.length === 0 ||
            !isScopeReady({ ...scope, value: scopeValue })
        ) {
            return null;
        }
        if (mode === 'finding' && findingIds.length === 0) {
            return null;
        }
        return {
            projectId,
            mode,
            scope: toScopeRequest({ ...scope, value: scopeValue }),
            findingIds: mode === 'finding' ? findingIds : [],
            categories,
            customInstruction: instruction.trim() === '' ? null : instruction.trim(),
            profileId: profileId === '' ? null : profileId,
            providerId,
            model,
        };
    }, [
        projectId,
        mode,
        findingIds,
        scope,
        scopeValue,
        categories,
        instruction,
        profileId,
        providerId,
        model,
    ]);

    useEffect(() => {
        let active = true;
        void (async () => {
            try {
                const loaded = await ipc.listProjects();
                if (!active) {
                    return;
                }
                setProjects(loaded);
                setProjectId((current) =>
                    current !== 0 && loaded.some((project) => project.id === current)
                        ? current
                        : loaded[0]?.id ?? 0,
                );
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
        const provider = providers.find((entry) => entry.id === providerId);
        if (provider === undefined) {
            setModel('');
            return;
        }
        const available = provider.models.map((entry) => entry.model);
        setModel((current) =>
            current !== '' && available.includes(current)
                ? current
                : provider.defaultModel ?? available[0] ?? '',
        );
    }, [providers, providerId]);

    const refreshHistory = useCallback(
        async (openId?: number) => {
            if (projectId === 0) {
                return;
            }
            try {
                const rows = await ipc.improvementHistory(projectId);
                setHistory(rows);
                const target = openId ?? rows[0]?.id;
                if (target !== undefined) {
                    const loaded = await ipc.improvementDetail(target);
                    setDetail(loaded);
                    setSelectedProposalId(loaded.proposals[0]?.id ?? null);
                }
            } catch (cause) {
                setError(messageOf(cause));
            }
        },
        [projectId],
    );

    useEffect(() => {
        if (projectId === 0) {
            setProfiles([]);
            setHistory([]);
            setReviews([]);
            setDetail(null);
            return;
        }
        let active = true;
        void (async () => {
            try {
                const [loadedProfiles, loadedHistory, loadedReviews] = await Promise.all([
                    ipc.listProfiles(projectId),
                    ipc.improvementHistory(projectId),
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
                setReviews(loadedReviews);
                setReviewId((current) =>
                    current !== 0 && loadedReviews.some((review) => review.id === current)
                        ? current
                        : loadedReviews[0]?.id ?? 0,
                );
                if (loadedHistory[0] !== undefined) {
                    const loaded = await ipc.improvementDetail(loadedHistory[0].id);
                    if (active) {
                        setDetail(loaded);
                        setSelectedProposalId(loaded.proposals[0]?.id ?? null);
                    }
                } else {
                    setDetail(null);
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
    }, [projectId]);

    useEffect(() => {
        if (reviewId === 0) {
            setReviewDetail(null);
            return;
        }
        let active = true;
        void (async () => {
            try {
                const loaded = await ipc.reviewDetail(reviewId);
                if (active) {
                    setReviewDetail(loaded);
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
    }, [reviewId]);

    useEffect(() => {
        if (!isTauriRuntime()) {
            return;
        }
        let dispose: (() => void) | undefined;
        let cancelled = false;
        void import('@tauri-apps/api/event')
            .then(({ listen }) =>
                listen<ImprovementEventDto>(IMPROVEMENT_EVENT, (event) => {
                    setRunning((current) => mergeImprovementEvent(current, event.payload));
                    if (isTerminalStatus(event.payload.status as ImprovementSessionDto['status'])) {
                        void refreshHistory(event.payload.sessionId);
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
    }, [refreshHistory]);

    const openSession = useCallback(async (sessionId: number) => {
        try {
            const loaded = await ipc.improvementDetail(sessionId);
            setDetail(loaded);
            setSelectedProposalId(loaded.proposals[0]?.id ?? null);
            setHunkSelection({});
            setApplyPreview(null);
            setApplyConfirmed(false);
            setApplyMessage(null);
        } catch (cause) {
            setError(messageOf(cause));
        }
    }, []);

    const toggleCategory = (category: string) => {
        setCategories((current) =>
            current.includes(category)
                ? current.filter((entry) => entry !== category)
                : [...current, category],
        );
    };

    const toggleFinding = (id: number) => {
        setFindingIds((current) =>
            current.includes(id) ? current.filter((entry) => entry !== id) : [...current, id],
        );
    };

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
            setPreview(await ipc.improvementPreview(request));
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
            const started = await ipc.improvementStart({
                ...request,
                previewFingerprint: preview.fingerprint,
                confirmExternal: confirmed,
                allowUnverifiedModel: chargeAccepted,
            });
            setRunning({
                sessionId: started.sessionId,
                status: 'running',
                batchIndex: 0,
                batchTotal: started.batchCount,
                proposals: 0,
                message: null,
            });
            await openSession(started.sessionId);
            await refreshHistory(started.sessionId);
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
            await ipc.improvementCancel(running.sessionId);
        } catch (cause) {
            setStartError(messageOf(cause));
        }
    };

    const handleDecision = async (
        proposal: ImprovementProposalDto,
        status: 'accepted' | 'rejected',
    ) => {
        setDecisionBusy(proposal.id);
        try {
            await ipc.improvementProposalStatus({ proposalId: proposal.id, status });
            if (detail !== null) {
                await openSession(detail.session.id);
            }
            setApplyPreview(null);
            setApplyConfirmed(false);
        } catch (cause) {
            setError(messageOf(cause));
        } finally {
            setDecisionBusy(null);
        }
    };

    const toggleHunk = (proposal: ImprovementProposalDto, index: number) => {
        setHunkSelection((current) => {
            const all = current[proposal.id] ?? proposal.hunks.map((_, position) => position);
            const next = all.includes(index)
                ? all.filter((entry) => entry !== index)
                : [...all, index].sort((a, b) => a - b);
            return { ...current, [proposal.id]: next };
        });
        setApplyPreview(null);
        setApplyConfirmed(false);
    };

    const applyRequest = useMemo<ImprovementApplyRequestDto | null>(() => {
        if (detail === null) {
            return null;
        }
        const selections = toApplySelections(detail.proposals, hunkSelection).filter(
            (selection) => {
                const proposal = detail.proposals.find(
                    (entry) => entry.id === selection.proposalId,
                );
                if (proposal === undefined) {
                    return false;
                }
                const hunks = hunkSelection[proposal.id];
                return hunks === undefined || hunks.length > 0;
            },
        );
        if (selections.length === 0) {
            return null;
        }
        return {
            projectId: detail.session.projectId,
            sessionId: detail.session.id,
            selections,
        };
    }, [detail, hunkSelection]);

    const handleApplyPreview = async () => {
        if (applyRequest === null) {
            return;
        }
        setApplyBusy(true);
        setApplyError(null);
        setApplyMessage(null);
        setApplyConfirmed(false);
        try {
            setApplyPreview(await ipc.improvementApplyPreview(applyRequest));
        } catch (cause) {
            setApplyPreview(null);
            setApplyError(messageOf(cause));
        } finally {
            setApplyBusy(false);
        }
    };

    const handleApply = async () => {
        if (applyRequest === null || applyPreview === null) {
            return;
        }
        setApplyBusy(true);
        setApplyError(null);
        try {
            const outcome = await ipc.improvementApply({
                ...applyRequest,
                fingerprint: applyPreview.fingerprint,
                confirm: applyConfirmed,
            });
            setApplyPreview(null);
            setApplyConfirmed(false);
            await openSession(applyRequest.sessionId);
            await refreshHistory(applyRequest.sessionId);
            // Set after the session refresh so the outcome stays visible. A
            // conflict is reported as "nothing was written", never as success.
            setApplyMessage(
                outcome.result === 'applied'
                    ? `${t('improvement.applyApplied')} ${outcome.message}`
                    : `${t('improvement.applyConflict')} ${outcome.message}`,
            );
        } catch (cause) {
            setApplyError(messageOf(cause));
        } finally {
            setApplyBusy(false);
        }
    };

    const planRequest = async (
        application: ImprovementApplicationDto,
        direction: 'undo' | 'redo',
    ) => {
        setPlanBusy(true);
        setPlanError(null);
        setChangeMessage(null);
        setPlan(null);
        setPlanConfirmed(false);
        setPlanAction(direction);
        setPlanApplicationId(application.id);
        try {
            setPlan(
                await ipc.improvementChangePlan({
                    applicationId: application.id,
                    direction,
                }),
            );
        } catch (cause) {
            setPlanError(messageOf(cause));
        } finally {
            setPlanBusy(false);
        }
    };

    const applyPlan = async () => {
        if (plan === null || planApplicationId === null) {
            return;
        }
        setPlanBusy(true);
        setPlanError(null);
        try {
            const outcome = await ipc.improvementChangeApply({
                applicationId: planApplicationId,
                direction: plan.direction,
                fingerprint: plan.fingerprint,
                confirm: planConfirmed,
            });
            setChangeMessage(`${t('improvement.changeResult')}: ${outcome.result}. ${outcome.message}`);
            setPlan(null);
            setPlanConfirmed(false);
            if (detail !== null) {
                await openSession(detail.session.id);
                await refreshHistory(detail.session.id);
            }
        } catch (cause) {
            setPlanError(messageOf(cause));
        } finally {
            setPlanBusy(false);
        }
    };

    const scopeOptionEntry = scopeOption(scope.kind);
    const approvalNeeded = preview !== null && preview.requiresApproval;
    const canStart =
        preview !== null &&
        confirmed &&
        providerEnabled &&
        (!approvalNeeded || chargeAccepted) &&
        !starting;

    return (
        <div className="review">
            <header className="review-hero">
                <p className="review-eyebrow">{t('improvement.eyebrow')}</p>
                <h1>{t('nav.improvement')}</h1>
                <p>{t('sections.improvement.description')}</p>
                {!isTauriRuntime() ? (
                    <p className="review-note">{t('improvement.browserPreviewNote')}</p>
                ) : null}
            </header>

            {error !== null ? (
                <div className="review-error-banner" role="alert">
                    <span>{error}</span>
                    <button
                        type="button"
                        className="review-button review-button--ghost"
                        onClick={() => setError(null)}
                    >
                        {t('improvement.retry')}
                    </button>
                </div>
            ) : null}

            <div className="review-workspace">
                <section className="review-panel">
                    <div className="review-panel__head">
                        <h2 className="review-panel__title">{t('improvement.modeTitle')}</h2>
                    </div>
                    <p className="review-panel__hint">{t('improvement.modeHint')}</p>
                    <div className="review-form">
                        <label className="review-field">
                            <span>{t('improvement.projectLabel')}</span>
                            <select
                                value={projectId}
                                onChange={(event) => {
                                    setProjectId(Number(event.target.value));
                                    setPreview(null);
                                    setDetail(null);
                                }}
                            >
                                {projects.length === 0 ? (
                                    <option value={0}>{t('improvement.noProjects')}</option>
                                ) : null}
                                {projects.map((project) => (
                                    <option key={project.id} value={project.id}>
                                        {project.name}
                                    </option>
                                ))}
                            </select>
                        </label>
                        <label className="review-check">
                            <input
                                type="radio"
                                name="improvement-mode"
                                checked={mode === 'finding'}
                                onChange={() => {
                                    setMode('finding');
                                    setPreview(null);
                                }}
                            />
                            <span>{t('improvement.modeFinding')}</span>
                        </label>
                        <label className="review-check">
                            <input
                                type="radio"
                                name="improvement-mode"
                                checked={mode === 'direct'}
                                onChange={() => {
                                    setMode('direct');
                                    setFindingIds([]);
                                    setPreview(null);
                                }}
                            />
                            <span>{t('improvement.modeDirect')}</span>
                        </label>
                    </div>
                </section>

                {mode === 'finding' ? (
                    <section className="review-panel">
                        <div className="review-panel__head">
                            <h2 className="review-panel__title">{t('improvement.findingTitle')}</h2>
                        </div>
                        <p className="review-panel__hint">{t('improvement.findingHint')}</p>
                        <div className="review-form">
                            <label className="review-field">
                                <span>{t('review.historyTitle')}</span>
                                <select
                                    value={reviewId}
                                    onChange={(event) => {
                                        setReviewId(Number(event.target.value));
                                        setFindingIds([]);
                                        setPreview(null);
                                    }}
                                >
                                    {reviews.length === 0 ? (
                                        <option value={0}>{t('improvement.findingEmpty')}</option>
                                    ) : null}
                                    {reviews.map((review) => (
                                        <option key={review.id} value={review.id}>
                                            {`#${review.id} · ${review.model} · ${review.status}`}
                                        </option>
                                    ))}
                                </select>
                            </label>
                        </div>
                        {reviewDetail === null || reviewDetail.findings.length === 0 ? (
                            <p className="review-empty">{t('improvement.findingEmpty')}</p>
                        ) : (
                            <ul className="review-findings__list">
                                {reviewDetail.findings.map((finding) => (
                                    <li key={finding.id}>
                                        <label className="review-check">
                                            <input
                                                type="checkbox"
                                                checked={findingIds.includes(finding.id)}
                                                onChange={() => {
                                                    toggleFinding(finding.id);
                                                    setPreview(null);
                                                }}
                                            />
                                            <span>
                                                {`${finding.severity} · ${finding.path ?? '-'} · ${finding.title}`}
                                            </span>
                                        </label>
                                    </li>
                                ))}
                            </ul>
                        )}
                        <p className="review-note">{t('improvement.findingNote')}</p>
                    </section>
                ) : null}

                <section className="review-panel">
                    <div className="review-panel__head">
                        <h2 className="review-panel__title">{t('improvement.scopeTitle')}</h2>
                    </div>
                    <p className="review-panel__hint">{t('improvement.scopeHint')}</p>
                    <div className="review-form">
                        <label className="review-field">
                            <span>{t('improvement.scopeTitle')}</span>
                            <select
                                value={scope.kind}
                                onChange={(event) => {
                                    setScope({
                                        kind: event.target.value as AiReviewScopeKind,
                                        value: '',
                                    });
                                    setScopeValue('');
                                    setPreview(null);
                                }}
                            >
                                {REVIEW_SCOPE_KINDS.map((option) => (
                                    <option key={option.kind} value={option.kind}>
                                        {t(option.labelKey)}
                                    </option>
                                ))}
                            </select>
                        </label>
                        {scope.kind !== 'project' ? (
                            <label className="review-field">
                                <span>{t(scopeOptionEntry.labelKey)}</span>
                                <input
                                    value={scopeValue}
                                    placeholder={t(scopeOptionEntry.placeholderKey)}
                                    onChange={(event) => {
                                        setScopeValue(event.target.value);
                                        setPreview(null);
                                    }}
                                />
                                <small>{t(scopeOptionEntry.placeholderKey)}</small>
                            </label>
                        ) : null}
                    </div>
                </section>

                <section className="review-panel">
                    <div className="review-panel__head">
                        <h2 className="review-panel__title">{t('improvement.categoriesTitle')}</h2>
                    </div>
                    <p className="review-panel__hint">{t('improvement.categoriesHint')}</p>
                    <div className="review-categories">
                        {IMPROVEMENT_CATEGORIES.map((category) => (
                            <label key={category} className="review-check">
                                <input
                                    type="checkbox"
                                    checked={categories.includes(category)}
                                    onChange={() => {
                                        toggleCategory(category);
                                        setPreview(null);
                                    }}
                                />
                                <span>{t(improvementCategoryLabelKey(category))}</span>
                            </label>
                        ))}
                    </div>
                    <div className="review-form">
                        <label className="review-field">
                            <span>{t('improvement.instructionTitle')}</span>
                            <input
                                value={instruction}
                                placeholder={t('improvement.instructionPlaceholder')}
                                onChange={(event) => {
                                    setInstruction(event.target.value);
                                    setPreview(null);
                                }}
                            />
                            <small>{t('improvement.instructionHint')}</small>
                        </label>
                        <label className="review-field">
                            <span>{t('improvement.profileTitle')}</span>
                            <select
                                value={profileId}
                                onChange={(event) => {
                                    setProfileId(event.target.value);
                                    setPreview(null);
                                }}
                            >
                                <option value="">{t('improvement.profileAuto')}</option>
                                {profiles.map((profile) => (
                                    <option key={profile.id} value={profile.id}>
                                        {profile.name}
                                    </option>
                                ))}
                            </select>
                        </label>
                    </div>
                </section>

                <section className="review-panel">
                    <div className="review-panel__head">
                        <h2 className="review-panel__title">{t('improvement.providerTitle')}</h2>
                        <Link className="review-button review-button--ghost" to="/providers">
                            {t('improvement.manageProviders')}
                        </Link>
                    </div>
                    <p className="review-panel__hint">{t('improvement.providerHint')}</p>
                    <div className="review-form">
                        <label className="review-field">
                            <span>{t('improvement.selectProvider')}</span>
                            <select
                                value={providerId}
                                onChange={(event) => {
                                    setProviderId(Number(event.target.value));
                                    setPreview(null);
                                }}
                            >
                                {providers.length === 0 ? (
                                    <option value={0}>{t('improvement.noProviders')}</option>
                                ) : null}
                                {providers.map((provider) => (
                                    <option key={provider.id} value={provider.id}>
                                        {provider.label}
                                    </option>
                                ))}
                            </select>
                        </label>
                        <label className="review-field">
                            <span>{t('improvement.selectModel')}</span>
                            <select
                                value={model}
                                onChange={(event) => {
                                    setModel(event.target.value);
                                    setPreview(null);
                                }}
                            >
                                {(activeProvider?.models ?? []).map((entry) => (
                                    <option key={entry.model} value={entry.model}>
                                        {entry.model}
                                    </option>
                                ))}
                            </select>
                            {activeProvider ? (
                                <small>
                                    {activeProvider.isLocal
                                        ? t('improvement.localEndpoint')
                                        : t('improvement.externalEndpoint')}
                                </small>
                            ) : null}
                        </label>
                    </div>
                    <div className="review-actions">
                        <button
                            type="button"
                            className="review-button review-button--primary"
                            onClick={() => void handlePreview()}
                            disabled={request === null || previewing}
                        >
                            {previewing ? t('improvement.previewing') : t('improvement.previewAction')}
                        </button>
                    </div>
                </section>
            </div>

            <section className="review-panel">
                <div className="review-panel__head">
                    <h2 className="review-panel__title">{t('improvement.previewTitle')}</h2>
                </div>
                <p className="review-panel__hint">{t('improvement.previewHint')}</p>
                {previewError !== null ? (
                    <div className="review-error" role="alert">
                        <strong>{t('improvement.previewErrorTitle')}</strong>
                        <span>{previewError}</span>
                    </div>
                ) : null}
                {preview === null ? (
                    <p className="review-empty">{t('improvement.previewEmpty')}</p>
                ) : (
                    <>
                        <dl className="review-facts review-facts--compact">
                            <div>
                                <dt>{t('improvement.changeSets')}</dt>
                                <dd>{preview.changeSetIds.length}</dd>
                            </div>
                            <div>
                                <dt>{t('improvement.files')}</dt>
                                <dd>{preview.files.length}</dd>
                            </div>
                            <div>
                                <dt>{t('improvement.findings')}</dt>
                                <dd>{preview.findings.length}</dd>
                            </div>
                            <div>
                                <dt>{t('improvement.batches')}</dt>
                                <dd>{preview.batchCount}</dd>
                            </div>
                            <div>
                                <dt>{t('improvement.estimatedTokens')}</dt>
                                <dd>{preview.estimate.inputTokens}</dd>
                            </div>
                            <div>
                                <dt>{t('improvement.estimatedCost')}</dt>
                                <dd>
                                    {preview.estimate.priceKnown && preview.estimate.cost !== null
                                        ? `${preview.estimate.cost} ${preview.estimate.currency ?? ''}`
                                        : t('improvement.costUnknown')}
                                </dd>
                            </div>
                        </dl>
                        <p className="review-note">
                            {preview.providerIsLocal
                                ? t('improvement.dataScopeLocal')
                                : t('improvement.dataScopeExternal')}
                        </p>
                        <ul className="review-files">
                            {preview.files.map((file) => (
                                <li key={file.path}>
                                    <span className="review-files__path">{file.path}</span>
                                    <span className="review-files__meta">
                                        {`${file.language} · ${file.lineCount} lines`}
                                    </span>
                                </li>
                            ))}
                        </ul>
                        {preview.secrets.length > 0 ? (
                            <div className="review-warnings">
                                <h3>{t('improvement.secretsTitle')}</h3>
                                <p>{t('improvement.secretsHint')}</p>
                                <ul>
                                    {preview.secrets.map((secret) => (
                                        <li key={secret.kind}>
                                            <span>{`${secret.kind} × ${secret.count}`}</span>
                                            <span>{secret.paths.join(', ')}</span>
                                        </li>
                                    ))}
                                </ul>
                            </div>
                        ) : null}
                        {preview.omitted.length > 0 ? (
                            <div className="review-warnings">
                                <h3>{t('improvement.omittedTitle')}</h3>
                                <p>{t('improvement.omittedHint')}</p>
                                <ul>
                                    {preview.omitted.map((entry) => (
                                        <li key={entry.path}>
                                            <span>{entry.path}</span>
                                            <span>{entry.reason}</span>
                                        </li>
                                    ))}
                                </ul>
                            </div>
                        ) : null}
                        <div className="review-consent">
                            <label className="review-check">
                                <input
                                    type="checkbox"
                                    checked={confirmed}
                                    onChange={(event) => setConfirmed(event.target.checked)}
                                />
                                <span>{t('improvement.confirmPreview')}</span>
                            </label>
                            {preview.requiresApproval ? (
                                <label className="review-check review-check--warning">
                                    <input
                                        type="checkbox"
                                        checked={chargeAccepted}
                                        onChange={(event) =>
                                            setChargeAccepted(event.target.checked)
                                        }
                                    />
                                    <span>{t('improvement.acceptCharge')}</span>
                                </label>
                            ) : null}
                        </div>
                        <div className="review-actions">
                            <button
                                type="button"
                                className="review-button review-button--primary"
                                onClick={() => void handleStart()}
                                disabled={!canStart}
                            >
                                {starting ? t('improvement.starting') : t('improvement.start')}
                            </button>
                            {running !== null && running.status === 'running' ? (
                                <button
                                    type="button"
                                    className="review-button"
                                    onClick={() => void handleCancel()}
                                >
                                    {t('improvement.cancel')}
                                </button>
                            ) : null}
                        </div>
                        {startError !== null ? (
                            <div className="review-error" role="alert">
                                <strong>{t('improvement.startError')}</strong>
                                <span>{startError}</span>
                            </div>
                        ) : null}
                    </>
                )}
            </section>

            {detail !== null ? (
                <section className="review-panel">
                    <div className="review-panel__head">
                        <h2 className="review-panel__title">{t('improvement.proposalsTitle')}</h2>
                        <span className="review-badge">
                            {detail.session.model} ·{' '}
                            {t(improvementStatusLabelKey(detail.session.status))}
                        </span>
                    </div>
                    <p className="review-panel__hint">{t('improvement.proposalsHint')}</p>
                    {detail.proposals.length === 0 ? (
                        <p className="review-empty">{t('improvement.noProposals')}</p>
                    ) : (
                        <div className="review-lists">
                            <ul className="review-findings__list">
                                {detail.proposals.map((proposal) => (
                                    <li key={proposal.id}>
                                        <button
                                            type="button"
                                            className={
                                                proposal.id === selectedProposalId
                                                    ? 'review-finding review-finding--active'
                                                    : 'review-finding'
                                            }
                                            onClick={() => setSelectedProposalId(proposal.id)}
                                        >
                                            <span className={`review-badge review-badge--${proposal.riskLevel}`}>
                                                {t(riskLabelKey(proposal.riskLevel))}
                                            </span>
                                            <span className="review-finding__title">
                                                {proposal.title}
                                            </span>
                                            <span className="review-finding__meta">
                                                {`${t(improvementCategoryLabelKey(proposal.category))} · ${proposal.path}`}
                                            </span>
                                            <span className="review-badge">
                                                {t(proposalStatusLabelKey(proposal.status))}
                                            </span>
                                        </button>
                                    </li>
                                ))}
                            </ul>
                        </div>
                    )}
                    {selectedProposal !== null ? (
                        <div className="review-finding-detail">
                            <h3>{selectedProposal.title}</h3>
                            <dl className="review-facts review-facts--compact">
                                <div>
                                    <dt>{t('improvement.riskLevel')}</dt>
                                    <dd>{t(riskLabelKey(selectedProposal.riskLevel))}</dd>
                                </div>
                                <div>
                                    <dt>{t('improvement.validation')}</dt>
                                    <dd>
                                        {selectedProposal.validationStatus === 'valid'
                                            ? t('improvement.validationValid')
                                            : selectedProposal.validationError ??
                                              t('improvement.validationUnsupported')}
                                    </dd>
                                </div>
                                <div>
                                    <dt>{t('improvement.historyModel')}</dt>
                                    <dd>{selectedProposal.reviewModel}</dd>
                                </div>
                            </dl>
                            <p>
                                <strong>{t('improvement.explanation')}:</strong>{' '}
                                {selectedProposal.explanation}
                            </p>
                            {selectedProposal.expectedImprovement ? (
                                <p>
                                    <strong>{t('improvement.expectedImprovement')}:</strong>{' '}
                                    {selectedProposal.expectedImprovement}
                                </p>
                            ) : null}
                            <h4>{t('improvement.hunksTitle')}</h4>
                            <ul className="review-files">
                                {selectedProposal.hunks.map((_hunk, index) => {
                                    const all =
                                        hunkSelection[selectedProposal.id] ??
                                        selectedProposal.hunks.map((_, position) => position);
                                    return (
                                        <li key={index}>
                                            <label className="review-check">
                                                <input
                                                    type="checkbox"
                                                    checked={all.includes(index)}
                                                    disabled={!isApplicable(selectedProposal)}
                                                    onChange={() =>
                                                        toggleHunk(selectedProposal, index)
                                                    }
                                                />
                                                <span>
                                                    {`${t('improvement.hunkLabel')} ${index + 1}`}
                                                </span>
                                            </label>
                                        </li>
                                    );
                                })}
                            </ul>
                            <DiffBlock text={selectedProposal.diffText} />
                            <div className="review-actions">
                                <button
                                    type="button"
                                    className="review-button"
                                    onClick={() =>
                                        void handleDecision(selectedProposal, 'accepted')
                                    }
                                    disabled={
                                        decisionBusy === selectedProposal.id ||
                                        selectedProposal.status === 'accepted'
                                    }
                                >
                                    {t('improvement.accept')}
                                </button>
                                <button
                                    type="button"
                                    className="review-button review-button--ghost"
                                    onClick={() =>
                                        void handleDecision(selectedProposal, 'rejected')
                                    }
                                    disabled={
                                        decisionBusy === selectedProposal.id ||
                                        selectedProposal.status === 'rejected'
                                    }
                                >
                                    {t('improvement.reject')}
                                </button>
                            </div>
                            <p className="review-note">{t('improvement.decisionHint')}</p>
                        </div>
                    ) : null}

                    <div className="review-actions">
                        <button
                            type="button"
                            className="review-button review-button--primary"
                            onClick={() => void handleApplyPreview()}
                            disabled={applyRequest === null || applyBusy}
                        >
                            {applyBusy
                                ? t('improvement.applyPreviewing')
                                : t('improvement.applyPreviewAction')}
                        </button>
                    </div>
                    {applyError !== null ? (
                        <div className="review-error" role="alert">
                            <strong>{t('improvement.applyError')}</strong>
                            <span>{applyError}</span>
                        </div>
                    ) : null}
                    {applyMessage !== null ? (
                        <p className="review-note" role="status">
                            {applyMessage}
                        </p>
                    ) : null}
                    {applyPreview === null ? null : (
                        <div className="review-finding-detail">
                            <h3>{t('improvement.applyPreviewTitle')}</h3>
                            <p>{t('improvement.applyPreviewHint')}</p>
                            {applyPreview.files.map((file) => (
                                <div key={file.path}>
                                    <h4>{file.path}</h4>
                                    <p className="review-files__meta">
                                        {`${file.baseHash} → ${file.targetHash}`}
                                    </p>
                                    <DiffBlock text={file.diffText} />
                                </div>
                            ))}
                            <div className="review-consent">
                                <label className="review-check">
                                    <input
                                        type="checkbox"
                                        checked={applyConfirmed}
                                        onChange={(event) =>
                                            setApplyConfirmed(event.target.checked)
                                        }
                                    />
                                    <span>{t('improvement.applyConfirm')}</span>
                                </label>
                            </div>
                            <div className="review-actions">
                                <button
                                    type="button"
                                    className="review-button review-button--primary"
                                    onClick={() => void handleApply()}
                                    disabled={!applyConfirmed || applyBusy}
                                >
                                    {applyBusy
                                        ? t('improvement.applying')
                                        : t('improvement.applyAction')}
                                </button>
                            </div>
                        </div>
                    )}

                    <h3>{t('improvement.applicationTitle')}</h3>
                    {detail.applications.length === 0 ? (
                        <p className="review-empty">{t('improvement.noApplications')}</p>
                    ) : (
                        <ul className="review-history__list">
                            {detail.applications.map((application) => (
                                <li key={application.id}>
                                    <div>
                                        <span className="review-badge">
                                            {t(applicationStatusLabelKey(application.status))}
                                        </span>
                                        <span className="review-files__meta">
                                            {application.changeSetId !== null
                                                ? `${t('improvement.applicationChangeSet')} ${application.changeSetId}`
                                                : ''}
                                        </span>
                                    </div>
                                    {application.error !== null ? (
                                        <p className="review-error">{application.error}</p>
                                    ) : null}
                                    <div className="review-actions">
                                        <button
                                            type="button"
                                            className="review-button review-button--ghost"
                                            onClick={() => void planRequest(application, 'undo')}
                                            disabled={planBusy}
                                        >
                                            {t('improvement.planUndo')}
                                        </button>
                                        <button
                                            type="button"
                                            className="review-button review-button--ghost"
                                            onClick={() => void planRequest(application, 'redo')}
                                            disabled={planBusy}
                                        >
                                            {t('improvement.planRedo')}
                                        </button>
                                    </div>
                                </li>
                            ))}
                        </ul>
                    )}
                    <p className="review-note">{t('improvement.undoHint')}</p>

                    {planError !== null ? (
                        <div className="review-error" role="alert">
                            <strong>{t('improvement.planError')}</strong>
                            <span>{planError}</span>
                        </div>
                    ) : null}
                    {changeMessage !== null ? (
                        <p className="review-note" role="status">
                            {changeMessage}
                        </p>
                    ) : null}
                    {plan === null ? null : (
                        <div className="review-finding-detail">
                            <h3>
                                {t('improvement.planTitle')} · {planAction === 'undo'
                                    ? t('improvement.planUndo')
                                    : t('improvement.planRedo')}
                            </h3>
                            <p>{t('improvement.planHint')}</p>
                            {plan.files.length === 0 ? (
                                <p className="review-empty">{t('improvement.planEmpty')}</p>
                            ) : (
                                plan.files.map((file) => (
                                    <div key={file.path}>
                                        <h4>
                                            {file.path}
                                            {file.hasConflict
                                                ? ` · ${t('improvement.planConflict')}`
                                                : ''}
                                        </h4>
                                        {file.conflictReason !== null ? (
                                            <p className="review-error">{file.conflictReason}</p>
                                        ) : null}
                                        <DiffBlock text={file.diffPreview} />
                                    </div>
                                ))
                            )}
                            <div className="review-consent">
                                <label className="review-check">
                                    <input
                                        type="checkbox"
                                        checked={planConfirmed}
                                        onChange={(event) =>
                                            setPlanConfirmed(event.target.checked)
                                        }
                                    />
                                    <span>{t('improvement.planConfirm')}</span>
                                </label>
                            </div>
                            <div className="review-actions">
                                <button
                                    type="button"
                                    className="review-button review-button--primary"
                                    onClick={() => void applyPlan()}
                                    disabled={!planConfirmed || planBusy}
                                >
                                    {planBusy
                                        ? t('improvement.applyingPlan')
                                        : t('improvement.applyPlan')}
                                </button>
                            </div>
                        </div>
                    )}
                </section>
            ) : null}

            {running !== null ? (
                <section className="review-panel">
                    <div className="review-panel__head">
                        <h2 className="review-panel__title">{t('improvement.running')}</h2>
                        <span className="review-badge">
                            {t(improvementStatusLabelKey(running.status))}
                        </span>
                    </div>
                    <p className="review-panel__hint">
                        {`${t('improvement.batchProgress')} ${running.batchIndex + 1}/${Math.max(
                            1,
                            running.batchTotal,
                        )}`}
                    </p>
                    <div className="review-severity">
                        <div className="review-severity__row">
                            <span className="review-severity__label">
                                {t('improvement.progress')}
                            </span>
                            <span className="review-severity__track" aria-hidden="true">
                                <span
                                    className="review-severity__bar"
                                    style={{
                                        width: `${improvementProgressPercent(
                                            running.batchIndex,
                                            running.batchTotal,
                                        )}%`,
                                    }}
                                />
                            </span>
                            <span className="review-severity__value">
                                {`${improvementProgressPercent(
                                    running.batchIndex,
                                    running.batchTotal,
                                )}%`}
                            </span>
                        </div>
                    </div>
                    <p className="review-note">
                        {`${t('improvement.proposalsSoFar')} ${running.proposals}`}
                    </p>
                    {running.message !== null ? (
                        <p className="review-note">{running.message}</p>
                    ) : null}
                </section>
            ) : null}

            <section className="review-panel">
                <div className="review-panel__head">
                    <h2 className="review-panel__title">{t('improvement.historyTitle')}</h2>
                </div>
                <p className="review-panel__hint">{t('improvement.historyHint')}</p>
                {history.length === 0 ? (
                    <p className="review-empty">{t('improvement.noHistoryRows')}</p>
                ) : (
                    <ul className="review-history__list">
                        {history.map((session) => (
                            <li key={session.id}>
                                <button
                                    type="button"
                                    className="review-button review-button--ghost"
                                    onClick={() => void openSession(session.id)}
                                >
                                    {t('improvement.openSession')}
                                </button>
                                <span className="review-badge">
                                    {t(improvementStatusLabelKey(session.status))}
                                </span>
                                <span>
                                    {formatWhen(session.startedAt, locale)} · {session.model} ·{' '}
                                    {t('improvement.historyProposals')}: {session.proposalCount}
                                </span>
                                {session.partial ? (
                                    <span className="review-badge review-badge--partial">
                                        {t('improvement.partial')}
                                    </span>
                                ) : null}
                            </li>
                        ))}
                    </ul>
                )}
            </section>

            <p className="review-note">
                {t('improvement.improvementNote')}{' '}
                <Link to="/review">{t('improvement.reviewLink')}</Link> ·{' '}
                <Link to="/recovery">{t('improvement.recoveryLink')}</Link> ·{' '}
                <Link to="/live">{t('improvement.liveLink')}</Link>
            </p>
        </div>
    );
}

/** Formats a stored timestamp for the history list. */
function formatWhen(at: number, locale: string): string {
    if (at <= 0) {
        return '—';
    }
    return new Intl.DateTimeFormat(locale, {
        dateStyle: 'medium',
        timeStyle: 'short',
    }).format(new Date(at));
}
