/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ActivityTrend.tsx
 * Author: Ahmet Kiremitci
 * Description: Activity-over-time chart built from the loaded history entries
 */

import { useI18n } from '../../i18n';
import type { ActivityEntryDto } from '../../ipc/types';
import { ChartCard, TrendChart, type ChartSeries } from '../charts';
import { ACTIVITY_TREND_SERIES, activityTrendPoints } from './activityTrendModel';

/** Props of {@link ActivityTrend}. */
export interface ActivityTrendProps {
    /** Entries currently loaded by the screen. */
    readonly entries: readonly ActivityEntryDto[];
    /** Whether the first page is still in flight. */
    readonly loading: boolean;
}

/**
 * Trend of recorded change sets and changed files.
 *
 * The chart receives only rows the history already loaded; it neither fetches
 * data nor extrapolates a total from a partial page. The footer says so, so a
 * narrow chart is never mistaken for a complete history.
 */
export function ActivityTrend({ entries, loading }: ActivityTrendProps) {
    const { t, locale } = useI18n();
    const series: ChartSeries[] = [
        { id: ACTIVITY_TREND_SERIES.changeSets, label: t('activity.trendSeriesChanges') },
        { id: ACTIVITY_TREND_SERIES.files, label: t('activity.trendSeriesFiles') },
    ];
    const points = activityTrendPoints(entries, locale);

    return (
        <ChartCard
            title={t('activity.trendTitle')}
            subtitle={t('activity.trendHint')}
            footer={<span>{t('activity.trendFooter')}</span>}
        >
            <TrendChart
                series={series}
                points={points}
                variant="area"
                height={200}
                loading={loading}
            />
        </ChartCard>
    );
}
