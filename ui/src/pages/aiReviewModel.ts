/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: aiReviewModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure AI review screen helpers: scope mapping, filters, diff rows, routes
 */

import type {
    AiReviewFindingDto,
    AiReviewHunkDto,
    AiReviewPreviewDto,
    AiReviewScopeDto,
    AiReviewScopeKind,
    AiReviewSummaryDto,
} from '../ipc/types';
import type { TranslationKey } from '../i18n';

/** Review categories the backend accepts, in selector order. */
export const REVIEW_CATEGORIES: readonly string[] = [
    'general',
    'security',
    'bugs',
    'performance',
    'architecture',
    'quality',
    'maintainability',
    'error_handling',
    'resource_management',
    'concurrency',
    'database_transactions',
    'standards',
    'tests',
];

/** Category labels used by the dictionary. */
const CATEGORY_KEYS: Readonly<Record<string, TranslationKey>> = {
    general: 'review.categories.general',
    security: 'review.categories.security',
    bugs: 'review.categories.bugs',
    performance: 'review.categories.performance',
    architecture: 'review.categories.architecture',
    quality: 'review.categories.quality',
    maintainability: 'review.categories.maintainability',
    error_handling: 'review.categories.errorHandling',
    resource_management: 'review.categories.resourceManagement',
    concurrency: 'review.categories.concurrency',
    database_transactions: 'review.categories.databaseTransactions',
    standards: 'review.categories.standards',
    tests: 'review.categories.tests',
};

/** Returns the dictionary key of a review category. */
export function categoryLabelKey(category: string): TranslationKey {
    return CATEGORY_KEYS[category] ?? 'review.categories.general';
}

/** Finding severities, most severe first. */
export const SEVERITY_ORDER: readonly AiReviewFindingDto['severity'][] = [
    'critical',
    'high',
    'medium',
    'low',
    'info',
];

/** Finding statuses shown by the status filter. */
export const FINDING_STATUSES: readonly AiReviewFindingDto['status'][] = [
    'open',
    'acknowledged',
    'resolved',
    'dismissed',
    'false_positive',
];

/** Returns the dictionary key of a finding severity. */
export function severityLabelKey(severity: string): TranslationKey {
    switch (severity) {
        case 'critical':
            return 'review.severity.critical';
        case 'high':
            return 'review.severity.high';
        case 'medium':
            return 'review.severity.medium';
        case 'low':
            return 'review.severity.low';
        default:
            return 'review.severity.info';
    }
}

/** Returns the dictionary key of a finding status. */
export function findingStatusLabelKey(status: string): TranslationKey {
    switch (status) {
        case 'acknowledged':
            return 'review.findingStatus.acknowledged';
        case 'resolved':
            return 'review.findingStatus.resolved';
        case 'dismissed':
            return 'review.findingStatus.dismissed';
        case 'false_positive':
            return 'review.findingStatus.falsePositive';
        default:
            return 'review.findingStatus.open';
    }
}

/** Returns the dictionary key of a review lifecycle status. */
export function reviewStatusLabelKey(status: string): TranslationKey {
    switch (status) {
        case 'completed':
            return 'review.runStatus.completed';
        case 'failed':
            return 'review.runStatus.failed';
        case 'cancelled':
            return 'review.runStatus.cancelled';
        case 'interrupted':
            return 'review.runStatus.interrupted';
        default:
            return 'review.runStatus.running';
    }
}

/** Returns the dictionary key of a reference validation status. */
export function referenceLabelKey(status: string): TranslationKey {
    switch (status) {
        case 'unverified_file':
            return 'review.referenceStatus.unverifiedFile';
        case 'unverified_range':
            return 'review.referenceStatus.unverifiedRange';
        default:
            return 'review.referenceStatus.verified';
    }
}

/** Whether a severity must stand out visually. */
export function isUrgentSeverity(severity: string): boolean {
    return severity === 'critical' || severity === 'high';
}

