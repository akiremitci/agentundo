/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: en.ts
 * Author: Ahmet Kiremitci
 * Description: English translation dictionary and canonical translation shape
 */

/**
 * English is the canonical dictionary: every locale must provide the same keys,
 * because `Translations` is derived from this object.
 */
export const en = {
    app: {
        name: 'AgentUndo',
        slogan: 'The Independent Safety Layer for AI Coding Agents',
    },
    nav: {
        label: 'Sections',
        dashboard: 'Dashboard',
        projects: 'Projects',
        activity: 'Activity History',
        recovery: 'Recovery',
        review: 'AI Review',
        improvement: 'Code Improvement',
        standards: 'Standards Compliance',
        providers: 'AI Providers',
        settings: 'Settings',
    },
    sections: {
        dashboard: {
            title: 'Dashboard',
            description:
                'A single overview of your monitored projects, recent agent activity and recovery readiness.',
        },
        projects: {
            title: 'Projects',
            description:
                'Register local repositories and review the project registry that AgentUndo protects.',
        },
        activity: {
            title: 'Activity History',
            description:
                'Browse every tracked agent operation and the files it changed, in chronological order.',
        },
        recovery: {
            title: 'Recovery',
            description:
                'Capture snapshots, preview restores with a dry run and verify the result before applying it.',
        },
        review: {
            title: 'AI Review',
            description:
                'Read automated reviews of agent changes. AI usage stays optional and always requires your consent.',
        },
        improvement: {
            title: 'Code Improvement',
            description:
                'Inspect scoped improvement proposals and decide which of them to apply to the codebase.',
        },
        standards: {
            title: 'Standards Compliance',
            description:
                'Check that a project follows the AgentUndo development standards and see where it deviates.',
        },
        providers: {
            title: 'AI Providers',
            description:
                'Configure local and free AI providers. No provider is contacted without explicit permission.',
        },
        settings: {
            title: 'Settings',
            description:
                'Adjust the theme and the interface language, inspect the data directory and review the safety safeguards.',
        },
            eyebrow: 'Standards',
            scan: 'Scan',
            scanning: 'Scanning…',
            refresh: 'Refresh',
            refreshing: 'Refreshing…',
            browserPreviewNote:
                'The desktop backend is not attached; standards scan results are preview values.',
            projectTitle: 'Project',
            projectHint: 'Choose a registered project to scan.',
            summaryTitle: 'Summary',
            scannedFiles: 'Files inspected',
            skippedFiles: 'Files skipped',
            errors: 'Errors',
            warnings: 'Warnings',
            truncated: 'Report truncated by limit',
            noFindings: 'No deviations found.',
            findingsTitle: 'Findings',
            findingsEmpty: 'The scan found no deviations for the selected project.',
            ruleCatalogTitle: 'Rule catalogue',
            ruleCatalogHint:
                'The four rules below are the default profile shipped with AgentUndo. No overall compliance score is shown; a percentage over an incomplete rule set would overstate what was checked.',
            rulesNotChecked:
                'The following AgentUndo standards are not checked by this scan: commit message format (Conventional Commits), language rules, file headers on auto-generated files, and ownership/migration rules.',
            scanErrorTitle: 'Standards scan could not be read',
            retry: 'Retry',
        },
    settings: {
        eyebrow: 'Preferences',
        refresh: 'Refresh',
        refreshing: 'Refreshing…',
        browserPreviewNote:
            'The desktop backend is not attached; version and data directory details are preview values.',
        themeTitle: 'Color theme',
        themeLegend: 'Choose a theme',
        themeHint:
            'Applies immediately, here and in the header toggle, and is stored on this machine.',
        languageTitle: 'Interface language',
        languageLegend: 'Choose a language',
        languageHint:
            'Applies immediately, here and in the header switcher, and is stored on this machine.',
        appInfoTitle: 'Application information',
        appInfoLoading: 'Loading application information…',
        appInfoErrorTitle: 'Application information could not be read',
        productName: 'Product',
        version: 'Version',
        tauriVersion: 'Tauri runtime',
        tauriUnavailable: 'Not reported',
        dataTitle: 'Data directory',
        dataHint:
            'AgentUndo keeps its database and snapshots here. This screen only reports the location; it never creates or changes anything.',
        dataLoading: 'Resolving the data directory…',
        dataErrorTitle: 'The data directory could not be read',
        dataPath: 'Path',
        dataState: 'Status',
        dataPresent: 'Present',
        dataMissing: 'Missing',
        dataMissingHint:
            'The directory does not exist on disk. AgentUndo creates it the first time it stores data; opening this screen creates nothing.',
        retry: 'Retry',
        policyTitle: 'Safety safeguards',
        policyIntro:
            'Every apply goes through the same checks. No screen or preference in AgentUndo can switch them off.',
        policyConfirm:
            'Explicit confirmation: a plan is applied only after you confirm that you reviewed it.',
        policyFingerprint:
            'Fingerprint check: an apply is bound to the fingerprint of the plan you previewed and is refused when the plan changed in the meantime.',
        policyResolutions:
            'Per-file conflicts: each conflicted file is resolved on its own as keep current, restore anyway or abort.',
        policyFooter:
            'These safeguards are enforced by the backend, not by this screen. No setting, toggle or preference weakens them.',
    },
    standards: {
        eyebrow: 'Standards',
        scan: 'Scan',
        scanning: 'Scanning…',
        refresh: 'Refresh',
        refreshing: 'Refreshing…',
        browserPreviewNote:
            'The desktop backend is not attached; standards scan results are preview values.',
        projectTitle: 'Project',
        projectHint: 'Choose a registered project to scan.',
        summaryTitle: 'Summary',
        scannedFiles: 'Files inspected',
        skippedFiles: 'Files skipped',
        errors: 'Errors',
        warnings: 'Warnings',
        truncated: 'Report truncated by limit',
        noFindings: 'No deviations found.',
        findingsTitle: 'Findings',
        findingsEmpty: 'The scan found no deviations for the selected project.',
        ruleCatalogTitle: 'Rule catalogue',
        ruleCatalogHint:
            'The four rules below are the default profile shipped with AgentUndo. No overall compliance score is shown; a percentage over an incomplete rule set would overstate what was checked.',
        rulesNotChecked:
            'The following AgentUndo standards are not checked by this scan: commit message format (Conventional Commits), language rules, file headers on auto-generated files, and ownership/migration rules.',
        scanErrorTitle: 'Standards scan could not be read',
        retry: 'Retry',
    },
    dashboard: {
        eyebrow: 'Overview',
        refresh: 'Refresh',
        refreshing: 'Refreshing…',
        browserPreviewNote:
            'The desktop backend is not attached; the dashboard reads an empty preview instead of recorded data.',
        projectsTitle: 'Projects',
        projectsRegistered: 'registered',
        projectsListLabel: 'Registered projects',
        projectsLoading: 'Loading projects…',
        projectsErrorTitle: 'Projects could not be read',
        projectsEmpty: 'No projects are registered yet.',
        projectsEmptyHint:
            'Register a project to start protecting it. Its activity and recovery readiness then appear on this dashboard.',
        openProjects: 'Open Projects',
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
        openRecovery: 'Open Recovery',
        recoveryReadOnlyHint:
            'This screen only reads. Planning, applying and crash recovery stay on the Recovery screen.',
        retry: 'Retry',
    },
    projects: {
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
        loadFailedHint:
            'The project registry could not be read, so no projects are shown.',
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
        noticeRemoved:
            'Project removed from the registry. Its folder, files and history are untouched.',
        noticeAlreadyRemoved:
            'This project was already removed from the registry; nothing was changed.',
        browserPreviewNote:
            'The desktop backend is not attached; the project registry cannot be read or changed from a browser preview.',
        selectedBadge: 'Selected',
        detailTitle: 'Project details',
        detailHint:
            'Select a project in the list to inspect its registry entry and recovery readiness.',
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
    },
    activity: {
        eyebrow: 'Activity',
        errorTitle: 'Something went wrong',
        dismissError: 'Dismiss',
        browserPreviewNote:
            'The desktop backend is not attached; the activity history cannot be read from a browser preview.',
        filtersTitle: 'Filters',
        filtersHint:
            'Narrow the history by project, agent or part of a file path. Filters combine, and the list always starts from the newest operation.',
        projectLabel: 'Project',
        allProjects: 'All projects',
        agentLabel: 'Agent',
        allAgents: 'All agents',
        fileLabel: 'File',
        filePlaceholder: 'Part of a project-relative path, e.g. src/lib',
        filtersActive: 'Filters active',
        resetFilters: 'Reset filters',
        listTitle: 'Recorded operations',
        loading: 'Loading activity…',
        loadFailedHint: 'The activity history could not be read, so no operations are shown.',
        emptyTitle: 'No agent operation has been recorded yet.',
        emptyHint:
            'Agent operations appear here once they change files inside a registered project.',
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
        openInRecoveryHint:
            'Recovery opens with this project and session preselected. Review the plan there before anything is restored: this screen never writes.',
    },
    recovery: {
        eyebrow: 'Recovery',
        controlsTitle: 'Plan a recovery',
        controlsHint:
            'Preview a selective undo or redo against the recorded change sets, then apply it explicitly.',
        projectLabel: 'Project',
        projectPlaceholder: 'Select a project',
        scopeLabel: 'Scope',
        scopeProject: 'Project (latest change set)',
        scopeAgent: 'Agent',
        scopeSession: 'Session',
        scopeFile: 'File',
        scopeOperation: 'Operation',
        agentPlaceholder: 'Select an agent',
        sessionPlaceholder: 'Select a session',
        filePlaceholder: 'src/path/to/file.rs',
        operationPlaceholder: 'Operation id, e.g. 42',
        directionLabel: 'Direction',
        directionUndo: 'Undo',
        directionRedo: 'Redo',
        preview: 'Preview',
        previewing: 'Planning…',
        apply: 'Apply plan',
        applying: 'Applying…',
        refresh: 'Refresh',
        reload: 'Reload',
        noProjects:
            'No projects are registered yet. Register a project in the Projects screen, then refresh.',
        noAgents: 'No recorded agent sessions exist for this project.',
        noSessions: 'No recorded sessions exist for this project.',
        loading: 'Loading…',
        loadingProjects: 'Loading projects…',
        errorTitle: 'Something went wrong',
        projectsErrorTitle: 'Project list could not be read',
        projectErrorTitle: 'Project recovery data could not be read',
        dismissError: 'Dismiss',
        statusTitle: 'Journal status',
        statusPlanned: 'Planned',
        statusApplying: 'Applying',
        statusApplied: 'Applied',
        statusFailed: 'Failed',
        statusRolledBack: 'Rolled back',
        statusTotal: 'Total',
        lockHeld: 'Project locked',
        lockFree: 'Project unlocked',
        lockHolder: 'Lock holder',
        lockHeldFor: 'held for',
        lockHolderUnknown: 'The project lock is present but its holder cannot be identified.',
        lockStale: 'The project lock is stale and the next recovery run will take it over.',
        lockStaleOwnerDead:
            'The process holding the project lock is gone; the next recovery run will take the lock over.',
        planTitle: 'Plan preview',
        planSummary: 'Summary',
        planFingerprint: 'Fingerprint',
        planChangeSets: 'Change sets',
        planActionable: 'Actionable files',
        planIdempotent: 'Already at target',
        planEmpty: 'No files are in scope for this plan.',
        planEmptyHint:
            'Pick another scope or record an agent change set, then preview again.',
        filesTitle: 'Files',
        selectedFile: 'Selected file',
        selectFileHint: 'Select a file to read its diff preview.',
        fileIdempotent: 'Already at target',
        fileConflict: 'Conflict',
        fileClean: 'Clean',
        fileNoPreview: 'No diff preview is available for this file.',
        modeLabel: 'Mode',
        modeHint:
            'Permission bits written to the restored file. Setuid, setgid and sticky bits are not restored.',
        modeLegacy: 'legacy',
        modeLegacyHint:
            'No permission bits were recorded for this change: an existing file keeps its current bits, and an absent file is created with the private default 0600 (0700 for a directory).',
        diffTitle: 'Diff preview',
        actionRestore: 'Restore',
        actionDelete: 'Delete',
        actionKeepCurrent: 'Keep current',
        actionRestoreAnyway: 'Restore anyway',
        conflictsTitle: 'Conflict resolution',
        conflictsHint:
            'Keeping the current content skips the conflicted file. Restore anyway overwrites it after a safety snapshot is stored.',
        conflictsGlobalHint:
            'Each conflicted file is resolved on its own; a safety snapshot is taken only for the files you choose to restore anyway.',
        conflictKeepCurrent: 'Keep current content (skip)',
        conflictRestoreAnyway: 'Restore the recorded content anyway',
        conflictAbort: 'Abort the operation',
        safetyAck:
            'I understand a safety snapshot of the current content will be taken before it is overwritten.',
        confirmApply: 'I reviewed this plan and want to apply it.',
        applyDisabledHint: 'Preview a plan and confirm it before applying.',
        abortSelectedHint:
            'A conflict is set to abort. Choose keep current or restore anyway, then preview again.',
        stalePlanTitle: 'The reviewed plan is stale',
        stalePlanMessage:
            'The plan changed since it was reviewed, so nothing was applied. Preview the plan again and review the new result before applying.',
        outcomeTitle: 'Apply outcome',
        outcomeResult: 'Result',
        outcomeOperation: 'Operation',
        outcomeMessage: 'Message',
        outcomeNoOperation: 'No journal operation was created.',
        outcomeNoFiles: 'No file was changed or skipped.',
        outcomeSkippedHint:
            'The file was already at its target state or your resolution skipped it.',
        outcomeApplied: 'Applied',
        outcomeSkipped: 'Skipped',
        outcomeConflict: 'Conflict',
        outcomeRolledBack: 'Rolled back',
        outcomeFailed: 'Failed',
        safetySnapshotsTitle: 'Safety snapshots',
        safetySnapshotsNone: 'No safety snapshots were needed.',
        historyTitle: 'Recovery history',
        historyEmpty: 'No recovery operations have been journaled for this project yet.',
        historyLoadFailed:
            'The recovery history could not be read, so no operations are shown.',
        historyId: 'ID',
        historyKind: 'Kind',
        historyStatus: 'Status',
        historyFiles: 'Files',
        historyCreated: 'Created',
        historyFinished: 'Finished',
        historyError: 'Error',
        kindUndo: 'Undo',
        kindRedo: 'Redo',
        crashTitle: 'Crash recovery',
        crashHint:
            'Reconciles journal operations that were interrupted while applying. No file is written by this check.',
        crashRecover: 'Run crash recovery',
        crashRecovering: 'Reconciling…',
        crashEmpty: 'No interrupted operations were found.',
        crashRecovered: 'reconciled operation(s)',
        scopeResolved: 'Resolved scope',
        handOverDropped:
            'The project handed over by another screen is not registered here, so the hand-over was cleared. Choose a project and scope, then preview a plan.',
        browserPreviewNote:
            'The desktop backend is not attached; the screen is running with preview data.',
    },
    common: {
        placeholderTitle: 'Coming in a later phase',
        placeholderNote:
            'This screen is part of the Phase 1 navigation skeleton. Its functionality arrives in a later phase.',
        routeLabel: 'Route',
        statusLabel: 'Status',
        statusScaffolded: 'Scaffolded',
        language: 'Language',
        theme: 'Theme',
        themeLight: 'Light',
        themeDark: 'Dark',
        themeToggleLabel: 'Toggle color theme',
        mainNavigationLabel: 'Main navigation',
        line: 'line {line}',
    },
    footer: {
        phase: 'Phase 1 · Foundation',
        slogan: 'Snapshots and recovery stay local to your machine.',
    },
};

/** Canonical translation shape shared by every locale. */
export type Translations = typeof en;
