/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LiveHealth.tsx
 * Author: Ahmet Kiremitci
 * Description: Watcher and adapter health rendered with the shared status kit
 */

import { useI18n } from '../../i18n';
import type { LiveSnapshotDto } from '../../ipc/types';
import { ConnectionState, LastObserved, StatusPill } from '../status';
import { adapterConnectionState, adapterSupportLabel } from './liveFormat';

/** Props of {@link LiveHealth}. */
export interface LiveHealthProps {
    /** Latest snapshot, or `null` before the first read. */
    snapshot: LiveSnapshotDto | null;
}

/**
 * Watcher and adapter health.
 *
 * Only measured facts are shown. `pendingEvents` null renders the `unknown`
 * pill instead of a zero, `lastSuccessfulPoll` uses {@link LastObserved} so a
 * missing timestamp is explicit, adapter status uses the shared
 * {@link ConnectionState}, and adapter errors are never hidden. AgentUndo's own
 * CPU and RAM usage is stated as not measurable rather than estimated.
 */
export function LiveHealth({ snapshot }: LiveHealthProps) {
    const { t } = useI18n();
    const health = snapshot?.health;

    const watcherVariant: 'success' | 'neutral' =
        health?.watcherEnabled === true ? 'success' : 'neutral';

    return (
        <div className="live-health">
            <dl className="live-health__facts">
                <div>
                    <dt>{t('live.watcherState')}</dt>
                    <dd>{health?.watcherState ?? '—'}</dd>
                </div>
                <div>
                    <dt>{t('live.watcherEnabled')}</dt>
                    <dd>
                        <StatusPill
                            size="sm"
                            variant={watcherVariant}
                            label={
                                health?.watcherEnabled === true
                                    ? t('live.watcherEnabled')
                                    : t('live.watcherDisabled')
                            }
                        />
                    </dd>
                </div>
                <div>
                    <dt>{t('live.watcherRunning')}</dt>
                    <dd>{health?.watcherRunning === true ? t('live.watcherRunning') : '—'}</dd>
                </div>
                <div>
                    <dt>{t('live.watchedProjects')}</dt>
                    <dd>{health?.watchedProjects ?? 0}</dd>
                </div>
                <div>
                    <dt>{t('live.lastPoll')}</dt>
                    <dd>
                        <LastObserved
                            label=""
                            observedAt={
                                health?.lastSuccessfulPoll !== null &&
                                health?.lastSuccessfulPoll !== undefined &&
                                health.lastSuccessfulPoll > 0
                                    ? health.lastSuccessfulPoll
                                    : null
                            }
                        />
                    </dd>
                </div>
                <div>
                    <dt>{t('live.pollingInterval')}</dt>
                    <dd>{((health?.pollingIntervalMs ?? 0) / 1000).toFixed(0)}s</dd>
                </div>
                <div>
                    <dt>{t('live.pendingEvents')}</dt>
                    <dd>
                        {health?.pendingEvents === null || health?.pendingEvents === undefined ? (
                            <StatusPill
                                size="sm"
                                variant="unknown"
                                label={t('live.notSupported')}
                            />
                        ) : (
                            health.pendingEvents
                        )}
                    </dd>
                </div>
                <div>
                    <dt>{t('live.lastRecorded')}</dt>
                    <dd>{health?.lastRecordedAt ?? '—'}</dd>
                </div>
            </dl>

            <section className="live-adapters" aria-label={t('live.adapters')}>
                <h3 className="live-panel__title">{t('live.adapters')}</h3>
                {(health?.adapters ?? []).length === 0 ? (
                    <p className="live-note">{t('live.notSupported')}</p>
                ) : (
                    <ul className="live-adapters__list">
                        {(health?.adapters ?? []).map((adapter) => (
                            <li key={adapter.tool} className="live-adapter">
                                <header>
                                    <span className="live-adapter__name">{adapter.displayName}</span>
                                    <ConnectionState
                                        state={adapterConnectionState(adapter.status)}
                                    />
                                </header>
                                <p className="live-adapter__support">
                                    {t(adapterSupportLabel(adapter.support))}
                                </p>
                                {adapter.lastError !== null && adapter.lastError !== '' ? (
                                    <p className="live-adapter__error" role="note">
                                        {adapter.lastError}
                                    </p>
                                ) : (
                                    <p className="live-note">{t('live.noErrors')}</p>
                                )}
                            </li>
                        ))}
                    </ul>
                )}
            </section>

            <section className="live-resources">
                <h3 className="live-panel__title">{t('live.resources')}</h3>
                <p className="live-note">{t('live.resourcesUnavailable')}</p>
            </section>

            <section className="live-limitations-section">
                <h3 className="live-panel__title">{t('live.limitations')}</h3>
                {(health?.limitations ?? []).length === 0 ? (
                    <p className="live-note">{t('live.notSupported')}</p>
                ) : (
                    <ul className="live-limitations">
                        {(health?.limitations ?? []).map((limitation) => (
                            <li key={limitation}>{limitation}</li>
                        ))}
                    </ul>
                )}
            </section>
        </div>
    );
}