/** Sorts findings by severity, then path and line. */
export function sortFindings(
    findings: readonly AiReviewFindingDto[],
): AiReviewFindingDto[] {
    return [...findings].sort((left, right) => {
        const severity =
            SEVERITY_ORDER.indexOf(left.severity) - SEVERITY_ORDER.indexOf(right.severity);
        if (severity !== 0) {
            return severity;
        }
        const path = (left.path ?? '').localeCompare(right.path ?? '');
        if (path !== 0) {
            return path;
        }
        return (left.lineStart ?? 0) - (right.lineStart ?? 0);
    });
}

/** Counts findings per severity, always including every known severity. */
export function countSeverities(
    findings: readonly AiReviewFindingDto[],
): Record<AiReviewFindingDto['severity'], number> {
    const counts: Record<AiReviewFindingDto['severity'], number> = {
        critical: 0,
        high: 0,
        medium: 0,
        low: 0,
        info: 0,
    };
    for (const finding of findings) {
        counts[finding.severity] += 1;
    }
    return counts;
}

/** Filters applied by the findings list. */
export interface FindingFilters {
    /** Severity, or `all`. */
    readonly severity: AiReviewFindingDto['severity'] | 'all';
    /** Status, or `all`. */
    readonly status: AiReviewFindingDto['status'] | 'all';
    /** Category, or `all`. */
    readonly category: string | 'all';
    /** Case-insensitive text over title, path and description. */
    readonly text: string;
}

/** Neutral filter state. */
export const EMPTY_FINDING_FILTERS: FindingFilters = {
    severity: 'all',
    status: 'all',
    category: 'all',
    text: '',
};

/** Applies the finding filters without changing the input order. */
export function filterFindings(
    findings: readonly AiReviewFindingDto[],
    filters: FindingFilters,
): AiReviewFindingDto[] {
    const text = filters.text.trim().toLowerCase();
    return findings.filter((finding) => {
        if (filters.severity !== 'all' && finding.severity !== filters.severity) {
            return false;
        }
        if (filters.status !== 'all' && finding.status !== filters.status) {
            return false;
        }
        if (filters.category !== 'all' && finding.category !== filters.category) {
            return false;
        }
        if (text === '') {
            return true;
        }
        return [finding.title, finding.description, finding.path ?? '']
            .join('\n')
            .toLowerCase()
            .includes(text);
    });
}

/** Returns whether any filter is active. */
export function hasActiveFilters(filters: FindingFilters): boolean {
    return (
        filters.severity !== 'all' ||
        filters.status !== 'all' ||
        filters.category !== 'all' ||
        filters.text.trim() !== ''
    );
}

/** One scope kind offered by the selector. */
export interface ScopeKindOption {
    /** Backend tag. */
    readonly kind: AiReviewScopeKind;
    /** Dictionary key of the label. */
    readonly labelKey: TranslationKey;
    /** Dictionary key of the value placeholder. */
    readonly placeholderKey: TranslationKey;
    /** Whether the kind takes no value at all. */
    readonly valueless: boolean;
}

/** Scope kinds the review screen offers, in selector order. */
export const REVIEW_SCOPE_KINDS: readonly ScopeKindOption[] = [
    { kind: 'project', labelKey: 'review.scope.project', placeholderKey: 'review.scope.projectHint', valueless: true },
    { kind: 'agent', labelKey: 'review.scope.agent', placeholderKey: 'review.scope.agentHint', valueless: false },
    { kind: 'session', labelKey: 'review.scope.session', placeholderKey: 'review.scope.idHint', valueless: false },
    { kind: 'session_tree', labelKey: 'review.scope.sessionTree', placeholderKey: 'review.scope.idHint', valueless: false },
    { kind: 'task', labelKey: 'review.scope.task', placeholderKey: 'review.scope.taskHint', valueless: false },
    { kind: 'operation', labelKey: 'review.scope.operation', placeholderKey: 'review.scope.idHint', valueless: false },
    { kind: 'change_set', labelKey: 'review.scope.changeSet', placeholderKey: 'review.scope.idHint', valueless: false },
    { kind: 'file', labelKey: 'review.scope.file', placeholderKey: 'review.scope.fileHint', valueless: false },
    { kind: 'tool', labelKey: 'review.scope.tool', placeholderKey: 'review.scope.toolHint', valueless: false },
    { kind: 'tool_instance', labelKey: 'review.scope.toolInstance', placeholderKey: 'review.scope.idHint', valueless: false },
    { kind: 'agent_subtree', labelKey: 'review.scope.agentSubtree', placeholderKey: 'review.scope.idHint', valueless: false },
    { kind: 'provider', labelKey: 'review.scope.provider', placeholderKey: 'review.scope.providerHint', valueless: false },
    { kind: 'router', labelKey: 'review.scope.router', placeholderKey: 'review.scope.routerHint', valueless: false },
    { kind: 'model', labelKey: 'review.scope.model', placeholderKey: 'review.scope.modelHint', valueless: false },
    { kind: 'execution_segment', labelKey: 'review.scope.segment', placeholderKey: 'review.scope.idHint', valueless: false },
];

