/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: recoveryModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure recovery screen helpers: scope mapping, diff parsing and apply gating
 */

import type {
    RecoveryApplyOutcomeDto,
    RecoveryApplyRequestDto,
    RecoveryConflictOption,
    RecoveryConflictResolutionDto,
    RecoveryDirection,
    RecoveryFileAction,
    RecoveryHunkSelectionDto,
    RecoveryPlanConflictDto,
    RecoveryPlanDto,
    RecoveryPlanRequestDto,
    RecoveryScopeKind,
    RecoveryScopeRequestDto,
    RecoveryScopeRequestKind,
    RecoverySessionDto,
    RecoveryStatusDto,
} from '../ipc/types';
import type { TranslationKey } from '../i18n';

/** Scope chosen in the recovery controls. */
export interface RecoveryScopeSelection {
    /** Scope kind. */
    kind: RecoveryScopeKind;
    /** Raw input value; ignored for project scope. */
    value: string;
}

/**
 * Per-conflict resolution chosen by the user.
 *
 * `abort` refuses the whole plan; the UI never sends a request in that state.
 */
export type ConflictResolution = RecoveryConflictOption;

/** Resolutions keyed by project-relative path. */
export type ConflictResolutions = Readonly<Record<string, ConflictResolution>>;

/** Kinds of lines produced by the unified-style preview renderer. */
export type DiffLineKind = 'add' | 'remove' | 'context' | 'header' | 'meta';

/** One parsed diff preview line. */
export interface DiffLine {
    /** Semantic kind of the line. */
    kind: DiffLineKind;
    /** Line text without its unified-diff prefix. */
    text: string;
}

/** Scope kinds offered by the screen, in display order. */
export const RECOVERY_SCOPE_KINDS: readonly RecoveryScopeKind[] = [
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
];

/**
 * Scope kinds whose value is a positive identifier.
 *
 * The backend rejects anything else, so the screen never enables Preview for a
 * value that cannot be an identifier.
 */
const NUMERIC_SCOPE_KINDS: readonly RecoveryScopeKind[] = [
    'session',
    'sessionTree',
    'operation',
    'changeSet',
    'toolInstance',
    'agentId',
    'agentSubtree',
    'executionSegment',
];

/**
 * Maps the screen vocabulary onto the backend's `snake_case` scope tags.
 *
 * Keeping the mapping in one place means the camelCase UI spelling can never
 * leak into a request the backend would refuse as an unknown scope.
 */
const SCOPE_REQUEST_KIND: Readonly<Record<RecoveryScopeKind, RecoveryScopeRequestKind>> = {
    project: 'project',
    agent: 'agent',
    session: 'session',
    sessionTree: 'session_tree',
    task: 'task',
    file: 'file',
    operation: 'operation',
    changeSet: 'change_set',
    tool: 'tool',
    toolInstance: 'tool_instance',
    agentId: 'agent_id',
    agentSubtree: 'agent_subtree',
    provider: 'provider',
    router: 'router',
    model: 'model',
    executionSegment: 'execution_segment',
};

/** Initial project and scope read from the route, used to prefill the screen. */
export interface RecoveryPrefill {
    /** Project to select, when the route named a valid identifier. */
    readonly projectId: number | null;
    /** Scope to prefill; project scope when the route named none. */
    readonly scope: RecoveryScopeSelection;
}

/** Returns whether a value is one of the scope kinds the screen offers. */
function isRecoveryScopeKind(value: string): value is RecoveryScopeKind {
    return (RECOVERY_SCOPE_KINDS as readonly string[]).includes(value);
}

/**
 * Reads the prefill carried by the Recovery route.
 *
 * Another screen can hand over a context — for example the activity history
 * passes `project`, `scope` and `value` — but this is navigation state only: the
 * screen still starts with no plan and the user has to preview one explicitly.
 * Unknown or malformed parameters are ignored instead of failing, so a stale
 * hand-off can never block the screen; project scope is the neutral fallback.
 */
export function recoveryPrefillFromSearch(params: URLSearchParams): RecoveryPrefill {
    const projectId = positiveIdentifier(params.get('project'));

    const scopeKind = params.get('scope');
    if (scopeKind === null || !isRecoveryScopeKind(scopeKind)) {
        return { projectId, scope: { kind: 'project', value: '' } };
    }

    const value = scopeKind === 'project' ? '' : (params.get('value') ?? '').trim();
    return { projectId, scope: { kind: scopeKind, value } };
}

