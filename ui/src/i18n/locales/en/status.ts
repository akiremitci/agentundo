/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: status.ts
 * Author: Ahmet Kiremitci
 * Description: English strings for the status shared components
 */

export const status = {
    /* Honest states: "unknown" is a first-class answer, never a confident green. */
    unknown: 'Unknown',
    fresh: 'Fresh',
    stale: 'Stale',

    /* Connection and adapter states. */
    connected: 'Connected',
    connecting: 'Connecting',
    disconnected: 'Disconnected',
    degraded: 'Degraded',

    /* Observation timestamps. */
    lastObserved: 'Last observed',
    health: 'Health',

    /* Relative time wording. Each phrase is pluralisation-safe: singular and
     * plural keys are separate so no locale has to fake a plural rule.
     * `{count}` is replaced with the number at render time. The "just now"
     * phrase covers the first seconds, so seconds only ever appear in plural. */
    relativeJustNow: 'just now',
    relativeSecondPlural: '{count} seconds ago',
    relativeMinuteSingular: '{count} minute ago',
    relativeMinutePlural: '{count} minutes ago',
    relativeHourSingular: '{count} hour ago',
    relativeHourPlural: '{count} hours ago',
    relativeDaySingular: '{count} day ago',
    relativeDayPlural: '{count} days ago',
};