/** Returns the option of a scope kind. */
export function scopeOption(kind: AiReviewScopeKind): ScopeKindOption {
    return REVIEW_SCOPE_KINDS.find((option) => option.kind === kind) ?? (REVIEW_SCOPE_KINDS[0] as ScopeKindOption);
}

/** Scope as the screen holds it. */
export interface ReviewScopeSelection {
    /** Backend tag. */
    readonly kind: AiReviewScopeKind;
    /** Text value of the scope. */
    readonly value: string;
    /** Change set of a hunk or file change selection. */
    readonly changeSetId?: number;
    /** Selected hunk indices. */
    readonly hunks?: readonly number[];
}

/** Neutral scope, matching the project default. */
export const DEFAULT_SCOPE: ReviewScopeSelection = { kind: 'project', value: '' };

/**
 * Maps the screen selection to the wire scope.
 *
 * A valueless kind drops the value so the backend never validates a stray
 * string; every other kind forwards the trimmed text.
 */
export function toScopeRequest(selection: ReviewScopeSelection): AiReviewScopeDto {
    const option = scopeOption(selection.kind);
    const request: AiReviewScopeDto = { kind: selection.kind };
    if (!option.valueless) {
        request.value = selection.value.trim();
    }
    if (selection.changeSetId !== undefined) {
        request.changeSetId = selection.changeSetId;
        request.value = selection.value.trim();
    }
    if (selection.hunks !== undefined && selection.hunks.length > 0) {
        request.hunks = [...selection.hunks];
    }
    return request;
}

/** Whether the scope has what the backend needs to resolve it. */
export function isScopeReady(selection: ReviewScopeSelection): boolean {
    const option = scopeOption(selection.kind);
    if (option.valueless) {
        return true;
    }
    if (selection.changeSetId !== undefined) {
        return selection.value.trim() !== '';
    }
    return selection.value.trim() !== '';
}

/** Route target that opens the review screen with a pre-filled scope. */
export interface ReviewRouteTarget {
    /** Always the review route. */
    readonly pathname: '/review';
    /** Navigation state read by the review screen. */
    readonly state: {
        readonly aiReview: {
            readonly projectId: number;
            readonly scope: ReviewScopeSelection;
        };
    };
}

/** Builds a review route target for another screen to link to. */
export function reviewTarget(
    projectId: number,
    scope: ReviewScopeSelection,
): ReviewRouteTarget {
    return { pathname: '/review', state: { aiReview: { projectId, scope } } };
}

/** Review target for one recorded change set. */
export function reviewTargetForChangeSet(
    projectId: number,
    changeSetId: number,
): ReviewRouteTarget {
    return reviewTarget(projectId, { kind: 'change_set', value: String(changeSetId) });
}

/** Review target for every change set of an agent subtree. */
export function reviewTargetForAgent(
    projectId: number,
    agentId: number,
): ReviewRouteTarget {
    return reviewTarget(projectId, {
        kind: 'agent_subtree',
        value: String(agentId),
    });
}

