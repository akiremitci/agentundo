/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ReviewRunState.tsx
 * Author: Ahmet Kiremitci
 * Description: Running review progress bar with a state pill
 */

import { useI18n } from '../../i18n';
import { reviewProgressPercent, reviewStatusLabelKey } from '../../pages/aiReviewModel';
import { StatusPill } from '../status';

interface ReviewRunStateProps {
    readonly status: string;
    readonly batchIndex: number;
    readonly batchTotal: number;
    readonly findings: number;
    readonly message: string | null;
    readonly onCancel: () => void;
}

export function ReviewRunState({
    status,
    batchIndex,
    batchTotal,
    findings,
    message,
    onCancel,
}: ReviewRunStateProps) {
    const { t } = useI18n();
    const finished = ['completed', 'failed', 'cancelled', 'interrupted'].includes(status);
    const progress = reviewProgressPercent(batchIndex, batchTotal, finished);
    const isRunning = status === 'running';

    return (
        <div className="review-run-state">
            <div className="review-run-state__head">
                <StatusPill
                    variant={isRunning ? 'info' : status === 'failed' ? 'danger' : 'neutral'}
                    label={t(reviewStatusLabelKey(status))}
                />
                <span className="review-run-state__progress">{progress}%</span>
            </div>
            <span className="review-run-state__track" aria-hidden="true">
                <span className="review-run-state__bar" style={{ width: `${progress}%` }} />
            </span>
            <p className="review-run-state__note">
                {t('review.batchProgress')
                    .replace('{index}', String(Math.min(batchIndex + 1, batchTotal)))
                    .replace('{total}', String(batchTotal))}
                {' · '}
                {t('review.findingsSoFar').replace('{count}', String(findings))}
                {' · '}
                {t(reviewStatusLabelKey(status))}
            </p>
            {message !== null && <p className="review-run-state__message">{message}</p>}
            {isRunning && (
                <p className="review-run-state__hint">{t('review.cancelHint')}</p>
            )}
            {isRunning && (
                <button
                    type="button"
                    className="review-button review-button--ghost review-run-state__cancel"
                    onClick={onCancel}
                >
                    {t('review.cancel')}
                </button>
            )}
            {!finished && !isRunning && (
                <p className="review-run-state__hint">{t('review.cancelHint')}</p>
            )}
        </div>
    );
}
