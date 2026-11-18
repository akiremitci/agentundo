/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: dashboardModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure dashboard helpers: activity request, project context, row windows and links
 */

import type { TranslationKey } from '../i18n';
import type { ActivityRequestDto, ProjectSummary, RecoveryStatusDto } from '../ipc/types';

/**
 * Number of activity entries the dashboard reads in one page.
 *
 * The widget only shows the newest few operations, but the page is read once so
 * the window can grow without a second round trip. The backend clamps the value
 * to its own upper bound.
 */
export const DASHBOARD_ACTIVITY_LIMIT = 50;

/** Number of rows each "latest operations" list shows. */
export const DASHBOARD_PREVIEW_LIMIT = 5;

/**
 * Number of newest recovery operations the recovery widget reads.
 *
 * Same reasoning as the activity page: one bounded read fills the window.
 */
export const DASHBOARD_HISTORY_LIMIT = 50;

/**
 * Request of the cross-project activity summary.
 *
 * The dashboard reports activity across every registered project, so all
 * filters stay empty; only the pagination window is set.
 */
export function dashboardActivityRequest(): ActivityRequestDto {
    return {
        projectId: null,
        agent: null,
        filePath: null,
        offset: 0,
        limit: DASHBOARD_ACTIVITY_LIMIT,
    };
}

/**
 * Resolves the project the recovery widget describes.
 *
 * The widget keeps the project the user picked for as long as it is still
 * registered and falls back to the first entry otherwise. The initial value is
 * therefore the first registered project, which mirrors the project context
 * rule of the Recovery screen without reading anything extra.
 */
export function pickDashboardProject(
    projects: readonly ProjectSummary[],
    currentId: number | null,
): number | null {
    if (currentId !== null && projects.some((project) => project.id === currentId)) {
        return currentId;
    }
    return projects[0]?.id ?? null;
}

/**
 * Returns the newest `limit` rows of a list that is already newest first.
 *
 * Both widgets only render a short window; slicing here keeps the components
 * free of arithmetic and makes the window size testable.
 */
export function previewRows<T>(
    rows: readonly T[],
    limit: number = DASHBOARD_PREVIEW_LIMIT,
): readonly T[] {
    if (limit <= 0) {
        return [];
    }
    return rows.slice(0, limit);
}

/**
 * Builds the Recovery route that opens the widget's project context.
 *
 * Only the project is handed over; the scope stays neutral so the user still
 * previews a fresh plan on the Recovery screen before anything is written.
 */
export function recoveryRouteForProject(projectId: number): string {
    return `/recovery?project=${projectId}`;
}

/** One counter of the recovery journal summary. */
export interface DashboardStatusCount {
    /** Translation key of the counter label. */
    readonly labelKey: TranslationKey;
    /** Value reported by `recovery_status`. */
    readonly value: number;
}

/**
 * Maps the journal summary onto the counters the widget shows.
 *
 * The values are copied verbatim from `recovery_status`; the dashboard never
 * derives a rate or a trend the backend does not compute. Labels reuse the
 * Recovery screen keys so both screens name a status identically.
 */
export function recoveryStatusCounts(
    status: RecoveryStatusDto,
): readonly DashboardStatusCount[] {
    return [
        { labelKey: 'recovery.statusPlanned', value: status.planned },
        { labelKey: 'recovery.statusApplying', value: status.applying },
        { labelKey: 'recovery.statusApplied', value: status.applied },
        { labelKey: 'recovery.statusFailed', value: status.failed },
        { labelKey: 'recovery.statusRolledBack', value: status.rolledBack },
        { labelKey: 'recovery.statusTotal', value: status.total },
    ];
}
