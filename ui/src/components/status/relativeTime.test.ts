/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: relativeTime.test.ts
 * Author: Ahmet Kiremitci
 * Description: Unit tests for timestamp parsing, relative phrases and staleness
 */

import { describe, expect, it } from 'vitest';

import { formatRelative, parseTimestamp, relativePhrase, stalenessOf } from './relativeTime';

const NOW = new Date('2026-06-01T12:00:00.000Z').getTime();

describe('parseTimestamp', () => {
    it('accepts epoch milliseconds, ISO strings and Date instances', () => {
        expect(parseTimestamp(NOW)).toBe(NOW);
        expect(parseTimestamp('2026-06-01T12:00:00.000Z')).toBe(NOW);
        expect(parseTimestamp(new Date(NOW))).toBe(NOW);
    });

    it.each([null, undefined, '', 'not-a-date', Number.NaN, Number.POSITIVE_INFINITY])(
        'returns null for the unusable input %s',
        (value) => {
            expect(parseTimestamp(value as string)).toBeNull();
        },
    );
});

describe('relativePhrase', () => {
    it('returns null for a future timestamp so no "ago" is ever invented', () => {
        expect(relativePhrase(NOW + 60_000, NOW)).toBeNull();
        expect(relativePhrase(Number.NaN, NOW)).toBeNull();
    });

    it('returns the just-now phrase below ten seconds', () => {
        expect(relativePhrase(NOW - 9_999, NOW)).toEqual({
            key: 'status.relativeJustNow',
            count: null,
        });
    });

    it('selects the plural wording for seconds and the matching key per unit', () => {
        expect(relativePhrase(NOW - 15_000, NOW)).toEqual({
            key: 'status.relativeSecondPlural',
            count: 15,
        });
        expect(relativePhrase(NOW - 61_000, NOW)).toEqual({
            key: 'status.relativeMinuteSingular',
            count: 1,
        });
        expect(relativePhrase(NOW - 2 * 3_600_000, NOW)).toEqual({
            key: 'status.relativeHourPlural',
            count: 2,
        });
        expect(relativePhrase(NOW - 3 * 86_400_000, NOW)).toEqual({
            key: 'status.relativeDayPlural',
            count: 3,
        });
    });
});

describe('formatRelative', () => {
    it('substitutes {count} into the translated phrase', () => {
        const translator = (key: string) =>
            key === 'status.relativeMinutePlural' ? '{count} minutes ago' : key;

        expect(formatRelative({ key: 'status.relativeMinutePlural', count: 2 }, translator)).toBe(
            '2 minutes ago',
        );
        expect(formatRelative({ key: 'status.relativeJustNow', count: null }, translator)).toBe(
            'status.relativeJustNow',
        );
    });
});

describe('stalenessOf', () => {
    it('marks data inside the threshold as fresh', () => {
        expect(stalenessOf(NOW - 60_000, 5 * 60_000, NOW)).toBe('fresh');
    });

    it('marks data past the threshold as stale', () => {
        expect(stalenessOf(NOW - 5 * 60_000 - 1, 5 * 60_000, NOW)).toBe('stale');
    });

    it('answers unknown for missing or unparseable observations', () => {
        expect(stalenessOf(undefined, 1_000, NOW)).toBe('unknown');
        expect(stalenessOf(null, 1_000, NOW)).toBe('unknown');
        expect(stalenessOf('garbage', 1_000, NOW)).toBe('unknown');
    });

    it.each([0, -1, Number.NaN, Number.POSITIVE_INFINITY])(
        'answers unknown for the unusable threshold %s',
        (thresholdMs) => {
            expect(stalenessOf(NOW - 1, thresholdMs, NOW)).toBe('unknown');
        },
    );

    it('treats a future observation as not stale instead of failing', () => {
        expect(stalenessOf(NOW + 60_000, 1_000, NOW)).toBe('fresh');
    });
});
