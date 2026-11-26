/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: activityModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure activity history helpers: filters, counts and route targets
 */

import type { TranslationKey } from '../i18n';
import type {
    ActivityEntryDto,
    ActivityFileKind,
    ActivityRequestDto,
} from '../ipc/types';
import { formatTargetMode } from './recoveryModel';

/**
 * Number of activity entries requested per page.
 *
 * The history is browsed incrementally, never loaded as a whole: one page is
 * large enough to fill the screen and small enough that appending the next one
 * stays cheap. The backend clamps the value to its own upper bound.
 */
export const ACTIVITY_PAGE_SIZE = 50;

/**
 * Delay before a typed file filter is applied.
 *
 * Typing a path fires one change per keystroke; waiting for a short pause keeps
 * the query count low without making the filter feel laggy. The value is
 * exported so tests can advance exactly that delay instead of guessing.
 */
export const ACTIVITY_FILE_DEBOUNCE_MS = 250;

/** Translation key of every change kind shown next to a file. */
export const ACTIVITY_FILE_KIND_LABEL: Readonly<Record<ActivityFileKind, TranslationKey>> = {
    created: 'activity.kindCreated',
    modified: 'activity.kindModified',
    deleted: 'activity.kindDeleted',
};

/** Filters of the activity history; `null` means "no filter". */
export interface ActivityFilters {
    /** Restricts the history to one project, or every project. */
    readonly projectId: number | null;
    /** Restricts the history to one agent, or every agent. */
    readonly agent: string | null;
    /** Restricts the history to one provider, or every provider. */
    readonly provider: string | null;
    /** Restricts the history to one model, or every model. */
    readonly model: string | null;
    /** Restricts the history to one task reference, or every task. */
    readonly taskRef: string | null;
    /** Project-relative file fragment, or every change set. */
    readonly filePath: string | null;
}

/** Filters with nothing set. */
export const EMPTY_ACTIVITY_FILTERS: ActivityFilters = {
    projectId: null,
    agent: null,
    provider: null,
    model: null,
    taskRef: null,
    filePath: null,
};

/** Raw text of the filters the screen debounces before applying them. */
export interface ActivityTextFilters {
    /** Raw file-path fragment. */
    readonly filePath: string;
    /** Raw provider name. */
    readonly provider: string;
    /** Raw model name. */
    readonly model: string;
    /** Raw task reference. */
    readonly taskRef: string;
}

/** Text filters with every field empty. */
export const EMPTY_ACTIVITY_TEXT_FILTERS: ActivityTextFilters = {
    filePath: '',
    provider: '',
    model: '',
    taskRef: '',
};

/** Text filters as they narrow the history. */
export type ActivityTextFilterPatch = Pick<
    ActivityFilters,
    'filePath' | 'provider' | 'model' | 'taskRef'
>;

/**
 * Turns the raw text inputs into trimmed filters, dropping blanks.
 *
 * Typing fires one change per keystroke; the screen debounces the whole text
 * group and applies it through this helper, so a query never carries a stray
 * space and a cleared field means "no filter" instead of matching nothing.
 */
export function toTextFilterPatch(text: ActivityTextFilters): ActivityTextFilterPatch {
    return {
        filePath: optionalText(text.filePath),
        provider: optionalText(text.provider),
        model: optionalText(text.model),
        taskRef: optionalText(text.taskRef),
    };
}

/**
 * Returns the request for one page of the history.
 *
 * Text filters are trimmed and blanks become `null`, matching the backend which
 * treats a blank filter as "no filter". The screen therefore never sends an
 * empty string, and a filtered query is never silently widened by a stray
 * space the user typed.
 */
export function toActivityRequest(
    filters: ActivityFilters,
    offset: number,
    limit: number = ACTIVITY_PAGE_SIZE,
): ActivityRequestDto {
    return {
        projectId: filters.projectId,
        agent: optionalText(filters.agent),
        provider: optionalText(filters.provider),
        model: optionalText(filters.model),
        taskRef: optionalText(filters.taskRef),
        filePath: optionalText(filters.filePath),
        offset: Math.max(0, Math.trunc(offset)),
        limit,
    };
}

/** Trims a text filter, returning `null` for blanks. */
function optionalText(value: string | null): string | null {
    if (value === null) {
        return null;
    }
    const trimmed = value.trim();
    return trimmed === '' ? null : trimmed;
}

/** Returns whether any filter narrows the history. */
export function hasActiveFilters(filters: ActivityFilters): boolean {
    return (
        filters.projectId !== null ||
        optionalText(filters.agent) !== null ||
        optionalText(filters.provider) !== null ||
        optionalText(filters.model) !== null ||
        optionalText(filters.taskRef) !== null ||
        optionalText(filters.filePath) !== null
    );
}

