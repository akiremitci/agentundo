/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: relativeTime.ts
 * Author: Ahmet Kiremitci
 * Description: Timestamp parsing and pluralisation-safe relative time helpers
 */

import type { TranslationKey } from '../../i18n';

/**
 * Every shape a caller may hand over as an observation timestamp. `undefined`,
 * `null` and `''` all mean "no observation was recorded".
 */
export type ObservedAt = string | number | Date | null | undefined;

/** Units used by the relative time phrases, coarsest last. */
export type RelativeUnit = 'second' | 'minute' | 'hour' | 'day';

/** A relative phrase that still has to be translated by the caller. */
export interface RelativePhrase {
    /** Translation key carrying a `{count}` placeholder, except for "just now". */
    key: TranslationKey;
    /** Value substituted for `{count}`; `null` for the placeholder-free phrase. */
    count: number | null;
}

/** Freshness verdict: three honest answers, one per possible evidence state. */
export type Staleness = 'fresh' | 'stale' | 'unknown';

/** Translation keys per unit; kept as a literal map so `t()` type-checks. */
const RELATIVE_KEYS: Record<
    'minute' | 'hour' | 'day',
    { singular: TranslationKey; plural: TranslationKey }
> = {
    minute: { singular: 'status.relativeMinuteSingular', plural: 'status.relativeMinutePlural' },
    hour: { singular: 'status.relativeHourSingular', plural: 'status.relativeHourPlural' },
    day: { singular: 'status.relativeDaySingular', plural: 'status.relativeDayPlural' },
};

/** Below this age the observation is described as "just now". */
const JUST_NOW_MS = 10_000;

/**
 * Converts any accepted timestamp shape into epoch milliseconds.
 *
 * Returns `null` for every missing, unparseable or non-finite input so a bad
 * value can never be mistaken for a real observation.
 */
export function parseTimestamp(value: ObservedAt): number | null {
    if (value === null || value === undefined || value === '') {
        return null;
    }

    const parsed =
        value instanceof Date
            ? value.getTime()
            : typeof value === 'number'
              ? value
              : Date.parse(value);

    return Number.isFinite(parsed) ? parsed : null;
}

/**
 * Describes how long ago `atMs` was, relative to `nowMs`.
 *
 * Returns `null` when the timestamp lies in the future (clock skew), because
 * a relative claim such as "2 minutes ago" would be a lie and the absolute
 * time is the only honest rendering in that case.
 */
export function relativePhrase(atMs: number, nowMs: number): RelativePhrase | null {
    const diffMs = nowMs - atMs;
    if (!Number.isFinite(diffMs) || diffMs < 0) {
        return null;
    }
    if (diffMs < JUST_NOW_MS) {
        return { key: 'status.relativeJustNow', count: null };
    }

    const totalSeconds = Math.floor(diffMs / 1000);
    if (totalSeconds < 60) {
        // Below the just-now threshold the phrase has no count, so seconds
        // always render with the plural wording.
        return { key: 'status.relativeSecondPlural', count: totalSeconds };
    }
    const totalMinutes = Math.floor(totalSeconds / 60);
    if (totalMinutes < 60) {
        return phrase('minute', totalMinutes);
    }
    const totalHours = Math.floor(totalMinutes / 60);
    if (totalHours < 24) {
        return phrase('hour', totalHours);
    }
    return phrase('day', Math.floor(totalHours / 24));
}

function phrase(unit: 'minute' | 'hour' | 'day', count: number): RelativePhrase {
    const keys = RELATIVE_KEYS[unit];
    return { key: count === 1 ? keys.singular : keys.plural, count };
}

/**
 * Translates a phrase and substitutes `{count}`.
 *
 * The placeholder replacement is intentionally simple: both locales ship the
 * same placeholder, so no locale-specific plural machinery is needed.
 */
export function formatRelative(
    phraseParts: RelativePhrase,
    t: (key: TranslationKey) => string,
): string {
    const text = t(phraseParts.key);
    return phraseParts.count === null ? text : text.replace('{count}', String(phraseParts.count));
}

/**
 * Classifies an observation against a caller-supplied threshold.
 *
 * Anything that cannot be evaluated — a missing timestamp, an unparseable
 * date, a non-positive or non-finite threshold — is `unknown`, never `fresh`:
 * the absence of evidence must not read as a healthy state.
 */
export function stalenessOf(
    observedAt: ObservedAt,
    thresholdMs: number,
    nowMs: number,
): Staleness {
    const atMs = parseTimestamp(observedAt);
    if (atMs === null || !Number.isFinite(thresholdMs) || thresholdMs <= 0) {
        return 'unknown';
    }
    return nowMs - atMs > thresholdMs ? 'stale' : 'fresh';
}
