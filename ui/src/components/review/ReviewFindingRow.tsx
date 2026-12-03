/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ReviewFindingRow.tsx
 * Author: Ahmet Kiremitci
 * Description: One selectable finding row of the AI review findings list
 */

import type { AiReviewFindingDto } from '../../ipc/types';
import { useI18n } from '../../i18n';
import { findingStatusLabelKey, isUrgentSeverity, severityLabelKey } from '../../pages/aiReviewModel';
import { Badge } from '../ui';

interface ReviewFindingRowProps {
    readonly finding: AiReviewFindingDto;
    readonly selected: boolean;
    readonly onSelect: () => void;
}

export function ReviewFindingRow({
    finding,
    selected,
    onSelect,
}: ReviewFindingRowProps) {
    const { t } = useI18n();
    const urgent = isUrgentSeverity(finding.severity);
    return (
        <li>
            <button
                type="button"
                className={
                    selected
                        ? 'review-finding review-finding--selected'
                        : 'review-finding'
                }
                data-severity={finding.severity}
                aria-current={selected ? 'true' : undefined}
                onClick={onSelect}
            >
                <span
                    className={`review-badge review-badge--${finding.severity}${urgent ? ' review-finding__badge--urgent' : ''}`}
                >
                    {t(severityLabelKey(finding.severity))}
                </span>
                <span className="review-finding__body">
                    <span className="review-finding__title">{finding.title}</span>
                    <span className="review-finding__meta">
                        {finding.path ?? t('review.detailTitle')}
                        {finding.lineStart !== null
                            ? ` · ${t('review.lines').replace('{start}', String(finding.lineStart)).replace('{end}', String(finding.lineEnd ?? finding.lineStart))}`
                            : ''}
                    </span>
                </span>
                <span className="review-finding__status">
                    <Badge tone="neutral" size="sm">
                        {t(findingStatusLabelKey(finding.status))}
                    </Badge>
                </span>
            </button>
        </li>
    );
}
