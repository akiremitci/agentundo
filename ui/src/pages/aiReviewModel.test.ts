/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: aiReviewModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Unit tests for the pure AI review screen helpers
 */

import { describe, expect, it } from 'vitest';

import type { AiReviewFindingDto, AiReviewHunkDto, AiReviewPreviewDto } from '../ipc/types';
import {
    canStart,
    categoryLabelKey,
    categoryOptions,
    countSeverities,
    DEFAULT_SCOPE,
    diffRows,
    EMPTY_FINDING_FILTERS,
    filterFindings,
    findingStatusLabelKey,
    hasActiveFilters,
    isScopeReady,
    isUrgentSeverity,
    multipleChangeSetScope,
    needsChargeAcceptance,
    recoveryRouteForFinding,
    reviewPrefillFromState,
    reviewProgressPercent,
    reviewStatusLabelKey,
    scopeOption,
    severityLabelKey,
    sortFindings,
    toScopeRequest,
} from './aiReviewModel';

function finding(overrides: Partial<AiReviewFindingDto> = {}): AiReviewFindingDto {
    return {
        id: 1,
        reviewId: 1,
        severity: 'medium',
        category: 'bugs',
        title: 'Title',
        description: 'Description',
        path: 'src/a.rs',
        lineStart: 3,
        lineEnd: 4,
        changeSetId: 7,
        hunkIndex: 0,
        evidence: null,
        explanation: null,
        suggestedFix: null,
        confidence: 0.5,
        referenceStatus: 'verified',
        status: 'open',
        reviewModel: 'model',
        createdAt: 1_000,
        ...overrides,
    };
}

function hunk(overrides: Partial<AiReviewHunkDto> = {}): AiReviewHunkDto {
    return {
        index: 0,
        oldStart: 10,
        newStart: 10,
        removed: ['old'],
        added: ['new'],
        contextBefore: ['before'],
        contextAfter: ['after'],
        ...overrides,
    };
}

function preview(overrides: Partial<AiReviewPreviewDto> = {}): AiReviewPreviewDto {
    return {
        projectId: 1,
        changeSetIds: [1],
        changeSetCount: 1,
        fileCount: 1,
        files: [],
        categories: ['general'],
        profileId: null,
        profileName: null,
        providerId: 1,
        providerLabel: 'Local',
        providerKind: 'ollama',
        providerIsLocal: true,
        model: 'model',
        modelVerifiedFree: true,
        requiresApproval: false,
        estimate: { inputTokens: 100, cost: null, currency: null, priceKnown: false },
        secrets: [],
        omitted: [],
        ...overrides,
    };
}

describe('review scope mapping', () => {
    it('drops the value of a valueless project scope', () => {
        expect(toScopeRequest({ ...DEFAULT_SCOPE, value: 'ignored' })).toEqual({
            kind: 'project',
        });
    });

    it('forwards a trimmed value for a valued scope', () => {
        expect(toScopeRequest({ kind: 'agent', value: '  codex  ' })).toEqual({
            kind: 'agent',
            value: 'codex',
        });
    });

    it('requires a value for a valued scope but not for the project', () => {
        expect(isScopeReady(DEFAULT_SCOPE)).toBe(true);
        expect(isScopeReady({ kind: 'agent', value: '   ' })).toBe(false);
        expect(isScopeReady({ kind: 'agent', value: 'codex' })).toBe(true);
    });

    it('deduplicates change sets of a multiple selection', () => {
        expect(multipleChangeSetScope([3, 3, 4])).toEqual({
            kind: 'multiple',
            selections: [
                { kind: 'change_set', value: '3' },
                { kind: 'change_set', value: '4' },
            ],
        });
        expect(multipleChangeSetScope([3])).toEqual({ kind: 'change_set', value: '3' });
    });

    it('falls back to the project option for an unknown kind', () => {
        expect(scopeOption('project').valueless).toBe(true);
    });
});

describe('route prefill', () => {
    it('reads a valid hand-over', () => {
        expect(
            reviewPrefillFromState({
                aiReview: {
                    projectId: 2,
                    scope: { kind: 'change_set', value: '9' },
                },
            }),
        ).toEqual({ projectId: 2, scope: { kind: 'change_set', value: '9', changeSetId: undefined } });
    });

    it('ignores a malformed hand-over', () => {
        expect(reviewPrefillFromState(null)).toBeNull();
        expect(reviewPrefillFromState({ aiReview: { projectId: 0 } })).toBeNull();
        expect(
            reviewPrefillFromState({ aiReview: { projectId: 1, scope: { kind: 'nope' } } }),
        ).toBeNull();
    });
});

