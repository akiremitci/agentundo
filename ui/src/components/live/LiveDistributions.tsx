/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LiveDistributions.tsx
 * Author: Ahmet Kiremitci
 * Description: Breakdown donuts for tool, agent and model distribution on the shared charts kit
 */

import { BreakdownChart, ChartCard, ChartNote } from '../charts';
import { useI18n } from '../../i18n';
import type { LiveSnapshotDto } from '../../ipc/types';
import { fillTemplate } from '../charts';
import { distributionSlices, type DistributionMetric } from './liveSeries';

/** Props of {@link LiveDistributions}. */
export interface LiveDistributionsProps {
    /** Latest snapshot, or `null` before the first read. */
    snapshot: LiveSnapshotDto | null;
}

const DISTRIBUTION_HEIGHT = 184;

/** One distribution card. */
function DistributionCard({
    title,
    slices,
    total,
    shown,
    hidden,
    loading,
}: {
    title: string;
    slices: ReturnType<typeof distributionSlices>['slices'];
    total: number;
    shown: number;
    hidden: number;
    loading: boolean;
}) {
    const { t } = useI18n();

    return (
        <ChartCard
            className="live-chart-card"
            title={title}
            footer={
                hidden > 0 ? (
                    <ChartNote
                        text={fillTemplate(t('live.distributionHidden'), {
                            shown,
                            total,
                            hidden,
                        })}
                    />
                ) : undefined
            }
        >
            <BreakdownChart slices={slices} height={DISTRIBUTION_HEIGHT} loading={loading} />
        </ChartCard>
    );
}

/**
 * What activity is made of.
 *
 * Tool, agent and model distributions are recorded totals; each donut keeps
 * every label and value in its legend, states exactly how many rows are cut
 * from the ring, and shows an explicit empty state instead of an empty ring.
 */
export function LiveDistributions({ snapshot }: LiveDistributionsProps) {
    const { t } = useI18n();

    const metric: DistributionMetric = 'changeSets';

    const tool = distributionSlices(snapshot?.tools ?? [], metric);
    const agent = distributionSlices(snapshot?.agentDistribution ?? [], metric);
    const model = distributionSlices(snapshot?.modelDistribution ?? [], 'tokens');

    return (
        <div className="live-distributions">
            <DistributionCard
                title={t('live.toolDistribution')}
                slices={tool.slices}
                total={tool.total}
                shown={tool.shown}
                hidden={tool.hidden}
                loading={snapshot === null}
            />
            <DistributionCard
                title={t('live.agentDistribution')}
                slices={agent.slices}
                total={agent.total}
                shown={agent.shown}
                hidden={agent.hidden}
                loading={snapshot === null}
            />
            <DistributionCard
                title={t('live.modelDistributionTokens')}
                slices={model.slices}
                total={model.total}
                shown={model.shown}
                hidden={model.hidden}
                loading={snapshot === null}
            />
        </div>
    );
}