/** Parses a positive integer, returning `null` for anything else. */
function positiveIdentifier(value: string | null): number | null {
    if (value === null || !/^\d+$/.test(value.trim())) {
        return null;
    }
    const parsed = Number(value);
    return Number.isSafeInteger(parsed) && parsed > 0 ? parsed : null;
}

/** Scope the screen may keep after checking the registry. */
export interface ReconciledPrefill {
    /** Scope the screen may prefill. */
    readonly scope: RecoveryScopeSelection;
    /** Whether a named project was rejected by the registry. */
    readonly droppedHandOver: boolean;
}

/**
 * Reconciles a route hand-over with the registered projects.
 *
 * A hand-over is only navigation state, but it carries a project and a session
 * together. When that project is not registered the screen falls back to another
 * project, and a kept session scope would then be resolved by the backend without
 * any project: the preview would plan a session of the missing project against
 * the fallback project's root. Such a hand-over is therefore dropped as a whole —
 * project scope with no value, which is the same neutral state the screen starts
 * in — and reported so the user is not silently moved elsewhere.
 *
 * A hand-over that names no project is passed through unchanged: it never claims
 * a foreign project, so the screen keeps its previous behaviour for it.
 */
export function reconcilePrefillWithRegistry(
    prefill: RecoveryPrefill,
    registeredProjectIds: readonly number[],
): ReconciledPrefill {
    if (prefill.projectId === null) {
        return { scope: prefill.scope, droppedHandOver: false };
    }
    if (registeredProjectIds.includes(prefill.projectId)) {
        return { scope: prefill.scope, droppedHandOver: false };
    }
    return { scope: { kind: 'project', value: '' }, droppedHandOver: true };
}

/** Returns whether a scope has the value the backend needs. */
export function isScopeReady(scope: RecoveryScopeSelection): boolean {
    if (scope.kind === 'project') {
        return true;
    }

    const value = scope.value.trim();
    if (value === '') {
        return false;
    }

    if (NUMERIC_SCOPE_KINDS.includes(scope.kind)) {
        return /^[1-9]\d*$/.test(value);
    }

    return true;
}

/**
 * Maps the screen scope onto the IPC request.
 *
 * Numeric scopes are sent as numbers so the backend never has to guess whether
 * a string was meant to be an identifier; textual scopes are trimmed. The kind
 * is always sent in the backend's snake_case vocabulary, so a `sessionTree`
 * selection arrives as `session_tree`.
 */
export function toScopeRequest(scope: RecoveryScopeSelection): RecoveryScopeRequestDto {
    const kind = SCOPE_REQUEST_KIND[scope.kind];
    if (scope.kind === 'project') {
        return { kind };
    }

    const value = scope.value.trim();
    if (NUMERIC_SCOPE_KINDS.includes(scope.kind)) {
        return { kind, value: Number(value) };
    }

    return { kind, value };
}

/**
 * Hunk selection the user reviewed, keyed by project-relative path.
 *
 * An empty list is a deliberate choice: it keeps the file unchanged. A path
 * that is absent keeps the engine default of every safe hunk.
 */
export type HunkSelectionMap = Readonly<Record<string, readonly number[]>>;

/**
 * Reads the hunk selection a plan currently represents.
 *
 * Only files with a safe hunk are included. A full selection is sent explicitly
 * too, so a re-preview after narrowing cannot silently fall back to "all".
 */
export function hunkSelectionFromPlan(
    plan: Pick<RecoveryPlanDto, 'files'> | null,
): HunkSelectionMap {
    if (plan === null) {
        return {};
    }
    const selection: Record<string, number[]> = {};
    for (const file of plan.files) {
        if (file.merge === null) {
            continue;
        }
        const safe = file.merge.hunks.filter((hunk) => hunk.safe);
        if (safe.length === 0) {
            continue;
        }
        selection[file.path] = safe
            .filter((hunk) => hunk.selected)
            .map((hunk) => hunk.index);
    }
    return selection;
}

