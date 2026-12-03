/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: RecoveryReadinessChart.tsx
 * Author: Ahmet Kiremitci
 * Description: Recovery journal breakdown of the selected project
 */

import { useI18n, type TranslationKey } from '../../i18n';
import type { RecoveryStatusDto } from '../../ipc/types';
import { BreakdownChart, ChartCard, type ChartBreakdownSlice } from '../charts';
import { StatusPill } from '../status';

/** Props of {@link RecoveryReadinessChart}. */
export interface RecoveryReadinessChartProps {
    /** Journal counters of the selected project, or `null` when not read. */
    readonly status: RecoveryStatusDto | null;
    /** Whether the readiness read is still in flight. */
    readonly loading: boolean;
}

/** Counter fields that make up the donut, in a stable visual order. */
const COUNTERS: readonly { key: keyof RecoveryStatusDto; labelKey: TranslationKey }[] = [
    { key: 'applied', labelKey: 'recovery.statusApplied' },
    { key: 'failed', labelKey: 'recovery.statusFailed' },
    { key: 'rolledBack', labelKey: 'recovery.statusRolledBack' },
    { key: 'applying', labelKey: 'recovery.statusApplying' },
    { key: 'planned', labelKey: 'recovery.statusPlanned' },
];

/**
 * Journal breakdown card.
 *
 * The chart is props-only: it never reads storage and never infers an empty
 * journal from a failed or absent read. An unread summary is reported as
 * Unknown with an explicit note instead of a zero-valued ring.
 */
export function RecoveryReadinessChart({ status, loading }: RecoveryReadinessChartProps) {
    const { t } = useI18n();
    const slices: ChartBreakdownSlice[] = COUNTERS.map(({ key, labelKey }) => ({
        id: String(key),
        label: t(labelKey),
        value: Number(status?.[key] ?? 0),
    })).filter((slice) => slice.value > 0);

    if (!loading && status === null) {
        return (
            <ChartCard title={t('projects.chartTitle')} subtitle={t('projects.chartHint')}>
                <div className="projects-chart__unavailable">
                    <StatusPill variant="unknown" label={t('projects.stateUnknown')} />
                    <p className="recovery-panel__hint">{t('projects.chartUnavailable')}</p>
                </div>
            </ChartCard>
        );
    }

    return (
        <ChartCard
            title={t('projects.chartTitle')}
            subtitle={t('projects.chartHint')}
            footer={<span>{t('projects.chartFooter')}</span>}
        >
            <BreakdownChart slices={slices} height={200} loading={loading} />
        </ChartCard>
    );
}
