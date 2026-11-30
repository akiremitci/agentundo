/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: activity.ts
 * Author: Ahmet Kiremitci
 * Description: English strings for the activity history screen
 */

export const activity = {
    liveActivityRecorded: 'New activity was recorded by a tool adapter.',
    liveActivityRefresh: 'Refresh list',
    liveActivityDismiss: 'Dismiss',
    eyebrow: 'Activity',
    errorTitle: 'Something went wrong',
    dismissError: 'Dismiss',
    browserPreviewNote:
        'The desktop backend is not attached; the activity history cannot be read from a browser preview.',
    filtersTitle: 'Filters',
    filtersHint:
        'Narrow the history by project, agent, provider, model, task reference or part of a file path. Filters combine, and the list always starts from the newest operation.',
    filters: {
        provider: 'Provider',
        model: 'Model',
        taskRef: 'Task reference',
    },
    columns: {
        provider: 'Provider',
        model: 'Model',
        taskRef: 'Task',
    },
    projectLabel: 'Project',
    allProjects: 'All projects',
    agentLabel: 'Agent',
    allAgents: 'All agents',
    fileLabel: 'File',
    filePlaceholder: 'Part of a project-relative path, e.g. src/lib',
    providerPlaceholder: 'e.g. openai',
    modelPlaceholder: 'e.g. gpt-5',
    taskPlaceholder: 'e.g. AG-42',
    filtersActive: 'Filters active',
    resetFilters: 'Reset filters',
    listTitle: 'Recorded operations',
    loading: 'Loading activity…',
    loadFailedHint: 'The activity history could not be read, so no operations are shown.',
    emptyTitle: 'No agent operation has been recorded yet.',
    emptyHint: 'Agent operations appear here once they change files inside a registered project.',
    emptyFilteredHint:
        'No recorded operation matches the current filters. Reset them to see the full history.',
    showing: 'Showing',
    of: 'of',
    loadMore: 'Load more',
    loadingMore: 'Loading more…',
    noFiles: 'No files',
    noAgent: 'Agent not recorded',
    sessionId: 'Session',
    operationId: 'Operation',
    kindCreated: 'created',
    kindModified: 'modified',
    kindDeleted: 'deleted',
    detailTitle: 'Operation detail',
    detailHint: 'Select an operation to inspect the files it changed.',
    detailLoading: 'Loading the operation…',
    detailRetry: 'Retry',
    detailProject: 'Project',
    detailSession: 'Session',
    detailOperation: 'Operation',
    detailChangeSet: 'Change set',
    detailCreatedAt: 'Recorded',
    changedFiles: 'Changed files',
    changedFilesEmpty: 'This change set recorded no file changes.',
    before: 'Before',
    after: 'After',
    absent: 'absent',
    legacyMode: 'legacy mode',
    openInRecovery: 'Open in Recovery',
    openInReview: 'Review this change set',
    openInRecoveryHint:
        'Recovery opens with this project and session preselected. Review the plan there before anything is restored: this screen never writes.',
};
