/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: projects.ts
 * Author: Ahmet Kiremitci
 * Description: English strings for the projects screen
 */

export const projects = {
    eyebrow: 'Projects',
    errorTitle: 'Something went wrong',
    dismissError: 'Dismiss',
    registerTitle: 'Register a project',
    registerHint:
        'Add an absolute folder path. AgentUndo protects the changes agents make inside it; the folder itself is never modified by registration.',
    rootLabel: 'Project folder',
    rootPlaceholder: '/Users/you/Projects/app',
    nameLabel: 'Display name (optional)',
    namePlaceholder: 'Derived from the folder name when left empty',
    rootRequired: 'Enter the absolute path of the project folder.',
    rootNotAbsolute:
        'The project folder must be an absolute path, for example /Users/you/Projects/app.',
    register: 'Register project',
    registering: 'Registering…',
    refresh: 'Refresh',
    listTitle: 'Registered projects',
    listCount: 'registered',
    loading: 'Loading projects…',
    loadFailedHint: 'The project registry could not be read, so no projects are shown.',
    emptyTitle: 'No projects are registered yet.',
    emptyHint:
        'Register a folder above to start protecting it. Nothing is written into the folder when you register it.',
    noProjects:
        'No projects are registered yet. Register a project in the Projects screen, then refresh.',
    registeredAt: 'Registered',
    remove: 'Remove from registry',
    removeDialogTitle: 'Remove this project from the registry?',
    removeDialogLead:
        'Only the AgentUndo registry entry is removed. The project folder and all of its files stay exactly as they are — nothing is deleted, moved or changed.',
    removeDialogDetail:
        'The recorded history (sessions, change sets and recovery operations) is preserved. Adding the same folder again restores this project together with its history.',
    removeConfirm: 'Remove from registry',
    removeCancel: 'Keep project',
    removing: 'Removing…',
    noticeRegistered: 'Project registered.',
    noticeRestored: 'Project restored with its existing identifier and history.',
    noticeRemoved: 'Project removed from the registry. Its folder, files and history are untouched.',
    noticeAlreadyRemoved: 'This project was already removed from the registry; nothing was changed.',
    browserPreviewNote:
        'The desktop backend is not attached; the project registry cannot be read or changed from a browser preview.',
    selectedBadge: 'Selected',
    detailTitle: 'Project details',
    detailHint: 'Select a project in the list to inspect its registry entry and recovery readiness.',
    detailRegistryTitle: 'Registry',
    detailName: 'Name',
    detailRoot: 'Root folder',
    detailUpdatedAt: 'Updated',
    detailRecoveryTitle: 'Recovery readiness',
    detailLatest: 'Latest operation',
    detailEmpty: 'No recovery operations have been recorded for this project yet.',
    detailHistoryTitle: 'Recent recovery operations',
    detailLoading: 'Loading recovery readiness…',
    detailErrorTitle: 'Recovery readiness could not be read',
    detailRetry: 'Retry',
    detailLockWarning:
        'Another recovery run holds this project lock. The figures and history below may change until it finishes.',
    overviewTitle: 'At a glance',
    overviewCount: 'Registered projects',
    overviewNewest: 'Newest registration',
    overviewReadiness: 'Selected recovery journal',
    overviewNone: 'No selection',
    overviewNoJournal: 'Not inspected yet',
    stateClear: 'No active lock',
    stateLocked: 'Lock held',
    statePending: 'Reading readiness',
    stateUnknown: 'Not inspected',
    searchLabel: 'Search projects',
    searchPlaceholder: 'Filter by name or folder path',
    searchClear: 'Clear search',
    searchResults: 'Matching',
    searchEmpty: 'No registered project matches this search.',
    registryUpdated: 'Registry updated',
    chartTitle: 'Recovery journal breakdown',
    chartHint: 'Counters of the selected project, read from its recovery journal.',
    chartUnavailable: 'No journal was read for the selected project.',
    chartFooter: 'An active run can change these counts until it finishes.',
};
