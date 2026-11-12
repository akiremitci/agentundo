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
                'Adjust the theme, the interface language, the data directory and the safety preferences.',
        },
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
    },
    footer: {
        phase: 'Phase 1 · Foundation',
        slogan: 'Snapshots and recovery stay local to your machine.',
    },
};

/** Canonical translation shape shared by every locale. */
export type Translations = typeof en;