/** Review prefill carried by the route state of another screen. */
export interface ReviewPrefill {
    /** Project to select. */
    readonly projectId: number;
    /** Scope to prefill. */
    readonly scope: ReviewScopeSelection;
}

/**
 * Reads the hand-over another screen may pass in the route state.
 *
 * Anything malformed is ignored instead of failing: navigation state is a
 * convenience, never a reason to block the screen.
 */
export function reviewPrefillFromState(state: unknown): ReviewPrefill | null {
    if (typeof state !== 'object' || state === null) {
        return null;
    }
    const record = state as Record<string, unknown>;
    const review = record.aiReview;
    if (typeof review !== 'object' || review === null) {
        return null;
    }
    const prefill = review as Record<string, unknown>;
    const projectId = prefill.projectId;
    if (typeof projectId !== 'number' || !Number.isSafeInteger(projectId) || projectId <= 0) {
        return null;
    }
    const scope = prefill.scope;
    if (typeof scope !== 'object' || scope === null) {
        return null;
    }
    const scopeRecord = scope as Record<string, unknown>;
    const kind = scopeRecord.kind;
    if (typeof kind !== 'string' || !REVIEW_SCOPE_KINDS.some((entry) => entry.kind === kind)) {
        return null;
    }
    const value = typeof scopeRecord.value === 'string' ? scopeRecord.value : '';
    const changeSetId =
        typeof scopeRecord.changeSetId === 'number' && Number.isSafeInteger(scopeRecord.changeSetId)
            ? scopeRecord.changeSetId
            : undefined;
    return {
        projectId,
        scope: { kind: kind as AiReviewScopeKind, value, changeSetId },
    };
}

/** Scope that selects every change set of a project. */
export function projectScope(): AiReviewScopeDto {
    return { kind: 'project' };
}

/** Scope of one change set. */
export function changeSetScope(changeSetId: number): AiReviewScopeDto {
    return { kind: 'change_set', value: String(changeSetId) };
}

/** Scope selecting several change sets exactly once. */
export function multipleChangeSetScope(changeSetIds: readonly number[]): AiReviewScopeDto {
    const unique = [...new Set(changeSetIds)];
    if (unique.length === 1) {
        return changeSetScope(unique[0] as number);
    }
    return {
        kind: 'multiple',
        selections: unique.map(changeSetScope),
    };
}

/** One rendered row of the diff panel. */
export interface DiffRow {
    /** Stable key inside the file. */
    readonly key: string;
    /** `context`, `added` or `removed`. */
    readonly kind: 'context' | 'added' | 'removed';
    /** Old file line number, when the row exists there. */
    readonly oldLine: number | null;
    /** New file line number, when the row exists there. */
    readonly newLine: number | null;
    /** Line content. */
    readonly text: string;
    /** Hunk index the row belongs to. */
    readonly hunkIndex: number;
}

/** Flattens review hunks into rows with old and new line numbers. */
export function diffRows(hunks: readonly AiReviewHunkDto[]): DiffRow[] {
    const rows: DiffRow[] = [];
    for (const hunk of hunks) {
        let oldLine = hunk.oldStart;
        let newLine = hunk.newStart;
        for (const text of hunk.contextBefore) {
            rows.push({
                key: `${hunk.index}:b:${rows.length}`,
                kind: 'context',
                oldLine,
                newLine,
                text,
                hunkIndex: hunk.index,
            });
            oldLine += 1;
            newLine += 1;
        }
        for (const text of hunk.removed) {
            rows.push({
                key: `${hunk.index}:r:${rows.length}`,
                kind: 'removed',
                oldLine,
                newLine: null,
                text,
                hunkIndex: hunk.index,
            });
            oldLine += 1;
        }
        for (const text of hunk.added) {
            rows.push({
                key: `${hunk.index}:a:${rows.length}`,
                kind: 'added',
                oldLine: null,
                newLine,
                text,
                hunkIndex: hunk.index,
            });
            newLine += 1;
        }
        for (const text of hunk.contextAfter) {
            rows.push({
                key: `${hunk.index}:c:${rows.length}`,
                kind: 'context',
                oldLine,
                newLine,
                text,
                hunkIndex: hunk.index,
            });
            oldLine += 1;
            newLine += 1;
        }
    }
    return rows;
}

