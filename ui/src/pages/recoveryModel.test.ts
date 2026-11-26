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
    ApplyRequestError,
    appliesTargetMode,
    buildApplyRequest,
    buildPlanRequest,
    canApply,
    collectAgentNames,
    defaultResolutions,
    errorExcerpt,
    formatLockAge,
    formatTargetMode,
    hasAbort,
    hasRestoreAnyway,
    hunkSelectionFromPlan,
    isScopeReady,
    isStalePlanOutcome,
    lockLivenessHint,
    parseDiffPreview,
    RECOVERY_SCOPE_KINDS,
    reconcilePrefillWithRegistry,
    recoveryPrefillFromSearch,
    sameHunkSelection,
    toConflictResolutions,
    toHunkSelections,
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
        abortSelected: false,
        pending: false,
        ...overrides,
    };
}

/** Fingerprint carrier accepted by {@link buildApplyRequest}. */
const previewedPlan = { fingerprint: 'sha256:abc123' };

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

    it('requires a numeric root session for a session tree and text for a task', () => {
        expect(isScopeReady({ kind: 'sessionTree', value: '' })).toBe(false);
        expect(isScopeReady({ kind: 'sessionTree', value: '0' })).toBe(false);
        expect(isScopeReady({ kind: 'sessionTree', value: '42' })).toBe(true);
        expect(isScopeReady({ kind: 'task', value: '   ' })).toBe(false);
        expect(isScopeReady({ kind: 'task', value: 'AG-7' })).toBe(true);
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

    it('maps the camelCase session tree kind onto the backend snake_case tag', () => {
        expect(buildPlanRequest('undo', { kind: 'sessionTree', value: ' 42 ' })).toEqual({
            direction: 'undo',
            scope: { kind: 'session_tree', value: 42 },
        });
        expect(buildPlanRequest('undo', { kind: 'task', value: ' AG-7 ' })).toEqual({
            direction: 'undo',
            scope: { kind: 'task', value: 'AG-7' },
        });
    });
});

describe('conflict resolution mapping', () => {
    const scope: RecoveryScopeSelection = { kind: 'project', value: '' };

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
        expect(hasRestoreAnyway({ 'a.ts': 'abort', 'b.ts': 'keep_current' })).toBe(false);
    });

    it('detects an abort decision', () => {
        expect(hasAbort({ 'a.ts': 'keep_current', 'b.ts': 'abort' })).toBe(true);
        expect(hasAbort({ 'a.ts': 'restore_anyway' })).toBe(false);
        expect(hasAbort({})).toBe(false);
    });

    it('emits the previewed fingerprint and every per-path resolution', () => {
        const request = buildApplyRequest(
            'undo',
            scope,
            previewedPlan,
            { 'b.ts': 'restore_anyway', 'a.ts': 'keep_current' },
            true,
        );

        expect(request).toEqual({
            direction: 'undo',
            scope: { kind: 'project' },
            allowRestoreAnyway: true,
            fingerprint: 'sha256:abc123',
            resolutions: [
                { path: 'a.ts', resolution: 'keep_current' },
                { path: 'b.ts', resolution: 'restore_anyway' },
            ],
            confirm: true,
        });
    });

    it('keeps per-file choices independent of the legacy global flag', () => {
        const request = buildApplyRequest(
            'redo',
            { kind: 'file', value: ' src/lib.rs ' },
            previewedPlan,
            { 'a.ts': 'restore_anyway', 'b.ts': 'keep_current' },
            true,
        );

        expect(request.scope).toEqual({ kind: 'file', value: 'src/lib.rs' });
        expect(request.allowRestoreAnyway).toBe(true);
        expect(request.resolutions).toEqual([
            { path: 'a.ts', resolution: 'restore_anyway' },
            { path: 'b.ts', resolution: 'keep_current' },
        ]);
        expect(request.fingerprint).toBe('sha256:abc123');
    });

    it('refuses to build a request before a plan was previewed', () => {
        expect(() => buildApplyRequest('undo', scope, null, {}, true)).toThrow(ApplyRequestError);
        expect(() => buildApplyRequest('undo', scope, null, {}, true)).toThrow(
            /preview a plan before applying/,
        );

        try {
            buildApplyRequest('undo', scope, { fingerprint: '   ' }, {}, true);
            throw new Error('an empty fingerprint must be rejected');
        } catch (cause) {
            expect(cause).toBeInstanceOf(ApplyRequestError);
            expect((cause as ApplyRequestError).problem).toBe('no_plan');
        }
    });

    it('refuses to build a request when any conflict was set to abort', () => {
        try {
            buildApplyRequest(
                'undo',
                scope,
                previewedPlan,
                { 'a.ts': 'keep_current', 'b.ts': 'abort' },
                true,
            );
            throw new Error('an abort decision must be rejected');
        } catch (cause) {
            expect(cause).toBeInstanceOf(ApplyRequestError);
            expect((cause as ApplyRequestError).problem).toBe('abort_selected');
        }
    });

    it('sorts the resolution array by path', () => {
        expect(toConflictResolutions({ zeta: 'keep_current', alpha: 'abort' })).toEqual([
            { path: 'alpha', resolution: 'abort' },
            { path: 'zeta', resolution: 'keep_current' },
        ]);
    });
});

