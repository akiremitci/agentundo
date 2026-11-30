/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: sections.ts
 * Author: Ahmet Kiremitci
 * Description: English strings for the page titles and descriptions
 */

export const sections = {
    live: {
        title: 'AI Command Center',
        description:
            'A live view of AI tools, agents, models and recovery events recorded on this machine.',
    },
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
};