/** Converts a hunk selection map into the request payload. */
export function toHunkSelections(
    selection: HunkSelectionMap,
): RecoveryHunkSelectionDto[] {
    return Object.entries(selection).map(([path, indices]) => ({
        path,
        indices: [...indices].sort((left, right) => left - right),
    }));
}

/** Returns whether two hunk selections offer the same indices per file. */
export function sameHunkSelection(
    left: HunkSelectionMap,
    right: HunkSelectionMap,
): boolean {
    const paths = new Set([...Object.keys(left), ...Object.keys(right)]);
    for (const path of paths) {
        const a = [...(left[path] ?? [])].sort((x, y) => x - y);
        const b = [...(right[path] ?? [])].sort((x, y) => x - y);
        if (a.length !== b.length || a.some((value, index) => value !== b[index])) {
            return false;
        }
    }
    return true;
}

/** Builds the payload of `recovery_plan`. */
export function buildPlanRequest(
    direction: RecoveryDirection,
    scope: RecoveryScopeSelection,
    hunkSelection: HunkSelectionMap = {},
): RecoveryPlanRequestDto {
    const request: RecoveryPlanRequestDto = {
        direction,
        scope: toScopeRequest(scope),
    };
    if (Object.keys(hunkSelection).length > 0) {
        request.hunkSelections = toHunkSelections(hunkSelection);
    }
    return request;
}

/** Returns whether any conflict was resolved with restore-anyway. */
export function hasRestoreAnyway(resolutions: ConflictResolutions): boolean {
    return Object.values(resolutions).some((resolution) => resolution === 'restore_anyway');
}

/** Returns whether the user asked to abort the whole plan. */
export function hasAbort(resolutions: ConflictResolutions): boolean {
    return Object.values(resolutions).some((resolution) => resolution === 'abort');
}

/** Builds default resolutions: keeping the current content is the safe default. */
export function defaultResolutions(conflicts: readonly RecoveryPlanConflictDto[]): Record<string, ConflictResolution> {
    return Object.fromEntries(
        conflicts.map((conflict) => [conflict.path, 'keep_current' as ConflictResolution]),
    );
}

/** Reason an apply request cannot be built. */
export type ApplyRequestProblem = 'no_plan' | 'abort_selected';

/** Returns why an apply request cannot be built, or `null` when it can. */
export function applyRequestProblem(
    plan: Pick<RecoveryPlanDto, 'fingerprint'> | null,
    resolutions: ConflictResolutions,
): ApplyRequestProblem | null {
    if (plan === null || plan.fingerprint.trim() === '') {
        return 'no_plan';
    }
    if (hasAbort(resolutions)) {
        return 'abort_selected';
    }
    return null;
}

/**
 * Builds the payload of `recovery_apply`.
 *
 * The request is bound to the previewed plan through its fingerprint, so the
 * backend can refuse an apply whose plan changed after it was reviewed. Every
 * conflict is sent as its own resolution: collapsing them into one global
 * `allowRestoreAnyway` flag would widen a single "restore anyway" choice to
 * files the user explicitly wanted to keep.
 *
 * Throws {@link ApplyRequestError} when no plan was previewed or when any
 * conflict was set to abort; neither case may reach the backend.
 */
export function buildApplyRequest(
    direction: RecoveryDirection,
    scope: RecoveryScopeSelection,
    plan: Pick<RecoveryPlanDto, 'fingerprint'> | null,
    resolutions: ConflictResolutions,
    confirm: boolean,
    scopeRequest?: RecoveryScopeRequestDto,
    hunkSelection: HunkSelectionMap = {},
): RecoveryApplyRequestDto {
    const problem = applyRequestProblem(plan, resolutions);
    if (problem !== null || plan === null) {
        throw new ApplyRequestError(problem ?? 'no_plan');
    }

    return {
        direction,
        scope: scopeRequest ?? toScopeRequest(scope),
        allowRestoreAnyway: hasRestoreAnyway(resolutions),
        fingerprint: plan.fingerprint,
        resolutions: toConflictResolutions(resolutions),
        ...(Object.keys(hunkSelection).length > 0
            ? { hunkSelections: toHunkSelections(hunkSelection) }
            : {}),
        confirm,
    };
}

