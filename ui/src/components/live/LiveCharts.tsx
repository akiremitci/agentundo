/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LiveCharts.tsx
 * Author: Ahmet Kiremitci
 * Description: Live time-series charts built on the shared charts kit
 */

import { BarChart, ChartCard, TrendChart } from '../charts';
import { useI18n } from '../../i18n';
import type { LiveSnapshotDto } from '../../ipc/types';
import { liveSeriesPoints } from './liveSeries';

/** Props of {@link LiveCharts}. */
export interface LiveChartsProps {
    /** Latest snapshot, or `null` before the first read. */
    snapshot: LiveSnapshotDto | null;
    /** Renders chart placeholders while nothing has been read. */
    loading: boolean;
}

const CHART_HEIGHT = 184;

/**
 * The time-series strip of the command center.
 *
 * Every chart draws exactly the recorded buckets of the selected window and
 * filters; nothing is interpolated. File activity, added/removed lines,
 * operation counts and (only when the backend reports token usage) token flow
 * are separate charts so each states the metric it plots. The token chart is
 * absent entirely when no segment reported usage, instead of a flat zero.
 */
export function LiveCharts({ snapshot, loading }: LiveChartsProps) {
    const { t, locale } = useI18n();

    const points = snapshot !== null ? liveSeriesPoints(snapshot.series, locale) : [];
    const tokenSupported = snapshot?.counts.tokenUsage.supported === true;
    const pending = loading && snapshot === null;

    return (
        <div className="live-charts">
            <ChartCard
                className="live-chart-card"
                title={t('live.fileActivity')}
                subtitle={t('live.metricFiles')}
            >
                <TrendChart
                    series={[{ id: 'changedFiles', label: t('live.changedFiles') }]}
                    points={points}
                    variant="area"
                    height={CHART_HEIGHT}
                    loading={pending}
                />
            </ChartCard>

            <ChartCard
                className="live-chart-card"
                title={t('live.linesOverTime')}
                subtitle={t('live.metricLines')}
            >
                <TrendChart
                    series={[
                        { id: 'insertions', label: t('live.added') },
                        { id: 'deletions', label: t('live.removed') },
                    ]}
                    points={points}
                    height={CHART_HEIGHT}
                    loading={pending}
                />
            </ChartCard>

            <ChartCard
                className="live-chart-card"
                title={t('live.operationActivity')}
                subtitle={t('live.metricOperations')}
            >
                <BarChart
                    series={[{ id: 'operations', label: t('live.recordedOperations') }]}
                    points={points}
                    height={CHART_HEIGHT}
                    legend={false}
                    loading={pending}
                />
            </ChartCard>

            {tokenSupported ? (
                <ChartCard
                    className="live-chart-card"
                    title={t('live.tokenChart')}
                    subtitle={t('live.metricTokens')}
                >
                    <TrendChart
                        series={[{ id: 'tokens', label: t('live.tokens') }]}
                        points={points}
                        height={CHART_HEIGHT}
                        loading={pending}
                    />
                </ChartCard>
            ) : null}
        </div>
    );
}
