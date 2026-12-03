/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ReviewHistory.tsx
 * Author: Ahmet Kiremitci
 * Description: Stored review history list of the AI review screen
 */

import type { AiReviewSummaryDto } from '../../ipc/types';
import { useI18n } from '../../i18n';
import { formatReviewTime, reviewStatusLabelKey, totalFindings } from '../../pages/aiReviewModel';

interface ReviewHistoryProps {
    readonly history: readonly AiReviewSummaryDto[];
    readonly selectedId: number | null;
    readonly onSelect: (reviewId: number) => void;
    readonly locale: string;
}

export function ReviewHistory({
    history,
    selectedId,
    onSelect,
    locale,
}: ReviewHistoryProps) {
    const { t } = useI18n();
    return (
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
                                    selectedId === review.id
                                        ? 'review-history__row review-history__row--selected'
                                        : 'review-history__row'
                                }
                                onClick={() => onSelect(review.id)}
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
                                <span
                                    className={`review-badge review-badge--run-${review.status}`}
                                >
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
    );
}
