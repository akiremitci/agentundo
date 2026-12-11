/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: status.ts
 * Author: Ahmet Kiremitci
 * Description: Turkish strings for the status shared components
 */

export const status = {
    /* Honest states: "unknown" is a first-class answer, never a confident green. */
    unknown: 'Bilinmiyor',
    fresh: 'Güncel',
    stale: 'Güncel değil',

    /* Connection and adapter states. */
    connected: 'Bağlı',
    connecting: 'Bağlanıyor',
    disconnected: 'Bağlantı kesildi',
    degraded: 'Kısıtlı',

    /* Observation timestamps. */
    lastObserved: 'Son gözlem',
    health: 'Sağlık',

    /* Relative time wording. Turkish keeps one form for every count, but both
     * keys stay present so the key set matches English exactly. Seconds only
     * appear in plural because the first seconds read as "az önce". */
    relativeJustNow: 'az önce',
    relativeSecondPlural: '{count} saniye önce',
    relativeMinuteSingular: '{count} dakika önce',
    relativeMinutePlural: '{count} dakika önce',
    relativeHourSingular: '{count} saat önce',
    relativeHourPlural: '{count} saat önce',
    relativeDaySingular: '{count} gün önce',
    relativeDayPlural: '{count} gün önce',
};