/** Error raised when an apply request may not be built. */
export class ApplyRequestError extends Error {
    /** Why the request was refused. */
    readonly problem: ApplyRequestProblem;

    constructor(problem: ApplyRequestProblem) {
        super(
            problem === 'no_plan'
                ? 'preview a plan before applying it'
                : 'a conflict marked abort refuses the whole plan',
        );
        this.name = 'ApplyRequestError';
        this.problem = problem;
    }
}

/** Maps the per-path resolution record onto the IPC array form, sorted by path. */
export function toConflictResolutions(
    resolutions: ConflictResolutions,
): RecoveryConflictResolutionDto[] {
    return Object.entries(resolutions)
        .map(([path, resolution]) => ({ path, resolution }))
        .sort((left, right) => left.path.localeCompare(right.path));
}

/** Message the backend uses when the reviewed plan fingerprint no longer matches. */
const STALE_PLAN_MESSAGE = 'the plan changed since it was reviewed';

/**
 * Returns whether an apply outcome means the plan went stale between review and
 * apply, so the screen must ask for a fresh preview instead of retrying.
 */
export function isStalePlanOutcome(outcome: RecoveryApplyOutcomeDto): boolean {
    return outcome.result === 'conflict' && outcome.message.includes(STALE_PLAN_MESSAGE);
}

/** Formats a lock age in milliseconds for display. */
export function formatLockAge(ageMs: number | null): string {
    if (ageMs === null || !Number.isFinite(ageMs) || ageMs < 0) {
        return '—';
    }
    if (ageMs < 1000) {
        return `${Math.round(ageMs)}ms`;
    }
    if (ageMs < 60_000) {
        return `${(ageMs / 1000).toFixed(1)}s`;
    }
    const minutes = Math.floor(ageMs / 60_000);
    const seconds = Math.round((ageMs % 60_000) / 1000);
    return `${minutes}m ${seconds}s`;
}

/**
 * Display form of a planned file's target permission bits.
 *
 * `octal` carries the already formatted mode, `legacy` marks a record without
 * recorded bits so the caller supplies the locale-specific wording, and `none`
 * marks a value that is absent altogether so the caller renders nothing.
 */
export type TargetModeDisplay =
    | { readonly kind: 'octal'; readonly text: string }
    | { readonly kind: 'legacy' }
    | { readonly kind: 'none' };

/**
 * Returns whether the apply step will actually write permission bits for a row.
 *
 * Only a restore writes the file, so `restore` and `restore_anyway` rows that
 * are not already at the target state carry an effective mode. A `delete` row
 * removes the file, a `keep_current` row leaves it untouched and an idempotent
 * restore is skipped by the engine; for all of those a mode badge would claim
 * an effect that never happens.
 */
export function appliesTargetMode(
    action: RecoveryFileAction,
    isIdempotent: boolean,
): boolean {
    if (isIdempotent) {
        return false;
    }
    return action === 'restore' || action === 'restore_anyway';
}

/**
 * Formats the permission bits the apply step will give a restored file.
 *
 * The engine applies `mode & 0o777`, so setuid, setgid and sticky bits never
 * reach the file: a recorded `0o4755` is displayed as the effective `0755`.
 * The value is zero-padded to four octal digits without a prefix (`384` becomes
 * `0644`, `0` becomes `0000`).
 *
 * `null` is not a mode: it marks a legacy record whose bits were never stored,
 * in which case the engine keeps the current bits of an existing file and
 * falls back to a private default for an absent one. It is returned as a
 * distinct result instead of being faked into an octal string. A missing
 * (`undefined`) or non-numeric value is reported as `none` so it can never be
 * fabricated into `0000`, which stays reserved for a genuinely recorded `0`.
 * The helper stays free of locale data; invalid numbers such as negative
 * values still render their masked bits deterministically.
 */
export function formatTargetMode(
    mode: number | null | undefined,
): TargetModeDisplay {
    if (mode === null) {
        return { kind: 'legacy' };
    }
    if (typeof mode !== 'number' || !Number.isFinite(mode)) {
        return { kind: 'none' };
    }
    const effective = mode & 0o777;
    return { kind: 'octal', text: effective.toString(8).padStart(4, '0') };
}

/**
 * Lock fields the staleness hint depends on.
 */
