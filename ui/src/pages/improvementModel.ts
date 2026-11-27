/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: improvementModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure code improvement screen helpers: categories, selections, labels
 */

import type {
    ImprovementApplySelectionDto,
    ImprovementProposalDto,
    ImprovementSessionDto,
} from '../ipc/improvement';
import type { TranslationKey } from '../i18n';

/** Improvement categories the backend accepts, in selector order. */
export const IMPROVEMENT_CATEGORIES: readonly string[] = [
    'bug_fix',
    'security',
    'performance',
    'refactoring',
    'quality',
    'maintainability',
    'architecture',
    'error_handling',
    'resource_management',
    'concurrency',
    'database_safety',
    'standards',
    'tests',
    'custom',
];

/** Categories selected when the screen opens. */
export const DEFAULT_IMPROVEMENT_CATEGORIES: readonly string[] = ['quality'];

/** Category labels used by the dictionary. */
const CATEGORY_KEYS: Readonly<Record<string, TranslationKey>> = {
    bug_fix: 'improvement.categories.bugFix',
    security: 'improvement.categories.security',
    performance: 'improvement.categories.performance',
    refactoring: 'improvement.categories.refactoring',
    quality: 'improvement.categories.quality',
    maintainability: 'improvement.categories.maintainability',
    architecture: 'improvement.categories.architecture',
    error_handling: 'improvement.categories.errorHandling',
    resource_management: 'improvement.categories.resourceManagement',
    concurrency: 'improvement.categories.concurrency',
    database_safety: 'improvement.categories.databaseSafety',
    standards: 'improvement.categories.standards',
    tests: 'improvement.categories.tests',
    custom: 'improvement.categories.custom',
};

/** Returns the dictionary key of an improvement category. */
export function improvementCategoryLabelKey(category: string): TranslationKey {
    return CATEGORY_KEYS[category] ?? 'improvement.categories.quality';
}

/** Returns the dictionary key of an improvement lifecycle status. */
export function improvementStatusLabelKey(status: string): TranslationKey {
    switch (status) {
        case 'completed':
            return 'improvement.sessionStatus.completed';
        case 'failed':
            return 'improvement.sessionStatus.failed';
        case 'cancelled':
            return 'improvement.sessionStatus.cancelled';
        case 'interrupted':
            return 'improvement.sessionStatus.interrupted';
        default:
            return 'improvement.sessionStatus.running';
    }
}

/** Returns the dictionary key of a proposal decision. */
export function proposalStatusLabelKey(status: string): TranslationKey {
    switch (status) {
        case 'accepted':
            return 'improvement.proposalStatus.accepted';
        case 'rejected':
            return 'improvement.proposalStatus.rejected';
        default:
            return 'improvement.proposalStatus.open';
    }
}

/** Returns the dictionary key of a risk level. */
export function riskLabelKey(risk: string): TranslationKey {
    switch (risk) {
        case 'high':
            return 'improvement.risk.high';
        case 'medium':
            return 'improvement.risk.medium';
        default:
            return 'improvement.risk.low';
    }
}

/** Returns the dictionary key of an application status. */
export function applicationStatusLabelKey(status: string): TranslationKey {
    switch (status) {
        case 'applied':
            return 'improvement.applicationStatus.applied';
        case 'conflict':
            return 'improvement.applicationStatus.conflict';
        case 'rolled_back':
            return 'improvement.applicationStatus.rolledBack';
        case 'interrupted':
            return 'improvement.applicationStatus.interrupted';
        case 'applying':
            return 'improvement.applicationStatus.applying';
        default:
            return 'improvement.applicationStatus.failed';
    }
}

/** Whether a proposal can be selected for application. */
export function isApplicable(proposal: ImprovementProposalDto): boolean {
    return proposal.status !== 'rejected' && proposal.validationStatus === 'valid';
}

/** Counts the hunks the user selected for one proposal. */
export function selectedHunkCount(
    selected: Readonly<Record<number, readonly number[]>>,
    proposal: ImprovementProposalDto,
): number {
    return selected[proposal.id]?.length ?? proposal.hunks.length;
}

/** Builds the apply selection; an untrimmed proposal applies every hunk. */
export function toApplySelections(
    proposals: readonly ImprovementProposalDto[],
    selected: Readonly<Record<number, readonly number[]>>,
): ImprovementApplySelectionDto[] {
    return proposals
        .filter((proposal) => isApplicable(proposal))
        .map((proposal) => {
            const hunks = selected[proposal.id];
            return {
                proposalId: proposal.id,
                hunks: hunks !== undefined && hunks.length < proposal.hunks.length ? hunks : [],
            };
        });
}

/** Progress percentage of a running improvement. */
export function improvementProgressPercent(
    batchIndex: number,
    batchTotal: number,
): number {
    if (batchTotal <= 0) {
        return 0;
    }
    const completed = Math.min(batchTotal, Math.max(0, batchIndex + 1));
    return Math.round((completed / batchTotal) * 100);
}

/** Merges an event into the running state shown by the screen. */
export function mergeImprovementEvent(
    current: { sessionId: number; status: string; batchIndex: number; batchTotal: number; proposals: number; message: string | null } | null,
    event: { sessionId: number; status: string; batchIndex: number; batchTotal: number; proposals: number; message: string | null },
): { sessionId: number; status: string; batchIndex: number; batchTotal: number; proposals: number; message: string | null } {
    if (current !== null && current.sessionId !== event.sessionId) {
        return current;
    }
    return {
        sessionId: event.sessionId,
        status: event.status,
        batchIndex: event.batchIndex,
        batchTotal: event.batchTotal,
        proposals: event.proposals,
        message: event.message,
    };
}

/** Whether a session reached a terminal lifecycle state. */
export function isTerminalStatus(status: ImprovementSessionDto['status']): boolean {
    return (
        status === 'completed' ||
        status === 'failed' ||
        status === 'cancelled' ||
        status === 'interrupted'
    );
}

/** Splits a unified-style diff into display rows. */
export interface ImprovementDiffRow {
    readonly kind: 'add' | 'remove' | 'context' | 'meta';
    readonly text: string;
}

/** Converts the stored diff text into rows the screen can colour. */
export function improvementDiffRows(diffText: string): ImprovementDiffRow[] {
    return diffText
        .split('\n')
        .filter((line) => line !== '')
        .map((line) => {
            if (line.startsWith('+++') || line.startsWith('---') || line.startsWith('@@')) {
                return { kind: 'meta', text: line };
            }
            if (line.startsWith('+')) {
                return { kind: 'add', text: line };
            }
            if (line.startsWith('-')) {
                return { kind: 'remove', text: line };
            }
            return { kind: 'context', text: line };
        });
}