describe('apply outcome interpretation', () => {
    it('recognises a stale plan refusal', () => {
        expect(
            isStalePlanOutcome({
                result: 'conflict',
                operationId: null,
                message: 'the plan changed since it was reviewed; preview it again',
                fileResults: {},
                conflicts: [],
                safetySnapshots: {},
                safetySnapshotCount: 0,
            }),
        ).toBe(true);

        expect(
            isStalePlanOutcome({
                result: 'conflict',
                operationId: null,
                message: 'plan contains conflicts that cannot be restored safely',
                fileResults: {},
                conflicts: [],
                safetySnapshots: {},
                safetySnapshotCount: 0,
            }),
        ).toBe(false);

        expect(
            isStalePlanOutcome({
                result: 'applied',
                operationId: 1,
                message: 'the plan changed since it was reviewed',
                fileResults: {},
                conflicts: [],
                safetySnapshots: {},
                safetySnapshotCount: 0,
            }),
        ).toBe(false);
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

    it('is disabled when a conflict is set to abort', () => {
        expect(canApply(gate({ abortSelected: true }))).toBe(false);
        expect(
            canApply(gate({ abortSelected: true, hasRestoreAnyway: true, safetyAckChecked: true })),
        ).toBe(false);
    });
});

describe('scope kinds', () => {
    it('offers every scope the backend supports', () => {
        expect(RECOVERY_SCOPE_KINDS).toEqual([
            'project',
            'agent',
            'session',
            'sessionTree',
            'task',
            'file',
            'operation',
            'changeSet',
            'tool',
            'toolInstance',
            'agentId',
            'agentSubtree',
            'provider',
            'router',
            'model',
            'executionSegment',
        ]);
    });
});

describe('formatTargetMode', () => {
    it('renders the effective mode as four octal digits without a prefix', () => {
        // The backend sends the numeric bit value: 0o644 is 420 in decimal.
        expect(formatTargetMode(420)).toEqual({ kind: 'octal', text: '0644' });
        expect(formatTargetMode(493)).toEqual({ kind: 'octal', text: '0755' });
        expect(formatTargetMode(384)).toEqual({ kind: 'octal', text: '0600' });
        expect(formatTargetMode(0)).toEqual({ kind: 'octal', text: '0000' });
    });

    it('drops privilege bits the engine never applies', () => {
        // 0o4755 is recorded with the setuid bit, but apply masks with 0o777.
        expect(formatTargetMode(0o4755)).toEqual({ kind: 'octal', text: '0755' });
        expect(formatTargetMode(0o2755)).toEqual({ kind: 'octal', text: '0755' });
        expect(formatTargetMode(0o1777)).toEqual({ kind: 'octal', text: '0777' });
    });

    it('keeps a legacy record distinct from any octal mode', () => {
        expect(formatTargetMode(null)).toEqual({ kind: 'legacy' });
    });

    it('never fabricates a mode when the value is missing or not a number', () => {
        // A payload without `targetMode` must not render as `0000`.
        expect(formatTargetMode(undefined)).toEqual({ kind: 'none' });
        expect(formatTargetMode(Number.NaN)).toEqual({ kind: 'none' });
        expect(formatTargetMode(Number.POSITIVE_INFINITY)).toEqual({ kind: 'none' });
        // A genuinely recorded zero is still a real mode.
        expect(formatTargetMode(0)).toEqual({ kind: 'octal', text: '0000' });
    });
});

describe('appliesTargetMode', () => {
    it('reports permission application only for real restore rows', () => {
        expect(appliesTargetMode('restore', false)).toBe(true);
        expect(appliesTargetMode('restore_anyway', false)).toBe(true);
    });

    it('excludes rows whose action never writes permission bits', () => {
        // Delete removes the file, keep-current leaves it untouched and an
        // idempotent restore is skipped by the engine.
        expect(appliesTargetMode('delete', false)).toBe(false);
        expect(appliesTargetMode('keep_current', false)).toBe(false);
        expect(appliesTargetMode('restore', true)).toBe(false);
        expect(appliesTargetMode('restore_anyway', true)).toBe(false);
    });
});

describe('formatLockAge', () => {
    it('formats sub-second, second and minute ages', () => {
        expect(formatLockAge(null)).toBe('—');
        expect(formatLockAge(-1)).toBe('—');
        expect(formatLockAge(250)).toBe('250ms');
        expect(formatLockAge(1500)).toBe('1.5s');
        expect(formatLockAge(125_000)).toBe('2m 5s');
    });
});

describe('lockLivenessHint', () => {
    it('stays quiet for a free or healthy lock', () => {
        expect(
            lockLivenessHint({ lockHeld: false, lockHolderLiveness: null, lockStale: false }),
        ).toBeNull();
        expect(
            lockLivenessHint({
                lockHeld: true,
                lockHolderLiveness: 'alive',
                lockStale: false,
            }),
        ).toBeNull();
        expect(
            lockLivenessHint({
                lockHeld: true,
                lockHolderLiveness: 'unknown',
                lockStale: false,
            }),
        ).toBeNull();
    });

    it('names a stale lock that will be taken over', () => {
        expect(
            lockLivenessHint({
                lockHeld: true,
                lockHolderLiveness: 'unknown',
                lockStale: true,
            }),
        ).toBe('recovery.lockStale');
    });

    it('says the owning process is gone when its liveness is dead', () => {
        expect(
            lockLivenessHint({
                lockHeld: true,
                lockHolderLiveness: 'dead',
                lockStale: true,
            }),
        ).toBe('recovery.lockStaleOwnerDead');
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

describe('recoveryPrefillFromSearch', () => {
    it('reads a project and scope handed over by another screen', () => {
        const prefill = recoveryPrefillFromSearch(
            new URLSearchParams('project=4&scope=session&value=12'),
        );

        expect(prefill.projectId).toBe(4);
        expect(prefill.scope).toEqual({ kind: 'session', value: '12' });
    });

    it('defaults to project scope without parameters', () => {
        const prefill = recoveryPrefillFromSearch(new URLSearchParams());

        expect(prefill.projectId).toBeNull();
        expect(prefill.scope).toEqual({ kind: 'project', value: '' });
    });

    it('ignores malformed identifiers, unknown kinds and stray values', () => {
        expect(
            recoveryPrefillFromSearch(new URLSearchParams('project=abc')).projectId,
        ).toBeNull();
        expect(
            recoveryPrefillFromSearch(new URLSearchParams('project=0')).projectId,
        ).toBeNull();
        expect(
            recoveryPrefillFromSearch(new URLSearchParams('scope=unknown&value=7')).scope,
        ).toEqual({ kind: 'project', value: '' });
        // Project scope never carries a value, even when the URL does.
        expect(
            recoveryPrefillFromSearch(new URLSearchParams('scope=project&value=7')).scope,
        ).toEqual({ kind: 'project', value: '' });
        expect(
            recoveryPrefillFromSearch(new URLSearchParams('scope=file')).scope,
        ).toEqual({ kind: 'file', value: '' });
    });
});

describe('reconcilePrefillWithRegistry', () => {
    it('keeps a hand-over whose project is registered', () => {
        const prefill = recoveryPrefillFromSearch(
            new URLSearchParams('project=4&scope=session&value=12'),
        );

        expect(reconcilePrefillWithRegistry(prefill, [2, 4])).toEqual({
            scope: { kind: 'session', value: '12' },
            droppedHandOver: false,
        });
    });

    it('drops the whole hand-over when the project is not registered', () => {
        const prefill = recoveryPrefillFromSearch(
            new URLSearchParams('project=99&scope=session&value=7'),
        );

        // The session scope must go with the project: the backend resolves a
        // session without a project, so keeping it would select a foreign one.
        expect(reconcilePrefillWithRegistry(prefill, [1, 2])).toEqual({
            scope: { kind: 'project', value: '' },
            droppedHandOver: true,
        });
    });

    it('passes a hand-over without a project through unchanged', () => {
        const prefill = recoveryPrefillFromSearch(new URLSearchParams('scope=file&value=src'));

        expect(reconcilePrefillWithRegistry(prefill, [1])).toEqual({
            scope: { kind: 'file', value: 'src' },
            droppedHandOver: false,
        });
    });

    it('reports nothing dropped for an empty registry and no hand-over', () => {
        const prefill = recoveryPrefillFromSearch(new URLSearchParams());

        expect(reconcilePrefillWithRegistry(prefill, [])).toEqual({
            scope: { kind: 'project', value: '' },
            droppedHandOver: false,
        });
    });
});

describe('hunk selection helpers', () => {
    function planFile(
        path: string,
        hunks: readonly { index: number; safe: boolean; selected: boolean }[],
    ) {
        return {
            path,
            action: 'restore' as const,
            isIdempotent: false,
            hasConflict: false,
            conflictReason: null,
            conflictOptions: [],
            diffPreview: '',
            currentHash: null,
            targetHash: null,
            expectedHash: null,
            targetExecutable: false,
            targetMode: null,
            merge: {
                expectedSnapshot: 'a',
                targetSnapshot: 'b',
                hunks: hunks.map((hunk) => ({
                    ...hunk,
                    header: `@@ -${hunk.index},1 +${hunk.index},1 @@`,
                    diff: '',
                    reason: hunk.safe ? null : 'ambiguous',
                })),
            },
        };
    }

    it('reads the safe hunks the plan selected', () => {
        const selection = hunkSelectionFromPlan({
            files: [
                planFile('src/a.rs', [
                    { index: 0, safe: true, selected: true },
                    { index: 1, safe: false, selected: false },
                    { index: 2, safe: true, selected: false },
                ]),
                planFile('src/b.rs', [{ index: 0, safe: false, selected: false }]),
            ],
        });
        expect(selection).toEqual({ 'src/a.rs': [0] });
        expect(toHunkSelections(selection)).toEqual([
            { path: 'src/a.rs', indices: [0] },
        ]);
    });

    it('treats a changed index set as a different selection', () => {
        expect(sameHunkSelection({ a: [0, 2] }, { a: [2, 0] })).toBe(true);
        expect(sameHunkSelection({ a: [0, 2] }, { a: [0] })).toBe(false);
        expect(sameHunkSelection({ a: [] }, {})).toBe(true);
    });

    it('sends the selection with both plan and apply requests', () => {
        const planRequest = buildPlanRequest('undo', { kind: 'project', value: '' }, {
            'src/a.rs': [1],
        });
        expect(planRequest.hunkSelections).toEqual([
            { path: 'src/a.rs', indices: [1] },
        ]);

        const applyRequest = buildApplyRequest(
            'undo',
            { kind: 'project', value: '' },
            { fingerprint: 'sha256:abc' },
            {},
            true,
            undefined,
            { 'src/a.rs': [1] },
        );
        expect(applyRequest.hunkSelections).toEqual([
            { path: 'src/a.rs', indices: [1] },
        ]);
    });

    it('blocks apply until a changed selection is previewed again', () => {
        expect(canApply(gate({ hunkSelectionDirty: true }))).toBe(false);
        expect(canApply(gate({ hunkSelectionDirty: false }))).toBe(true);
    });
});