export type LockStatusView = Pick<
    RecoveryStatusDto,
    'lockHeld' | 'lockHolderLiveness' | 'lockStale'
>;

/**
 * Translation key describing a lock that will not block the next recovery run.
 *
 * Returns `null` when no lock is present or the lock is healthy, so the status
 * strip stays quiet in the normal case. A dead owner is reported explicitly
 * because it explains why the lock will be taken over.
 */
export function lockLivenessHint(status: LockStatusView): TranslationKey | null {
    if (!status.lockHeld) {
        return null;
    }
    if (status.lockHolderLiveness === 'dead') {
        return 'recovery.lockStaleOwnerDead';
    }
    if (status.lockStale) {
        return 'recovery.lockStale';
    }
    return null;
}

/** Whether the user may press Apply. */
export interface ApplyGate {
    /** Whether a plan has been previewed. */
    hasPlan: boolean;
    /** Whether the final confirmation checkbox is ticked. */
    confirmChecked: boolean;
    /** Whether any conflict is resolved with restore-anyway. */
    hasRestoreAnyway: boolean;
    /** Whether the safety snapshot acknowledgement is ticked. */
    safetyAckChecked: boolean;
    /** Whether any conflict is resolved with abort. */
    abortSelected: boolean;
    /** Whether the plan or apply request is pending. */
    pending: boolean;
    /**
     * Whether the hunk selection differs from the previewed plan.
     *
     * Applying a different selection would make the verified fingerprint
     * describe something the user never reviewed, so Apply stays disabled until
     * the narrowed selection is previewed again.
     */
    hunkSelectionDirty?: boolean;
}

/**
 * Apply requires a plan, no pending request, the final confirmation and — when
 * a restore-anyway override is requested — an extra safety acknowledgement. An
 * abort resolution disables Apply entirely: the plan must be re-previewed after
 * the user changes that decision.
 */
export function canApply(gate: ApplyGate): boolean {
    if (
        !gate.hasPlan ||
        gate.pending ||
        !gate.confirmChecked ||
        gate.abortSelected ||
        gate.hunkSelectionDirty === true
    ) {
        return false;
    }
    return !gate.hasRestoreAnyway || gate.safetyAckChecked;
}

/** Collects the unique agent names recorded on the project sessions. */
export function collectAgentNames(sessions: readonly RecoverySessionDto[]): string[] {
    const names = new Set<string>();
    for (const session of sessions) {
        if (session.agent !== null && session.agent.trim() !== '') {
            names.add(session.agent);
        }
    }
    return [...names].sort((left, right) => left.localeCompare(right));
}

/**
 * Parses the unified-style preview produced by the recovery engine.
 *
 * The renderer emits headers (`@@`), additions (`+`), removals (`-`), context
 * lines (leading space) and parenthetical meta lines such as
 * `(file already matches the target content)`.
 */
export function parseDiffPreview(preview: string): DiffLine[] {
    if (preview.trim() === '') {
        return [];
    }

    const withoutTrailingNewline = preview.endsWith('\n')
        ? preview.slice(0, -1)
        : preview;

    return withoutTrailingNewline.split('\n').map((line) => {
        if (line.startsWith('@@')) {
            return { kind: 'header', text: line };
        }
        if (line.startsWith('+')) {
            return { kind: 'add', text: line.slice(1) };
        }
        if (line.startsWith('-')) {
            return { kind: 'remove', text: line.slice(1) };
        }
        if (line.startsWith(' ')) {
            return { kind: 'context', text: line.slice(1) };
        }
        return { kind: 'meta', text: line };
    });
}

/** Formats an RFC 3339 timestamp for the active locale. */
export function formatTimestamp(value: string | null, locale: string): string {
    if (value === null || value === '') {
        return '—';
    }
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) {
        return value;
    }
    return date.toLocaleString(locale);
}

/** Shortens a fingerprint so it fits the summary strip. */
export function truncateFingerprint(fingerprint: string, max = 28): string {
    return fingerprint.length <= max ? fingerprint : `${fingerprint.slice(0, max)}…`;
}

/** Shortens an error message for the history table. */
export function errorExcerpt(message: string | null, max = 80): string {
    if (message === null || message === '') {
        return '—';
    }
    return message.length <= max ? message : `${message.slice(0, max)}…`;
}
