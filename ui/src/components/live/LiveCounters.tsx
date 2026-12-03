/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LiveCounters.tsx
 * Author: Ahmet Kiremitci
 * Description: Live counter tiles for every recorded metric, honest about unsupported ones
 */

import { useI18n, type TranslationKey } from '../../i18n';
import type { LiveCountsDto, LiveSnapshotDto } from '../../ipc/types';
import { compactNumber } from '../../pages/liveModel';
import { Skeleton, Stat } from '../ui';
import { StatusPill } from '../status';

/** One counter tile definition. */
interface CounterRow {
    readonly key: string;
    readonly labelKey: TranslationKey;
    readonly value: (counts: LiveCountsDto | undefined) => number | undefined;
}

/* Recorded facts only. A detected tool is not a connected tool, and a
 * historical agent is never counted as active. */
const COUNTER_ROWS: readonly CounterRow[] = [
    { key: 'monitored', labelKey: 'live.monitoredProjects', value: (c) => c?.monitoredProjects },
    { key: 'detected', labelKey: 'live.detectedTools', value: (c) => c?.detectedTools },
    { key: 'connected', labelKey: 'live.connectedTools', value: (c) => c?.connectedTools },
    { key: 'activeTools', labelKey: 'live.activeTools', value: (c) => c?.activeTools },
    { key: 'activeAgents', labelKey: 'live.activeAgents', value: (c) => c?.activeAgents },
    { key: 'activeSubagents', labelKey: 'live.activeSubagents', value: (c) => c?.activeSubagents },
    { key: 'activeModels', labelKey: 'live.activeModels', value: (c) => c?.activeModels },
    { key: 'activeSessions', labelKey: 'live.activeSessions', value: (c) => c?.activeSessions },
    { key: 'activeTasks', labelKey: 'live.activeTasks', value: (c) => c?.activeTasks },
    { key: 'changedFiles', labelKey: 'live.changedFiles', value: (c) => c?.changedFiles },
    { key: 'operations', labelKey: 'live.recordedOperations', value: (c) => c?.recordedOperations },
    { key: 'added', labelKey: 'live.linesAdded', value: (c) => c?.linesAdded },
    { key: 'removed', labelKey: 'live.linesRemoved', value: (c) => c?.linesRemoved },
    { key: 'switches', labelKey: 'live.modelSwitches', value: (c) => c?.modelSwitches },
    { key: 'conflicts', labelKey: 'live.recoveryConflicts', value: (c) => c?.recoveryConflicts },
    { key: 'recoveryApplied', labelKey: 'live.eventRecoveryApplied', value: (c) => c?.recoveryApplied },
];

/** Props of {@link LiveCounters}. */
export interface LiveCountersProps {
    /** Snapshot counts, or `undefined` before the first read settles. */
    counts: LiveSnapshotDto['counts'] | undefined;
    /** Renders placeholders while nothing has been read yet. */
    loading: boolean;
}

/**
 * The hero counter row of the command center.
 *
 * Counters are recorded facts; while nothing has been read yet every tile
 * shows a skeleton of the same footprint, and a value that the backend marks
 * as unsupported (token usage) renders the status kit's `unknown` pill instead
 * of a zero.
 */
export function LiveCounters({ counts, loading }: LiveCountersProps) {
    const { t } = useI18n();
    const pending = loading && counts === undefined;

    return (
        <section className="live-counters" aria-label={t('live.counters')}>
            <div className="live-panel__head">
                <h2 className="live-panel__title">{t('live.counters')}</h2>
                <span className="live-panel__hint">{t('live.countersHint')}</span>
            </div>
            <div className="live-counters__grid">
                {COUNTER_ROWS.map((row) => (
                    <Stat
                        key={row.key}
                        className="live-counter"
                        label={t(row.labelKey)}
                        value={
                            pending ? (
                                <Skeleton variant="rect" width="3.5rem" height="1.25rem" />
                            ) : (
                                compactNumber(row.value(counts) ?? 0)
                            )
                        }
                    />
                ))}
                <Stat
                    className="live-counter"
                    label={t('live.tokenUsage')}
                    value={
                        pending ? (
                            <Skeleton variant="rect" width="3.5rem" height="1.25rem" />
                        ) : counts?.tokenUsage.supported === true ? (
                            compactNumber(counts.tokenUsage.input + counts.tokenUsage.output)
                        ) : (
                            <StatusPill variant="unknown" label={t('live.notSupported')} />
                        )
                    }
                />
            </div>
            {counts !== undefined && counts.incompleteLineStats > 0 && (
                <p className="live-note">
                    {t('live.incompleteStats').replace('{count}', String(counts.incompleteLineStats))}
                </p>
            )}
        </section>
    );
}
