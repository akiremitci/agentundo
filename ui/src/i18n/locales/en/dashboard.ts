/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: dashboard.ts
 * Author: Ahmet Kiremitci
 * Description: English strings for the dashboard screen
 */

export const dashboard = {
    eyebrow: 'Overview',
    refresh: 'Refresh',
    refreshing: 'Refreshing…',
    browserPreviewNote:
        'The desktop backend is not attached; the dashboard reads an empty preview instead of recorded data.',

    /* Hero metric row. */
    metricsLabel: 'Workspace metrics',
    metricsProjects: 'Registered projects',
    metricsOperations: 'Recorded operations',
    metricsJournal: 'Recovery journal',
    metricsNone: 'None yet',
    metricsNoProject: 'No project context',
    metricsUnavailable: 'Could not be read',
    metricsApplied: '{count} applied',

    /* Charts of the recorded activity window. */
    trendTitle: 'Recorded activity over time',
    trendHint:
        'Operations and changed files per period, aggregated from the newest recorded change sets.',
    trendScope: 'Built from the newest {loaded} of {total} recorded operations.',
    chartUnavailable: 'The activity read failed, so this chart has no data to plot.',
    seriesOperations: 'Operations',
    seriesFiles: 'Changed files',
    compositionTitle: 'File change composition',
    compositionHint: 'Created, modified and deleted files across the loaded change sets.',
    fileCreated: 'Created',
    fileModified: 'Modified',
    fileDeleted: 'Deleted',

    /* Projects panel. */
    projectsTitle: 'Projects',
    projectsRegistered: 'registered',
    projectsListLabel: 'Registered projects',
    projectsLoading: 'Loading projects…',
    projectsErrorTitle: 'Projects could not be read',
    projectsEmpty: 'No projects are registered yet.',
    projectsEmptyHint:
        'Register a project to start protecting it. Its activity and recovery readiness then appear on this dashboard.',
    openProjects: 'Open Projects',

    /* Recent activity panel. */
    activityTitle: 'Recent activity',
    operationsRecorded: 'recorded operations',
    activityLoading: 'Loading activity…',
    activityErrorTitle: 'Activity could not be read',
    agentsRecorded: 'Agents recorded',
    latestRecord: 'Latest operation',
    noRecords: 'None recorded',
    activityEmpty: 'No agent operation has been recorded yet.',
    activityEmptyHint:
        'Agent operations appear here once they change files inside a registered project.',
    latestOperations: 'Last operations',
    openActivity: 'Open Activity History',
    showingNewest: 'Showing the newest',
    ofTotal: 'of',

    /* Recovery readiness panel. */
    recoveryTitle: 'Recovery readiness',
    recoveryLoading: 'Loading recovery readiness…',
    recoveryNoProject: 'Register a project to read its recovery readiness.',
    recoveryProjectLabel: 'Project context',
    recoveryErrorTitle: 'Recovery readiness could not be read',
    recoveryErrorHint: 'The recovery journal of this project could not be read.',
    recoveryRoot: 'Root folder',
    recoverySessions: 'Sessions recorded',
    recoveryChangeSet: 'Newest change set',
    recoveryEmpty: 'No recovery operation has been journaled for this project yet.',
    latestRecovery: 'Latest recovery operations',
    journalTitle: 'Journal states',
    journalSeries: 'Operations',
    openRecovery: 'Open Recovery',
    recoveryReadOnlyHint:
        'This screen only reads. Planning, applying and crash recovery stay on the Recovery screen.',
    retry: 'Retry',
};
