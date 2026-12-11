/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: charts.i18n.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Contract tests for the charts translation module
 */

import { describe, expect, it } from 'vitest';

import { en } from '../../i18n/locales/en';
import { tr } from '../../i18n/locales/tr';

/** Extracts the `{placeholder}` tokens of a template in sorted order. */
function placeholders(text: string): string[] {
    return (text.match(/\{[a-zA-Z]+\}/g) ?? []).sort();
}

describe('charts translations', () => {
    it('ships a non-empty key set in English', () => {
        const keys = Object.keys(en.charts);

        expect(keys.length).toBeGreaterThan(0);
        for (const key of keys) {
            expect(en.charts[key as keyof typeof en.charts]).not.toBe('');
        }
    });

    it('keeps the Turkish module structurally identical to English', () => {
        expect(Object.keys(tr.charts).sort()).toEqual(Object.keys(en.charts).sort());

        for (const key of Object.keys(en.charts) as Array<keyof typeof en.charts>) {
            expect(tr.charts[key]).not.toBe('');
        }
    });

    it('keeps the interpolation placeholders aligned between locales', () => {
        for (const key of Object.keys(en.charts) as Array<keyof typeof en.charts>) {
            expect(placeholders(tr.charts[key])).toEqual(placeholders(en.charts[key]));
        }
    });
});
