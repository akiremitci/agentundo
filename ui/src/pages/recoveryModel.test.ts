/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: recoveryModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Tests for the pure recovery screen helpers
 */

import { describe, expect, it } from 'vitest';

import type { RecoveryPlanConflictDto, RecoverySessionDto } from '../ipc/types';
import {
    buildApplyRequest,
    buildPlanRequest,
    canApply,
    collectAgentNames,
    defaultResolutions,
    errorExcerpt,
    hasRestoreAnyway,
    isScopeReady,
    parseDiffPreview,
    truncateFingerprint,
    type ApplyGate,
    type RecoveryScopeSelection,
} from './recoveryModel';

function session(id: number, agent: string | null): RecoverySessionDto {
    return {
        id,
        agent,
        changeSetCount: 1,
        latestChangeAt: '2026-01-01T00:00:00.000Z',
    };
}

function conflict(path: string): RecoveryPlanConflictDto {
    return { path, reason: 'content changed', options: ['keep_current', 'restore_anyway'] };
}

function gate(overrides: Partial<ApplyGate> = {}): ApplyGate {
    return {
        hasPlan: true,
        confirmChecked: true,
        hasRestoreAnyway: false,
        safetyAckChecked: false,
        pending: false,
        ...overrides,
    };
}

describe('parseDiffPreview', () => {
    it('returns an empty list for blank previews', () => {
        expect(parseDiffPreview('')).toEqual([]);
        expect(parseDiffPreview('   \n')).toEqual([]);
    });

    it('classifies unified-style lines', () => {
        const preview = [
            '@@ -1,3 +1,3 @@',
            ' context',
            '-old line',
            '+new line',
            '(file already matches the target content)',
        ].join('\n');

        expect(parseDiffPreview(preview)).toEqual([
            { kind: 'header', text: '@@ -1,3 +1,3 @@' },
            { kind: 'context', text: 'context' },
            { kind: 'remove', text: 'old line' },
            { kind: 'add', text: 'new line' },
            { kind: 'meta', text: '(file already matches the target content)' },
        ]);
    });

    it('ignores a single trailing newline but keeps empty interior lines', () => {
        expect(parseDiffPreview('+first\n\n+second\n')).toEqual([
            { kind: 'add', text: 'first' },
            { kind: 'meta', text: '' },
            { kind: 'add', text: 'second' },
        ]);
    });
});

describe('scope mapping', () => {
    it('accepts project scope without a value', () => {
        expect(isScopeReady({ kind: 'project', value: '' })).toBe(true);
    });

    it('requires a value for the other scopes', () => {
        expect(isScopeReady({ kind: 'file', value: '   ' })).toBe(false);
        expect(isScopeReady({ kind: 'file', value: 'src/main.rs' })).toBe(true);
        expect(isScopeReady({ kind: 'agent', value: 'claude' })).toBe(true);
    });

    it('requires positive numeric session and operation ids', () => {
        expect(isScopeReady({ kind: 'session', value: '0' })).toBe(false);
        expect(isScopeReady({ kind: 'session', value: '12a' })).toBe(false);
        expect(isScopeReady({ kind: 'session', value: '42' })).toBe(true);
        expect(isScopeReady({ kind: 'operation', value: '7' })).toBe(true);
    });

    it('sends numeric scopes as numbers and trims textual scopes', () => {
        expect(buildPlanRequest('undo', { kind: 'session', value: ' 42 ' })).toEqual({
            direction: 'undo',
            scope: { kind: 'session', value: 42 },
        });
        expect(buildPlanRequest('redo', { kind: 'file', value: ' src/lib.rs ' })).toEqual({
            direction: 'redo',
            scope: { kind: 'file', value: 'src/lib.rs' },
        });
        expect(buildPlanRequest('undo', { kind: 'project', value: '' })).toEqual({
            direction: 'undo',
            scope: { kind: 'project' },
        });
    });
});

describe('conflict resolution mapping', () => {
    it('defaults every conflict to keeping the current content', () => {
        expect(defaultResolutions([conflict('a.ts'), conflict('b.ts')])).toEqual({
            'a.ts': 'keep_current',
            'b.ts': 'keep_current',
        });
    });

    it('reports restore-anyway only when one conflict requests it', () => {
        expect(hasRestoreAnyway({ 'a.ts': 'keep_current' })).toBe(false);
        expect(hasRestoreAnyway({})).toBe(false);
        expect(hasRestoreAnyway({ 'a.ts': 'keep_current', 'b.ts': 'restore_anyway' })).toBe(true);
    });

    it('maps the resolution set onto the apply payload', () => {
        const scope: RecoveryScopeSelection = { kind: 'project', value: '' };
        expect(buildApplyRequest('undo', scope, { 'a.ts': 'keep_current' }, true)).toEqual({
            direction: 'undo',
            scope: { kind: 'project' },
            allowRestoreAnyway: false,
            confirm: true,
        });
        expect(
            buildApplyRequest('redo', scope, { 'a.ts': 'restore_anyway' }, true),
        ).toMatchObject({ allowRestoreAnyway: true });
    });
});

describe('canApply', () => {
    it('requires a previewed plan', () => {
        expect(canApply(gate({ hasPlan: false }))).toBe(false);
    });

    it('stays disabled until the confirmation checkbox is ticked', () => {
        expect(canApply(gate({ confirmChecked: false }))).toBe(false);
        expect(canApply(gate())).toBe(true);
    });

    it('is disabled while a request is pending', () => {
        expect(canApply(gate({ pending: true }))).toBe(false);
    });

    it('requires the safety acknowledgement for restore-anyway overrides', () => {
        expect(canApply(gate({ hasRestoreAnyway: true }))).toBe(false);
        expect(canApply(gate({ hasRestoreAnyway: true, safetyAckChecked: true }))).toBe(true);
    });
});

describe('collectAgentNames', () => {
    it('deduplicates, drops empty values and sorts the names', () => {
        const names = collectAgentNames([
            session(1, 'claude'),
            session(2, null),
            session(3, '  '),
            session(4, 'codex'),
            session(5, 'claude'),
        ]);

        expect(names).toEqual(['claude', 'codex']);
    });
});

describe('formatting helpers', () => {
    it('truncates long fingerprints', () => {
        expect(truncateFingerprint('abc', 10)).toBe('abc');
        expect(truncateFingerprint('abcdefghij', 4)).toBe('abcd…');
    });

    it('shortens error excerpts and renders a dash when absent', () => {
        expect(errorExcerpt(null)).toBe('—');
        expect(errorExcerpt('')).toBe('—');
        expect(errorExcerpt('short')).toBe('short');
        expect(errorExcerpt('x'.repeat(90))).toHaveLength(81);
    });
});
