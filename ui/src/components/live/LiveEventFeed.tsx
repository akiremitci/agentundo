/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LiveEventFeed.tsx
 * Author: Ahmet Kiremitci
 * Description: Recorded event feed with severity, source and observation-time rendering
 */

import { useI18n, type TranslationKey } from '../../i18n';
import type { LiveEventDto } from '../../ipc/types';
import { IconActivity } from '../icons';
import { Badge, EmptyState } from '../ui';
import { LastObserved, StatusPill, type StatusPillVariant } from '../status';
import { clockText } from './liveFormat';

/** Props of {@link LiveEventFeed}. */
export interface LiveEventFeedProps {
    /** Recorded events, newest first, after filtering. */
    events: readonly LiveEventDto[];
    /** Whether the visual stream is paused; pausing never stops recording. */
    paused: boolean;
    /** Translated label for an event kind. */
    eventLabel: (kind: string) => string;
}

/** Pill tone per event severity. */
const SEVERITY_VARIANTS: Readonly<Record<LiveEventDto['severity'], StatusPillVariant>> = {
    info: 'info',
    warning: 'warning',
    error: 'danger',
};

/** Translation key per event severity. */
const SEVERITY_LABELS: Readonly<Record<LiveEventDto['severity'], TranslationKey>> = {
    info: 'live.severityInfo',
    warning: 'live.severityWarning',
    error: 'live.severityError',
};

/**
 * The live event feed.
 *
 * Every row is a recorded fact or an adapter push the backend returned; the
 * feed never invents activity. New rows animate in when they arrive and a
 * mount animation is dropped under reduced motion. While paused, rows stop
 * being merged but everything already recorded stays visible. `aria-live`
 * announces additions unless paused, and each row names its source plus when
 * it occurred and when it was observed.
 */
export function LiveEventFeed({ events, paused, eventLabel }: LiveEventFeedProps) {
    const { t, locale } = useI18n();

    if (events.length === 0) {
        return (
            <EmptyState
                compact
                icon={<IconActivity size={22} />}
                title={t('live.noEvents')}
                description={t('live.noEventsBody')}
            />
        );
    }

    return (
        <ul
            className={paused ? 'live-stream live-stream--paused' : 'live-stream'}
            aria-live={paused ? 'off' : 'polite'}
            aria-relevant="additions"
        >
            {events.map((event) => {
                const meta = [event.tool, event.agent, event.model, event.provider, event.router]
                    .filter((value): value is string => value !== null && value !== '')
                    .join(' · ');
                return (
                    <li
                        key={event.key}
                        className="live-event"
                        data-severity={event.severity}
                        data-source={event.source}
                    >
                        <span className="live-event__marker" aria-hidden="true" />
                        <div className="live-event__body">
                            <div className="live-event__head">
                                <span className="live-event__kind">{eventLabel(event.kind)}</span>
                                <time
                                    className="live-event__when"
                                    dateTime={
                                        Number.isFinite(event.at)
                                            ? new Date(event.at).toISOString()
                                            : undefined
                                    }
                                >
                                    {clockText(event.at, locale)}
                                </time>
                            </div>
                            <p className="live-event__meta">
                                {meta === '' ? t('live.unknown') : meta}
                                {event.message !== null && event.message !== ''
                                    ? ` — ${event.message}`
                                    : ''}
                            </p>
                            <div className="live-event__foot">
                                <Badge
                                    tone={event.source === 'live' ? 'accent' : 'neutral'}
                                    size="sm"
                                >
                                    {event.source === 'live'
                                        ? t('live.sourceLive')
                                        : t('live.sourceRecorded')}
                                </Badge>
                                <StatusPill
                                    size="sm"
                                    variant={SEVERITY_VARIANTS[event.severity]}
                                    label={t(SEVERITY_LABELS[event.severity])}
                                />
                                <LastObserved
                                    label={t('live.observedTime')}
                                    observedAt={event.observedAt > 0 ? event.observedAt : null}
                                />
                            </div>
                        </div>
                    </li>
                );
            })}
        </ul>
    );
}
