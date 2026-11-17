/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: projectsModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure projects screen helpers: root validation, selection and date formatting
 */

import type { ProjectSummary } from '../ipc/types';
import { formatTimestamp } from './recoveryModel';

/**
 * Number of recovery operations shown in the project detail panel.
 *
 * The panel is a compact inspection view, not the full history table of the
 * Recovery screen, so it reads only the newest rows it can show.
 */
export const PROJECT_HISTORY_LIMIT = 5;

/** Why an entered project folder cannot be submitted. */
export type ProjectRootProblem = 'empty' | 'not_absolute';

/**
 * Windows drive roots such as `C:\work\app` and UNC roots such as
 * `\\server\share` are absolute as well; the desktop shell ships on every
 * platform, so the check must not be POSIX-only.
 */
const WINDOWS_ABSOLUTE_ROOT = /^[A-Za-z]:[\\/]/;

/** Returns whether a trimmed path is absolute on any supported platform. */
export function isAbsoluteProjectRoot(root: string): boolean {
    const trimmed = root.trim();
    if (trimmed === '') {
        return false;
    }
    return (
        trimmed.startsWith('/') ||
        trimmed.startsWith('\\\\') ||
        WINDOWS_ABSOLUTE_ROOT.test(trimmed)
    );
}

/**
 * Returns why the entered project folder cannot be submitted, or `null` when it
 * can.
 *
 * The check only catches what the user can fix in the form; whether the folder
 * exists and is a directory is decided by the storage layer, whose message is
 * shown verbatim.
 */
export function projectRootProblem(root: string): ProjectRootProblem | null {
    if (root.trim() === '') {
        return 'empty';
    }
    return isAbsoluteProjectRoot(root) ? null : 'not_absolute';
}

/** Formats a project's registration time for the active locale. */
export function formatRegisteredAt(createdAt: string, locale: string): string {
    return formatTimestamp(createdAt, locale);
}

/**
 * Returns whether the selected project still exists in a freshly read registry.
 *
 * A selection is kept by identifier across refreshes, so a project that was
 * removed — here or in another process — must clear the panel instead of
 * leaving it bound to an entry the list no longer shows.
 */
export function isSelectedProjectAvailable(
    projects: readonly ProjectSummary[],
    selectedId: number | null,
): boolean {
    if (selectedId === null) {
        return false;
    }
    return projects.some((project) => project.id === selectedId);
}
