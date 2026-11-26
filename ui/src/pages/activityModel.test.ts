/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: activityModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Tests for the pure activity history helpers
 */

import { describe, expect, it } from 'vitest';

import type { ActivityEntryDto } from '../ipc/types';
import {
    activityCounts,
    activitySideDisplay,
    activityTracking,
    EMPTY_ACTIVITY_FILTERS,
    hasActiveFilters,
    loadedRange,
    recoveryRouteFor,
    toActivityRequest,
} from './activityModel';

function entry(overrides: Partial<ActivityEntryDto> = {}): ActivityEntryDto {
    return {
        changeSetId: 10,
        projectId: 1,
        sessionId: 7,
        operationId: 8,
        agentName: 'codex',
        createdAt: '2026-01-02T00:00:00.000Z',
        fileCount: 3,
        createdCount: 1,
        modifiedCount: 2,
        deletedCount: 0,
        ...overrides,
    };
}

describe('toActivityRequest', () => {
    it('sends no filter for blanks and trims real values', () => {
        const request = toActivityRequest(
            {
                projectId: 3,
                agent: '  codex  ',
                provider: ' openai ',
                model: ' gpt-5 ',
                taskRef: '  ',
                filePath: '   ',
            },
            10,
            50,
        );

        expect(request).toEqual({
            projectId: 3,
            agent: 'codex',
            provider: 'openai',
            model: 'gpt-5',
            taskRef: null,
            filePath: null,
            offset: 10,
            limit: 50,
        });
    });

    it('never sends a negative or fractional offset', () => {
        expect(toActivityRequest(EMPTY_ACTIVITY_FILTERS, -5).offset).toBe(0);
        expect(toActivityRequest(EMPTY_ACTIVITY_FILTERS, 2.7).offset).toBe(2);
    });
});

describe('hasActiveFilters', () => {
    it('is quiet for blanks but reports every real filter', () => {
        expect(hasActiveFilters(EMPTY_ACTIVITY_FILTERS)).toBe(false);
        expect(
            hasActiveFilters({
                ...EMPTY_ACTIVITY_FILTERS,
                agent: '  ',
                filePath: '',
                provider: '   ',
                model: '',
                taskRef: ' ',
            }),
        ).toBe(false);
        expect(hasActiveFilters({ ...EMPTY_ACTIVITY_FILTERS, projectId: 2 })).toBe(true);
        expect(hasActiveFilters({ ...EMPTY_ACTIVITY_FILTERS, agent: 'codex' })).toBe(true);
        expect(hasActiveFilters({ ...EMPTY_ACTIVITY_FILTERS, provider: 'openai' })).toBe(true);
        expect(hasActiveFilters({ ...EMPTY_ACTIVITY_FILTERS, model: 'gpt-5' })).toBe(true);
        expect(hasActiveFilters({ ...EMPTY_ACTIVITY_FILTERS, taskRef: 'AG-1' })).toBe(true);
        expect(hasActiveFilters({ ...EMPTY_ACTIVITY_FILTERS, filePath: 'src' })).toBe(true);
    });
});

describe('activityTracking', () => {
    it('reports only the values that were recorded', () => {
        expect(activityTracking(entry())).toEqual([]);
        expect(
            activityTracking(entry({ provider: 'openai', model: null, taskRef: 'AG-1' })),
        ).toEqual([
            { key: 'provider', labelKey: 'activity.columns.provider', value: 'openai' },
            { key: 'taskRef', labelKey: 'activity.columns.taskRef', value: 'AG-1' },
        ]);
    });

    it('trims recorded values and drops blanks', () => {
        expect(
            activityTracking(entry({ provider: '  ', model: ' gpt-5 ', taskRef: undefined })),
        ).toEqual([{ key: 'model', labelKey: 'activity.columns.model', value: 'gpt-5' }]);
    });
});

describe('activityCounts', () => {
    it('keeps only the kinds that changed something', () => {
        const counts = activityCounts(entry());

        expect(counts).toEqual([
            { kind: 'created', sign: '+', labelKey: 'activity.kindCreated', count: 1 },
            { kind: 'modified', sign: '~', labelKey: 'activity.kindModified', count: 2 },
        ]);
    });

    it('returns no parts for a change set without files', () => {
        expect(
            activityCounts(
                entry({ fileCount: 0, createdCount: 0, modifiedCount: 0, deletedCount: 0 }),
            ),
        ).toEqual([]);
    });
});

describe('loadedRange', () => {
    it('reports the loaded window of the incremental list', () => {
        expect(loadedRange(0)).toBeNull();
        expect(loadedRange(50)).toEqual({ from: 1, to: 50 });
        expect(loadedRange(51)).toEqual({ from: 1, to: 51 });
    });
});

describe('activitySideDisplay', () => {
    it('distinguishes an absent side from legacy permission bits', () => {
        expect(activitySideDisplay(null, null)).toEqual({ kind: 'absent' });
        expect(activitySideDisplay(null, 12)).toEqual({ kind: 'legacy' });
        expect(activitySideDisplay(420, 12)).toEqual({ kind: 'octal', text: '0644' });
    });
});

describe('recoveryRouteFor', () => {
    it('carries the project and change set scope of the entry', () => {
        expect(recoveryRouteFor(entry())).toBe('/recovery?project=1&scope=change_set&value=10');
    });

    it('falls back to the session when the entry has no change set id', () => {
        expect(recoveryRouteFor(entry({ changeSetId: 0 }))).toBe(
            '/recovery?project=1&scope=session&value=7',
        );
    });
});
