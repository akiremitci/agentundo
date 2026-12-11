/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ModelSwitchTimeline.tsx
 * Author: Ahmet Kiremitci
 * Description: Chronological list of recorded model and provider switches
 */

import { useI18n } from '../../i18n';
import type { LiveModelSwitchDto } from '../../ipc/types';
import { clockText } from './liveFormat';

/** Props of {@link ModelSwitchTimeline}. */
export interface ModelSwitchTimelineProps {
    /** Recorded switches inside the window. */
    switches: readonly LiveModelSwitchDto[];
}

/**
 * Model switch timeline.
 *
 * Each row is a recorded transition with its time, agent and from→to model.
 * Unreported names render as an em dash, never as a guessed value; with no
 * switches the list says so instead of implying stability it cannot prove.
 */
export function ModelSwitchTimeline({ switches }: ModelSwitchTimelineProps) {
    const { t, locale } = useI18n();

    return (
        <div className="live-switches">
            <h3 className="live-panel__title">{t('live.modelSwitchTimeline')}</h3>
            {switches.length === 0 ? (
                <p className="live-note">{t('live.noSwitches')}</p>
            ) : (
                <ol className="live-switch-list">
                    {switches.map((item) => (
                        <li key={`${item.segmentId}:${item.atMs}`}>
                            <span className="live-switch-list__time">
                                {clockText(item.atMs, locale)}
                            </span>
                            <span className="live-switch-list__agent">
                                {item.agentName ?? `#${item.agentId ?? '—'}`}
                            </span>
                            <span className="live-switch-list__change">
                                {item.fromModel ?? '—'} → {item.toModel ?? '—'}
                            </span>
                        </li>
                    ))}
                </ol>
            )}
        </div>
    );
}
