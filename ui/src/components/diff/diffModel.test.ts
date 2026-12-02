/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: diffModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Unit tests for the pure derivation logic of the diff viewer
 */

import { describe, expect, it } from 'vitest';

import { buildRows, numberLines, parseHunkHeader, resolveLanguage, statusTone } from './diffModel';
import type { DiffLine } from './types';

const SAMPLE: DiffLine[] = [
    { kind: 'context', text: 'const keep = 1;' },
    { kind: 'remove', text: 'const gone = 2;' },
    { kind: 'add', text: 'const fresh = 3;' },
    { kind: 'add', text: 'const extra = 4;' },
    { kind: 'context', text: '' },
];

describe('parseHunkHeader', () => {
    it('parses counts and starts', () => {
        expect(parseHunkHeader('@@ -10,3 +12,5 @@ function apply()')).toEqual({
            oldStart: 10,
            oldCount: 3,
            newStart: 12,
            newCount: 5,
        });
    });

    it('treats missing counts as one line', () => {
        expect(parseHunkHeader('@@ -7 +7 @@')).toEqual({
            oldStart: 7,
            oldCount: 1,
            newStart: 7,
            newCount: 1,
        });
    });

    it('returns null for an unparseable header', () => {
        expect(parseHunkHeader('diff --git a/src/lib.ts b/src/lib.ts')).toBeNull();
    });
});

describe('numberLines', () => {
    it('advances only the side a line belongs to', () => {
        const numbered = numberLines(SAMPLE, '@@ -10,3 +10,5 @@');

        expect(numbered.map((line) => [line.oldNumber, line.newNumber])).toEqual([
            [10, 10],
            [11, null],
            [null, 11],
            [null, 12],
            [12, 13],
        ]);
    });

    it('honours explicit line numbers over the header', () => {
        const numbered = numberLines(
            [{ kind: 'remove', text: 'x', oldNumber: 42, newNumber: null }],
            '@@ -1,1 +1,1 @@',
        );

        expect(numbered[0]?.oldNumber).toBe(42);
    });

    it('numbers from one when the header cannot be parsed', () => {
        const numbered = numberLines([{ kind: 'add', text: 'x' }], 'meta note');

        expect(numbered[0]?.newNumber).toBe(1);
        expect(numbered[0]?.oldNumber).toBeNull();
    });
});

describe('buildRows unified', () => {
    it('keeps every line as its own row in original order', () => {
        const rows = buildRows(SAMPLE, '@@ -10,3 +10,5 @@', 'unified');

        expect(rows.map((row) => row.kind)).toEqual([
            'context',
            'remove',
            'add',
            'add',
            'context',
        ]);
        expect(rows[1]?.old?.text).toBe('const gone = 2;');
        expect(rows[1]?.new).toBeNull();
        expect(rows[2]?.old).toBeNull();
        expect(rows[2]?.new?.text).toBe('const fresh = 3;');
    });

    it('emits meta lines as full-width rows', () => {
        const rows = buildRows(
            [{ kind: 'meta', text: '(no changes)' }],
            '@@ -1,1 +1,1 @@',
            'unified',
        );

        expect(rows).toHaveLength(1);
        expect(rows[0]?.kind).toBe('meta');
        expect(rows[0]?.full?.text).toBe('(no changes)');
    });
});

describe('buildRows split', () => {
    it('pairs the k-th removal with the k-th addition', () => {
        const rows = buildRows(SAMPLE, '@@ -10,3 +10,5 @@', 'split');

        expect(rows.map((row) => row.kind)).toEqual([
            'context',
            'change',
            'change',
            'context',
        ]);

        const firstChange = rows[1];
        expect(firstChange?.old?.text).toBe('const gone = 2;');
        expect(firstChange?.new?.text).toBe('const fresh = 3;');

        const secondChange = rows[2];
        expect(secondChange?.old).toBeNull();
        expect(secondChange?.new?.text).toBe('const extra = 4;');
    });

    it('blanks the new side of an unmatched removal', () => {
        const rows = buildRows(
            [
                { kind: 'remove', text: 'only old 1' },
                { kind: 'remove', text: 'only old 2' },
            ],
            '@@ -1,2 +0,0 @@',
            'split',
        );

        expect(rows).toHaveLength(2);
        expect(rows[0]?.old?.text).toBe('only old 1');
        expect(rows[0]?.new).toBeNull();
        expect(rows[1]?.old?.text).toBe('only old 2');
        expect(rows[1]?.new).toBeNull();
    });
});

describe('resolveLanguage', () => {
    it('maps well-known extensions', () => {
        expect(resolveLanguage('src/app.tsx')).toBe('tsx');
        expect(resolveLanguage('src/app.ts')).toBe('typescript');
        expect(resolveLanguage('src/app.jsx')).toBe('jsx');
        expect(resolveLanguage('src/app.js')).toBe('javascript');
        expect(resolveLanguage('tsconfig.json')).toBe('json');
        expect(resolveLanguage('README.md')).toBe('markdown');
        expect(resolveLanguage('src/lib.rs')).toBe('rust');
    });

    it('lets an explicit language win over the extension', () => {
        expect(resolveLanguage('notes.txt', 'rust')).toBe('rust');
    });

    it('falls back to plain text for unknown languages and extensions', () => {
        expect(resolveLanguage('src/app.ts', 'klingon')).toBe('');
        expect(resolveLanguage('src/thing.customlang')).toBe('');
        expect(resolveLanguage('Makefile')).toBe('');
        expect(resolveLanguage('notes.txt', 'text')).toBe('');
    });
});

describe('statusTone', () => {
    it('maps change types to badge tones and keeps unknowns neutral', () => {
        expect(statusTone('added')).toBe('success');
        expect(statusTone('modified')).toBe('info');
        expect(statusTone('deleted')).toBe('danger');
        expect(statusTone('repaired')).toBe('neutral');
    });
});
