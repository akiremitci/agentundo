/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: sections.ts
 * Author: Ahmet Kiremitci
 * Description: Single source of truth for the nine application sections
 */

import type { TranslationKey } from './i18n';

/** Stable identifiers of the nine areas of the application. */
export type SectionId =
    | 'dashboard'
    | 'live'
    | 'projects'
    | 'activity'
    | 'recovery'
    | 'review'
    | 'improvement'
    | 'standards'
    | 'providers'
    | 'settings';

/** Routing and translation metadata of one section. */
export interface SectionMeta {
    /** Stable section identifier. */
    id: SectionId;
    /** Route path used by the router and the sidebar. */
    path: string;
    /** Sidebar label translation key. */
    labelKey: TranslationKey;
    /** Page heading translation key. */
    titleKey: TranslationKey;
    /** Page description translation key. */
    descriptionKey: TranslationKey;
}

/** Display order of the sidebar, which mirrors the product navigation order. */
export const SECTION_ORDER: readonly SectionId[] = [
    'dashboard',
    'live',
    'projects',
    'activity',
    'recovery',
    'review',
    'improvement',
    'standards',
    'providers',
    'settings',
];

/**
 * Section metadata. Keeping paths and translation keys in one place guarantees
 * that the sidebar, the router and the page headings can never drift apart.
 */
export const SECTIONS: Readonly<Record<SectionId, SectionMeta>> = {
    dashboard: {
        id: 'dashboard',
        path: '/',
        labelKey: 'nav.dashboard',
        titleKey: 'sections.dashboard.title',
        descriptionKey: 'sections.dashboard.description',
    },
    live: {
        id: 'live',
        path: '/live',
        labelKey: 'nav.live',
        titleKey: 'sections.live.title',
        descriptionKey: 'sections.live.description',
    },
    projects: {
        id: 'projects',
        path: '/projects',
        labelKey: 'nav.projects',
        titleKey: 'sections.projects.title',
        descriptionKey: 'sections.projects.description',
    },
    activity: {
        id: 'activity',
        path: '/activity',
        labelKey: 'nav.activity',
        titleKey: 'sections.activity.title',
        descriptionKey: 'sections.activity.description',
    },
    recovery: {
        id: 'recovery',
        path: '/recovery',
        labelKey: 'nav.recovery',
        titleKey: 'sections.recovery.title',
        descriptionKey: 'sections.recovery.description',
    },
    review: {
        id: 'review',
        path: '/review',
        labelKey: 'nav.review',
        titleKey: 'sections.review.title',
        descriptionKey: 'sections.review.description',
    },
    improvement: {
        id: 'improvement',
        path: '/improvement',
        labelKey: 'nav.improvement',
        titleKey: 'sections.improvement.title',
        descriptionKey: 'sections.improvement.description',
    },
    standards: {
        id: 'standards',
        path: '/standards',
        labelKey: 'nav.standards',
        titleKey: 'sections.standards.title',
        descriptionKey: 'sections.standards.description',
    },
    providers: {
        id: 'providers',
        path: '/providers',
        labelKey: 'nav.providers',
        titleKey: 'sections.providers.title',
        descriptionKey: 'sections.providers.description',
    },
    settings: {
        id: 'settings',
        path: '/settings',
        labelKey: 'nav.settings',
        titleKey: 'sections.settings.title',
        descriptionKey: 'sections.settings.description',
    },
};

/** Sections in display order. */
export const SECTION_LIST: readonly SectionMeta[] = SECTION_ORDER.map((id) => SECTIONS[id]);

/** Resolves the section that owns `pathname`, defaulting to the dashboard. */
export function findActiveSection(pathname: string): SectionMeta {
    const match = SECTION_LIST.find((section) =>
        section.path === '/' ? pathname === '/' : pathname.startsWith(section.path),
    );
    return match ?? SECTIONS.dashboard;
}
