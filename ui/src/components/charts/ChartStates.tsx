/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ChartStates.tsx
 * Author: Ahmet Kiremitci
 * Description: Loading, empty, all-zero and note states shared by every chart
 */

import { useI18n } from '../../i18n';
import { IconActivity, IconInfo } from '../icons';
import { EmptyState, Skeleton } from '../ui';

/** Props shared by the plot-sized placeholder states. */
export interface ChartStateProps {
    /** Reserved plot height in pixels so the layout never jumps. */
    height?: number;
}

/**
 * Loading placeholder.
 *
 * Keeps the exact footprint of the finished plot and announces the wait with a
 * polite status, so a slow query never collapses the card.
 */
export function ChartLoadingState({ height = 260 }: ChartStateProps) {
    const { t } = useI18n();

    return (
        <div
            className="au-chart__state au-chart__state--loading"
            aria-busy="true"
            style={{ height }}
        >
            <p className="au-chart__status" role="status">
                {t('charts.loading')}
            </p>
            <Skeleton variant="rect" className="au-chart__skeleton" />
        </div>
    );
}

/** Empty dataset: explains the gap instead of leaving a blank box. */
export function ChartEmptyState({ height = 260 }: ChartStateProps) {
    const { t } = useI18n();

    return (
        <div
            className="au-chart__state au-chart__state--empty"
            style={{ minHeight: height }}
        >
            <EmptyState
                compact
                icon={<IconActivity size={22} />}
                title={t('charts.emptyTitle')}
                description={t('charts.emptyHint')}
            />
        </div>
    );
}

/**
 * All-zero dataset.
 *
 * A chart would draw a degenerate axis or an invisible bar here, so the state
 * shows a dashed baseline instead: flat, obviously empty, but still shaped like
 * the plot it replaces.
 */
export function ChartZeroState({ height = 260 }: ChartStateProps) {
    const { t } = useI18n();

    return (
        <div
            className="au-chart__state au-chart__state--zero"
            style={{ minHeight: height }}
        >
            <svg
                className="au-chart__zero-line"
                viewBox="0 0 100 12"
                preserveAspectRatio="none"
                aria-hidden="true"
                focusable="false"
            >
                <line x1="2" y1="6" x2="98" y2="6" />
            </svg>
            <p className="au-chart__note">
                <span className="au-chart__note-icon" aria-hidden="true">
                    <IconInfo size={14} />
                </span>
                {t('charts.allZero')}
            </p>
        </div>
    );
}

/** Contextual note pinned under a plot, for example the single-point hint. */
export function ChartNote({ text }: { text: string }) {
    return (
        <p className="au-chart__note">
            <span className="au-chart__note-icon" aria-hidden="true">
                <IconInfo size={14} />
            </span>
            {text}
        </p>
    );
}