/** One recorded tracking value shown next to an entry. */
export interface ActivityTrackingPart {
    /** Field the value was recorded on. */
    readonly key: 'provider' | 'model' | 'taskRef';
    /** Translation key of the field label. */
    readonly labelKey: TranslationKey;
    /** Recorded value, trimmed for display. */
    readonly value: string;
}

/**
 * Returns the recorded provider, model and task reference of one entry.
 *
 * Absent and blank values are omitted: the history never invents a label for a
 * value that was not recorded, and the row stays short when an operation was
 * recorded without tracking.
 */
export function activityTracking(entry: ActivityEntryDto): ActivityTrackingPart[] {
    const parts: ActivityTrackingPart[] = [];
    const provider = entry.provider?.trim();
    if (provider) {
        parts.push({
            key: 'provider',
            labelKey: 'activity.columns.provider',
            value: provider,
        });
    }
    const model = entry.model?.trim();
    if (model) {
        parts.push({ key: 'model', labelKey: 'activity.columns.model', value: model });
    }
    const taskRef = entry.taskRef?.trim();
    if (taskRef) {
        parts.push({ key: 'taskRef', labelKey: 'activity.columns.taskRef', value: taskRef });
    }
    return parts;
}

/** One part of a file-count summary. */
export interface ActivityCount {
    /** Change kind the count describes. */
    readonly kind: ActivityFileKind;
    /** Compact sign used in front of the number. */
    readonly sign: '+' | '~' | '−';
    /** Translation key of the kind's full label. */
    readonly labelKey: TranslationKey;
    /** Number of files of that kind. */
    readonly count: number;
}

/**
 * Builds the compact created/modified/deleted breakdown of one entry.
 *
 * Zero counts are omitted so a typical row stays short; an entry that changed
 * nothing returns an empty list and the caller renders a "no files" hint.
 */
export function activityCounts(entry: ActivityEntryDto): ActivityCount[] {
    const parts: ActivityCount[] = [
        {
            kind: 'created',
            sign: '+',
            labelKey: ACTIVITY_FILE_KIND_LABEL.created,
            count: entry.createdCount,
        },
        {
            kind: 'modified',
            sign: '~',
            labelKey: ACTIVITY_FILE_KIND_LABEL.modified,
            count: entry.modifiedCount,
        },
        {
            kind: 'deleted',
            sign: '−',
            labelKey: ACTIVITY_FILE_KIND_LABEL.deleted,
            count: entry.deletedCount,
        },
    ];
    return parts.filter((part) => part.count > 0);
}

/**
 * Returns the inclusive range of loaded entries for the "showing X of Y"
 * indicator, or `null` when nothing is loaded.
 *
 * The list is loaded incrementally from the newest entry, so the range always
 * starts at 1 and grows with the loaded pages.
 */
export function loadedRange(
    loaded: number,
): { readonly from: number; readonly to: number } | null {
    if (loaded <= 0) {
        return null;
    }
    return { from: 1, to: loaded };
}

/** Display form of one recorded side of a file change. */
export type ActivitySideDisplay =
    | { readonly kind: 'absent' }
    | { readonly kind: 'legacy' }
    | { readonly kind: 'octal'; readonly text: string }
    | { readonly kind: 'none' };

/**
 * Describes the recorded state on one side of a file change.
 *
 * `size === null` means the file did not exist on that side, which is the
 * honest reading of a created or deleted file. A missing mode on an existing
 * side is legacy data, never a `0000` permission set.
 */
export function activitySideDisplay(
    mode: number | null,
    size: number | null,
): ActivitySideDisplay {
    if (size === null) {
        return { kind: 'absent' };
    }
    return formatTargetMode(mode);
}

/**
 * Builds the Recovery route that carries the context of an activity entry.
 *
 * Recovery scopes by session, which is the identifier both screens share; the
 * entry's operation id is an agent operation, not a recovery journal operation,
 * so forwarding it as an operation scope would select the wrong record. Kind and
 * value are sent as separate query parameters so RecoveryPage can prefill both
 * and the user still has to preview a plan explicitly.
 */
export function recoveryRouteFor(
    entry: Pick<ActivityEntryDto, 'projectId' | 'sessionId' | 'changeSetId'>,
): string {
    // A change set is the most precise identifier both screens share. The
    // session stays as a fallback for an entry whose change set is unknown, so
    // the hand-over is never wider than the record the user came from.
    const params = new URLSearchParams({ project: String(entry.projectId) });
    if (Number.isSafeInteger(entry.changeSetId) && entry.changeSetId > 0) {
        params.set('scope', 'change_set');
        params.set('value', String(entry.changeSetId));
    } else {
        params.set('scope', 'session');
        params.set('value', String(entry.sessionId));
    }
    return `/recovery?${params.toString()}`;
}
