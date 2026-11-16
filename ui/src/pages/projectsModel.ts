/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: projectsModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure projects screen helpers: root validation and date formatting
 */

import { formatTimestamp } from './recoveryModel';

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