describe('findings', () => {
    it('sorts by severity, then path and line', () => {
        const sorted = sortFindings([
            finding({ id: 1, severity: 'low', path: 'b.rs' }),
            finding({ id: 2, severity: 'critical', path: 'z.rs' }),
            finding({ id: 3, severity: 'critical', path: 'a.rs', lineStart: 9 }),
            finding({ id: 4, severity: 'critical', path: 'a.rs', lineStart: 2 }),
        ]);
        expect(sorted.map((entry) => entry.id)).toEqual([4, 3, 2, 1]);
    });

    it('counts every severity and keeps zero entries', () => {
        const counts = countSeverities([finding({ severity: 'high' }), finding({ severity: 'high' })]);
        expect(counts.high).toBe(2);
        expect(counts.critical).toBe(0);
    });

    it('filters by severity, status, category and text', () => {
        const rows = [
            finding({ id: 1, severity: 'high', status: 'open', category: 'security', title: 'Token leak' }),
            finding({ id: 2, severity: 'low', status: 'resolved', category: 'bugs', path: 'src/b.rs' }),
        ];
        expect(filterFindings(rows, { ...EMPTY_FINDING_FILTERS, severity: 'high' }).map((row) => row.id)).toEqual([1]);
        expect(filterFindings(rows, { ...EMPTY_FINDING_FILTERS, status: 'resolved' }).map((row) => row.id)).toEqual([2]);
        expect(filterFindings(rows, { ...EMPTY_FINDING_FILTERS, category: 'security' }).map((row) => row.id)).toEqual([1]);
        expect(filterFindings(rows, { ...EMPTY_FINDING_FILTERS, text: 'token' }).map((row) => row.id)).toEqual([1]);
        expect(filterFindings(rows, { ...EMPTY_FINDING_FILTERS, text: 'src/b' }).map((row) => row.id)).toEqual([2]);
    });

    it('reports whether any filter is active', () => {
        expect(hasActiveFilters(EMPTY_FINDING_FILTERS)).toBe(false);
        expect(hasActiveFilters({ ...EMPTY_FINDING_FILTERS, text: '  ' })).toBe(false);
        expect(hasActiveFilters({ ...EMPTY_FINDING_FILTERS, severity: 'high' })).toBe(true);
    });

    it('lists distinct categories for the filter', () => {
        expect(
            categoryOptions([
                finding({ category: 'security' }),
                finding({ category: 'bugs' }),
                finding({ category: 'security' }),
            ]),
        ).toEqual(['bugs', 'security']);
    });
});

describe('diff rows', () => {
    it('numbers old and new lines around a change', () => {
        const rows = diffRows([hunk()]);
        expect(rows.map((row) => [row.kind, row.oldLine, row.newLine])).toEqual([
            ['context', 10, 10],
            ['removed', 11, null],
            ['added', null, 11],
            ['context', 12, 12],
        ]);
    });
});

describe('consent and progress', () => {
    it('asks for a charge acceptance only for an unverified external model', () => {
        expect(needsChargeAcceptance(preview())).toBe(false);
        expect(
            needsChargeAcceptance(
                preview({ requiresApproval: true, providerIsLocal: false, modelVerifiedFree: false }),
            ),
        ).toBe(true);
        expect(
            needsChargeAcceptance(
                preview({ requiresApproval: false, providerIsLocal: false, modelVerifiedFree: true }),
            ),
        ).toBe(false);
    });

    it('requires the preview confirmation before starting', () => {
        const local = preview();
        expect(canStart(null, true, true)).toBe(false);
        expect(canStart(local, false, false)).toBe(false);
        expect(canStart(local, true, false)).toBe(true);
        const external = preview({ requiresApproval: true, modelVerifiedFree: false });
        expect(canStart(external, true, false)).toBe(false);
        expect(canStart(external, true, true)).toBe(true);
    });

    it('clamps the progress percentage', () => {
        expect(reviewProgressPercent(0, 4, false)).toBe(0);
        expect(reviewProgressPercent(2, 4, false)).toBe(50);
        expect(reviewProgressPercent(9, 4, false)).toBe(100);
        expect(reviewProgressPercent(0, 0, false)).toBe(0);
        expect(reviewProgressPercent(0, 4, true)).toBe(100);
    });
});

describe('labels and routes', () => {
    it('maps severities, statuses and references to dictionary keys', () => {
        expect(severityLabelKey('critical')).toBe('review.severity.critical');
        expect(findingStatusLabelKey('false_positive')).toBe('review.findingStatus.falsePositive');
        expect(reviewStatusLabelKey('interrupted')).toBe('review.runStatus.interrupted');
        expect(categoryLabelKey('error_handling')).toBe('review.categories.errorHandling');
        expect(isUrgentSeverity('high')).toBe(true);
        expect(isUrgentSeverity('medium')).toBe(false);
    });

    it('builds a recovery route only for a referenced change set', () => {
        expect(recoveryRouteForFinding(1, finding())).toBe(
            '/recovery?project=1&scope=changeSet&value=7',
        );
        expect(recoveryRouteForFinding(1, finding({ changeSetId: null }))).toBeNull();
    });
});
