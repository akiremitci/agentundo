/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: recoveryModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure recovery screen helpers: scope mapping, diff parsing and apply gating
 */

import type {
    RecoveryApplyRequestDto,
    RecoveryDirection,
    RecoveryPlanConflictDto,
    RecoveryPlanRequestDto,
    RecoveryScopeKind,
    RecoveryScopeRequestDto,
    RecoverySessionDto,
} from '../ipc/types';

/** Scope chosen in the recovery controls. */
export interface RecoveryScopeSelection {
    /** Scope kind. */
    kind: RecoveryScopeKind;
    /** Raw input value; ignored for project scope. */
    value: string;
}

/** Per-conflict resolution chosen by the user. */
export type ConflictResolution = 'keep_current' | 'restore_anyway';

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
    'file',
];

/** Returns whether a scope has the value the backend needs. */
export function isScopeReady(scope: RecoveryScopeSelection): boolean {
    if (scope.kind === 'project') {
        return true;
    }

    const value = scope.value.trim();
    if (value === '') {
        return false;
    }

    if (scope.kind === 'session' || scope.kind === 'operation') {
        return /^[1-9]\d*$/.test(value);
    }

    return true;
}

/**
 * Maps the screen scope onto the IPC request.
 *
 * Numeric scopes are sent as numbers so the backend never has to guess whether
 * a string was meant to be an identifier; textual scopes are trimmed.
 */
export function toScopeRequest(scope: RecoveryScopeSelection): RecoveryScopeRequestDto {
    if (scope.kind === 'project') {
        return { kind: 'project' };
    }

    const value = scope.value.trim();
    if (scope.kind === 'session' || scope.kind === 'operation') {
        return { kind: scope.kind, value: Number(value) };
    }

    return { kind: scope.kind, value };
}

/** Builds the payload of `recovery_plan`. */
export function buildPlanRequest(
    direction: RecoveryDirection,
    scope: RecoveryScopeSelection,
): RecoveryPlanRequestDto {
    return { direction, scope: toScopeRequest(scope) };
}

/** Returns whether any conflict was resolved with restore-anyway. */
export function hasRestoreAnyway(resolutions: ConflictResolutions): boolean {
    return Object.values(resolutions).some((resolution) => resolution === 'restore_anyway');
}

/** Builds default resolutions: keeping the current content is the safe default. */
export function defaultResolutions(conflicts: readonly RecoveryPlanConflictDto[]): Record<string, ConflictResolution> {
    return Object.fromEntries(
        conflicts.map((conflict) => [conflict.path, 'keep_current' as ConflictResolution]),
    );
}

/** Builds the payload of `recovery_apply`. */
export function buildApplyRequest(
    direction: RecoveryDirection,
    scope: RecoveryScopeSelection,
    resolutions: ConflictResolutions,
    confirm: boolean,
): RecoveryApplyRequestDto {
    return {
        direction,
        scope: toScopeRequest(scope),
        allowRestoreAnyway: hasRestoreAnyway(resolutions),
        confirm,
    };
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
    /** Whether the plan or apply request is pending. */
    pending: boolean;
}

/**
 * Apply requires a plan, no pending request, the final confirmation and — when
 * a restore-anyway override is requested — an extra safety acknowledgement.
 */
export function canApply(gate: ApplyGate): boolean {
    if (!gate.hasPlan || gate.pending || !gate.confirmChecked) {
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
