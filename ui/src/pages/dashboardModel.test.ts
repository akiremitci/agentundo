/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: dashboardModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Unit tests for the pure dashboard helpers
 */

import { describe, expect, it } from 'vitest';

import type { ProjectSummary, RecoveryStatusDto } from '../ipc/types';
import {
    DASHBOARD_ACTIVITY_LIMIT,
    DASHBOARD_HISTORY_LIMIT,
    DASHBOARD_PREVIEW_LIMIT,
    dashboardActivityRequest,
    pickDashboardProject,
    previewRows,
    recoveryRouteForProject,
    recoveryStatusCounts,
} from './dashboardModel';

const PROJECT: ProjectSummary = {
    id: 1,
    name: 'demo',
    root: '/work/demo',
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
};

const SECOND_PROJECT: ProjectSummary = {
    id: 2,
    name: 'second',
    root: '/work/second',
    createdAt: '2026-02-01T00:00:00.000Z',
    updatedAt: '2026-02-01T00:00:00.000Z',
};

/** Journal summary with every counter at zero unless a test says otherwise. */
function status(overrides: Partial<RecoveryStatusDto> = {}): RecoveryStatusDto {
    return {
        projectId: PROJECT.id,
        planned: 0,
        applying: 0,
        applied: 0,
        failed: 0,
        rolledBack: 0,
        total: 0,
        latest: null,
        lockHeld: false,
        lockHolderPid: null,
        lockHolderAgeMs: null,
        lockHolderOwnsProcess: null,
        lockHolderLiveness: null,
        lockStale: false,
        latestChangeSetId: null,
        ...overrides,
    };
}

describe('dashboardModel', () => {
    it('requests one cross-project activity page of the documented size', () => {
        expect(dashboardActivityRequest()).toEqual({
            projectId: null,
            agent: null,
            filePath: null,
            offset: 0,
            limit: 50,
        });
        expect(DASHBOARD_ACTIVITY_LIMIT).toBe(50);
        expect(DASHBOARD_HISTORY_LIMIT).toBe(50);
    });

    it('keeps the selected project while it is still registered', () => {
        expect(pickDashboardProject([PROJECT, SECOND_PROJECT], SECOND_PROJECT.id)).toBe(
            SECOND_PROJECT.id,
        );
    });

    it('falls back to the first project when the selection is gone', () => {
        expect(pickDashboardProject([PROJECT, SECOND_PROJECT], 99)).toBe(PROJECT.id);
        expect(pickDashboardProject([PROJECT, SECOND_PROJECT], null)).toBe(PROJECT.id);
        expect(pickDashboardProject([], SECOND_PROJECT.id)).toBeNull();
    });

    it('shows only the newest rows of a list that is already newest first', () => {
        const rows = Array.from({ length: 9 }, (_, index) => index + 1);

        expect(previewRows(rows)).toEqual([1, 2, 3, 4, 5]);
        expect(previewRows(rows, 2)).toEqual([1, 2]);
        expect(previewRows(rows, 20)).toEqual(rows);
        expect(previewRows(rows, 0)).toEqual([]);
        expect(previewRows(rows, -1)).toEqual([]);
        expect(DASHBOARD_PREVIEW_LIMIT).toBe(5);
    });

    it('opens the recovery screen with the project context only', () => {
        const route = recoveryRouteForProject(2);
        const params = new URLSearchParams(route.slice(route.indexOf('?')));

        expect(route.startsWith('/recovery?')).toBe(true);
        expect(params.get('project')).toBe('2');
        // No scope is handed over: the user still previews a plan there.
        expect(params.get('scope')).toBeNull();
        expect(params.get('value')).toBeNull();
    });

    it('copies the journal counters verbatim in a stable order', () => {
        const counts = recoveryStatusCounts(
            status({ planned: 1, applying: 2, applied: 3, failed: 4, rolledBack: 5, total: 15 }),
        );

        expect(counts.map((count) => count.labelKey)).toEqual([
            'recovery.statusPlanned',
            'recovery.statusApplying',
            'recovery.statusApplied',
            'recovery.statusFailed',
            'recovery.statusRolledBack',
            'recovery.statusTotal',
        ]);
        expect(counts.map((count) => count.value)).toEqual([1, 2, 3, 4, 5, 15]);
    });
});
