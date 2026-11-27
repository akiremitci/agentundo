/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: improvementModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Unit tests for the code improvement screen helpers
 */

import { describe, expect, it } from 'vitest';

import type { ImprovementProposalDto } from '../ipc/improvement';
import {
    applicationStatusLabelKey,
    DEFAULT_IMPROVEMENT_CATEGORIES,
    IMPROVEMENT_CATEGORIES,
    improvementCategoryLabelKey,
    improvementDiffRows,
    improvementProgressPercent,
    improvementStatusLabelKey,
    isApplicable,
    isTerminalStatus,
    mergeImprovementEvent,
    proposalStatusLabelKey,
    riskLabelKey,
    toApplySelections,
} from './improvementModel';

function proposal(overrides: Partial<ImprovementProposalDto> = {}): ImprovementProposalDto {
    return {
        id: 1,
        sessionId: 2,
        category: 'quality',
        title: 'Title',
        explanation: 'Explanation',
        expectedImprovement: null,
        riskLevel: 'low',
        path: 'src/a.rs',
        baseHash: 'base',
        proposedHash: 'target',
        diffText: '',
        hunks: [
            { removed: ['a'], added: ['b'], contextBefore: [], contextAfter: [] },
            { removed: ['c'], added: ['d'], contextBefore: [], contextAfter: [] },
        ],
        validationStatus: 'valid',
        validationError: null,
        reviewModel: 'model',
        createdAt: 1,
        status: 'open',
        findingIds: [],
        ...overrides,
    };
}

describe('improvementModel', () => {
    it('lists every backend category with a label', () => {
        expect(IMPROVEMENT_CATEGORIES).toHaveLength(14);
        for (const category of IMPROVEMENT_CATEGORIES) {
            expect(improvementCategoryLabelKey(category)).toMatch(/^improvement\.categories\./);
        }
        expect(DEFAULT_IMPROVEMENT_CATEGORIES).toContain('quality');
    });

    it('maps lifecycle, decision, risk and application labels', () => {
        expect(improvementStatusLabelKey('interrupted')).toBe(
            'improvement.sessionStatus.interrupted',
        );
        expect(proposalStatusLabelKey('rejected')).toBe('improvement.proposalStatus.rejected');
        expect(riskLabelKey('high')).toBe('improvement.risk.high');
        expect(applicationStatusLabelKey('rolled_back')).toBe(
            'improvement.applicationStatus.rolledBack',
        );
    });

    it('only treats a validated, non rejected proposal as applicable', () => {
        expect(isApplicable(proposal())).toBe(true);
        expect(isApplicable(proposal({ status: 'rejected' }))).toBe(false);
        expect(isApplicable(proposal({ validationStatus: 'unsupported' }))).toBe(false);
    });

    it('sends an empty hunk list when every hunk is selected', () => {
        const item = proposal();
        expect(toApplySelections([item], {})).toEqual([{ proposalId: 1, hunks: [] }]);
        expect(toApplySelections([item], { 1: [0, 1] })).toEqual([
            { proposalId: 1, hunks: [] },
        ]);
    });

    it('sends the exact hunk indices when the selection is narrowed', () => {
        const item = proposal();
        expect(toApplySelections([item], { 1: [1] })).toEqual([
            { proposalId: 1, hunks: [1] },
        ]);
    });

    it('computes progress with a safe zero denominator', () => {
        expect(improvementProgressPercent(0, 0)).toBe(0);
        expect(improvementProgressPercent(0, 4)).toBe(25);
        expect(improvementProgressPercent(3, 4)).toBe(100);
        expect(improvementProgressPercent(9, 4)).toBe(100);
    });

    it('ignores an event of another session', () => {
        const current = {
            sessionId: 1,
            status: 'running',
            batchIndex: 0,
            batchTotal: 2,
            proposals: 0,
            message: null,
        };
        const event = { ...current, sessionId: 2, status: 'failed' };
        expect(mergeImprovementEvent(current, event)).toBe(current);
        expect(mergeImprovementEvent(null, event).sessionId).toBe(2);
    });

    it('classifies terminal states', () => {
        expect(isTerminalStatus('completed')).toBe(true);
        expect(isTerminalStatus('interrupted')).toBe(true);
        expect(isTerminalStatus('running')).toBe(false);
    });

    it('colours diff rows without losing meta lines', () => {
        const rows = improvementDiffRows('--- a\n+++ b\n@@ hunk\n-old\n+new\n same\n');
        expect(rows.map((row) => row.kind)).toEqual([
            'meta',
            'meta',
            'meta',
            'remove',
            'add',
            'context',
        ]);
    });
});