/** Identifies a reviewed file inside a review. */
export function reviewFileKey(changeSetId: number, path: string): string {
    return `${changeSetId}:${path}`;
}

/** Distinct categories present in a finding list, sorted for the filter. */
export function categoryOptions(findings: readonly AiReviewFindingDto[]): string[] {
    return [...new Set(findings.map((finding) => finding.category))].sort();
}

/** Returns whether a finding points at a specific file. */
export function findingTargetsFile(
    finding: AiReviewFindingDto,
    changeSetId: number,
    path: string,
): boolean {
    return finding.changeSetId === changeSetId && finding.path === path;
}

/** Returns whether a finding points at a specific hunk. */
export function findingTargetsHunk(
    finding: AiReviewFindingDto,
    changeSetId: number,
    hunkIndex: number,
): boolean {
    return (
        finding.changeSetId === changeSetId &&
        finding.hunkIndex !== null &&
        finding.hunkIndex === hunkIndex
    );
}

/** Progress of a review in percent, clamped to `0..100`. */
export function reviewProgressPercent(
    batchIndex: number,
    batchTotal: number,
    finished: boolean,
): number {
    if (finished) {
        return 100;
    }
    if (batchTotal <= 0) {
        return 0;
    }
    const done = Math.min(Math.max(batchIndex, 0), batchTotal);
    return Math.round((done / batchTotal) * 100);
}

/** Route of the Recovery screen pre-filled with the finding's change set. */
export function recoveryRouteForFinding(
    projectId: number,
    finding: AiReviewFindingDto,
): string | null {
    if (finding.changeSetId === null) {
        return null;
    }
    const params = new URLSearchParams({
        project: String(projectId),
        scope: 'changeSet',
        value: String(finding.changeSetId),
    });
    return `/recovery?${params.toString()}`;
}

/** Route of the Recovery screen pre-filled with a change set selection. */
export function recoveryRouteForChangeSet(projectId: number, changeSetId: number): string {
    const params = new URLSearchParams({
        project: String(projectId),
        scope: 'changeSet',
        value: String(changeSetId),
    });
    return `/recovery?${params.toString()}`;
}

/** Whether the preview still needs an explicit charge acceptance. */
export function needsChargeAcceptance(preview: AiReviewPreviewDto): boolean {
    return preview.requiresApproval && !preview.modelVerifiedFree;
}

/** Whether the Start button may be pressed for the current consent state. */
export function canStart(
    preview: AiReviewPreviewDto | null,
    confirmed: boolean,
    chargeAccepted: boolean,
): boolean {
    if (preview === null || !confirmed) {
        return false;
    }
    return !needsChargeAcceptance(preview) || chargeAccepted;
}

/** Merges a progress event into the history row it belongs to. */
export function mergeReviewEvent(
    rows: readonly AiReviewSummaryDto[],
    event: {
        readonly reviewId: number;
        readonly status: string;
        readonly findings: number;
    },
): AiReviewSummaryDto[] {
    return rows.map((row) => {
        if (row.id !== event.reviewId) {
            return row;
        }
        const finished = ['completed', 'failed', 'cancelled', 'interrupted'].includes(
            event.status,
        );
        return {
            ...row,
            status: event.status as AiReviewSummaryDto['status'],
            endedAt: finished ? Date.now() : row.endedAt,
        };
    });
}

/** Formats a Unix millisecond timestamp for the given locale. */
export function formatReviewTime(at: number | null, locale: string): string {
    if (at === null || !Number.isFinite(at) || at <= 0) {
        return '—';
    }
    return new Date(at).toLocaleString(locale);
}

/** Total number of findings in a severity count map. */
export function totalFindings(counts: Readonly<Record<string, number>>): number {
    return Object.values(counts).reduce((sum, value) => sum + value, 0);
}
