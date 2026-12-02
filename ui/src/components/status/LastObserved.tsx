/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LastObserved.tsx
 * Author: Ahmet Kiremitci
 * Description: Relative and absolute observation timestamp with an explicit unknown state
 */

import type { ReactNode } from 'react';

import { useI18n } from '../../i18n';
import { cn } from '../../lib/cn';
import { StatusPill } from './StatusPill';
import { formatRelative, parseTimestamp, relativePhrase, type ObservedAt } from './relativeTime';

import './status.css';

/** Props of {@link LastObserved}. */
export interface LastObservedProps {
    /** Observation timestamp; missing, empty or invalid renders as unknown. */
    observedAt?: ObservedAt;
    /** Overrides the translated "Last observed" prefix. */
    label?: ReactNode;
    /** Also renders the absolute timestamp next to the relative one. */
    showAbsolute?: boolean;
    /** Injected clock in epoch milliseconds; primarily a test seam. */
    now?: number;
    className?: string;
}

/**
 * Reports when something was last observed.
 *
 * Two rules make this component honest: it never renders a timestamp it could
 * not parse, and it never renders a relative phrase for a future timestamp
 * (clock skew), falling back to the absolute time instead. With no
 * observation at all the component says `Unknown` out loud.
 */
export function LastObserved({
    observedAt,
    label,
    showAbsolute = false,
    now,
    className,
}: LastObservedProps) {
    const { t, locale } = useI18n();
    const prefix = label ?? t('status.lastObserved');
    const atMs = parseTimestamp(observedAt);

    if (atMs === null) {
        return (
            <span
                className={cn('au-last-observed', 'au-last-observed--unknown', className)}
                data-state="unknown"
            >
                <span className="au-last-observed__label">{prefix}</span>
                <StatusPill variant="unknown" label={t('status.unknown')} />
            </span>
        );
    }

    const at = new Date(atMs);
    const absolute = at.toLocaleString(locale);
    const phrase = relativePhrase(atMs, now ?? Date.now());
    const relative = phrase ? formatRelative(phrase, t) : absolute;

    return (
        <span
            className={cn('au-last-observed', className)}
            data-state={phrase ? 'observed' : 'observed-absolute'}
            data-future={phrase ? undefined : 'true'}
        >
            <span className="au-last-observed__label">{prefix}</span>
            <time
                className="au-last-observed__time"
                dateTime={at.toISOString()}
                title={absolute}
            >
                {relative}
            </time>
            {showAbsolute && phrase ? (
                <span className="au-last-observed__absolute">{absolute}</span>
            ) : null}
        </span>
    );
}
