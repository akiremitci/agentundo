/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: improvement-status-bar.tsx
 * Author: Ahmet Kiremitci
 * Description: Running improvement progress bar with a state pill
 */

import { useI18n } from '../../i18n';
import { improvementProgressPercent, improvementStatusLabelKey } from '../../pages/improvementModel';
import { StatusPill } from '../status';

interface ImprovementStatusBarProps {
    readonly status: string;
    readonly batchIndex: number;
    readonly batchTotal: number;
    readonly proposals: number;
    readonly message: string | null;
    readonly onCancel: () => void;
}

export function ImprovementStatusBar({
    status,
    batchIndex,
    batchTotal,
    proposals,
    message,
    onCancel,
}: ImprovementStatusBarProps) {
    const { t } = useI18n();
    const progress = improvementProgressPercent(batchIndex, batchTotal);
    const isRunning = status === 'running';

    return (
        <div className="review-run-state">
            <div className="review-run-state__head">
                <StatusPill
                    variant={isRunning ? 'info' : status === 'failed' ? 'danger' : 'neutral'}
                    label={t(improvementStatusLabelKey(status))}
                />
                <span className="review-run-state__progress">{progress}%</span>
            </div>
            <span className="review-run-state__track" aria-hidden="true">
                <span className="review-run-state__bar" style={{ width: `${progress}%` }} />
            </span>
            <p className="review-run-state__note">
                {t('improvement.batchProgress')
                    .replace('{index}', String(batchIndex + 1))
                    .replace('{total}', String(Math.max(1, batchTotal)))}
                {' · '}
                {t('improvement.proposalsSoFar').replace('{count}', String(proposals))}
                {' · '}
                {t(improvementStatusLabelKey(status))}
            </p>
            {message !== null && <p className="review-run-state__message">{message}</p>}
            {isRunning && <p className="review-run-state__hint">{t('improvement.cancelHint')}</p>}
            {isRunning && (
                <button
                    type="button"
                    className="review-button review-button--ghost review-run-state__cancel"
                    onClick={onCancel}
                >
                    {t('improvement.cancel')}
                </button>
            )}
        </div>
    );
}
