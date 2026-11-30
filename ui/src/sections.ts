/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: sections.ts
 * Author: Ahmet Kiremitci
 * Description: Single source of truth for the ten application sections and their groups
 */

import type { ComponentType } from 'react';

import {
    IconActivity,
    IconDashboard,
    IconHistory,
    IconImprovement,
    IconProjects,
    IconProviders,
    IconRecovery,
    IconReview,
    IconSettings,
    IconStandards,
    type IconProps,
} from './components/icons';
import type { TranslationKey } from './i18n';

/** Stable identifiers of the ten areas of the application. */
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
    /** Glyph used by the sidebar and available to any screen. */
    icon: ComponentType<IconProps>;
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
 * Section metadata. Keeping paths, translation keys and glyphs in one place
 * guarantees that the sidebar, the router and the page headings can never drift
 * apart.
 */
export const SECTIONS: Readonly<Record<SectionId, SectionMeta>> = {
    dashboard: {
        id: 'dashboard',
        path: '/',
        labelKey: 'nav.dashboard',
        titleKey: 'sections.dashboard.title',
        descriptionKey: 'sections.dashboard.description',
        icon: IconDashboard,
    },
    live: {
        id: 'live',
        path: '/live',
        labelKey: 'nav.live',
        titleKey: 'sections.live.title',
        descriptionKey: 'sections.live.description',
        icon: IconActivity,
    },
    projects: {
        id: 'projects',
        path: '/projects',
        labelKey: 'nav.projects',
        titleKey: 'sections.projects.title',
        descriptionKey: 'sections.projects.description',
        icon: IconProjects,
    },
    activity: {
        id: 'activity',
        path: '/activity',
        labelKey: 'nav.activity',
        titleKey: 'sections.activity.title',
        descriptionKey: 'sections.activity.description',
        icon: IconHistory,
    },
    recovery: {
        id: 'recovery',
        path: '/recovery',
        labelKey: 'nav.recovery',
        titleKey: 'sections.recovery.title',
        descriptionKey: 'sections.recovery.description',
        icon: IconRecovery,
    },
    review: {
        id: 'review',
        path: '/review',
        labelKey: 'nav.review',
        titleKey: 'sections.review.title',
        descriptionKey: 'sections.review.description',
        icon: IconReview,
    },
    improvement: {
        id: 'improvement',
        path: '/improvement',
        labelKey: 'nav.improvement',
        titleKey: 'sections.improvement.title',
        descriptionKey: 'sections.improvement.description',
        icon: IconImprovement,
    },
    standards: {
        id: 'standards',
        path: '/standards',
        labelKey: 'nav.standards',
        titleKey: 'sections.standards.title',
        descriptionKey: 'sections.standards.description',
        icon: IconStandards,
    },
    providers: {
        id: 'providers',
        path: '/providers',
        labelKey: 'nav.providers',
        titleKey: 'sections.providers.title',
        descriptionKey: 'sections.providers.description',
        icon: IconProviders,
    },
    settings: {
        id: 'settings',
        path: '/settings',
        labelKey: 'nav.settings',
        titleKey: 'sections.settings.title',
        descriptionKey: 'sections.settings.description',
        icon: IconSettings,
    },
};

/** Sections in display order. */
export const SECTION_LIST: readonly SectionMeta[] = SECTION_ORDER.map((id) => SECTIONS[id]);

/** Stable identifiers of the four navigation groups. */
export type SectionGroupId = 'overview' | 'tracking' | 'intelligence' | 'system';

/** One caption plus the sections it contains. */
export interface SectionGroup {
    /** Stable group identifier. */
    id: SectionGroupId;
    /** Caption translation key shown when the sidebar is expanded. */
    labelKey: TranslationKey;
    /** Sections of the group, in display order. */
    sections: readonly SectionId[];
}

/**
 * Navigation groups, ordered by the question they answer.
 *
 * - Overview: what is happening right now.
 * - Tracking: what changed, and how to undo it.
 * - Intelligence: what the optional AI features concluded or propose.
 * - System: where the application gets its models and how it is configured.
 *
 * The grouping is presentational only: `SECTION_ORDER`, paths and routes stay
 * exactly as they were, so the navigation contract is unchanged.
 */
export const SECTION_GROUPS: readonly SectionGroup[] = [
    {
        id: 'overview',
        labelKey: 'nav.groups.overview',
        sections: ['dashboard', 'live'],
    },
    {
        id: 'tracking',
        labelKey: 'nav.groups.tracking',
        sections: ['projects', 'activity', 'recovery'],
    },
    {
        id: 'intelligence',
        labelKey: 'nav.groups.intelligence',
        sections: ['review', 'improvement', 'standards'],
    },
    {
        id: 'system',
        labelKey: 'nav.groups.system',
        sections: ['providers', 'settings'],
    },
];

/** Resolves the section that owns `pathname`, defaulting to the dashboard. */
export function findActiveSection(pathname: string): SectionMeta {
    const match = SECTION_LIST.find((section) =>
        section.path === '/' ? pathname === '/' : pathname.startsWith(section.path),
    );
    return match ?? SECTIONS.dashboard;
}

/** Resolves the navigation group that contains `sectionId`. */
export function findSectionGroup(sectionId: SectionId): SectionGroup {
    const match = SECTION_GROUPS.find((group) => group.sections.includes(sectionId));
    return match ?? SECTION_GROUPS[0]!;
}
