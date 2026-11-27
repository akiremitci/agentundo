/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: routes.tsx
 * Author: Ahmet Kiremitci
 * Description: Route table wiring the nine sections to their placeholder pages
 */

import type { ReactElement } from 'react';
import { Navigate, Route, Routes } from 'react-router-dom';

import { ActivityHistoryPage } from './pages/ActivityHistoryPage';
import { AiProvidersPage } from './pages/AiProvidersPage';
import { AiReviewPage } from './pages/AiReviewPage';
import { CodeImprovementPage } from './pages/CodeImprovementPage';
import { DashboardPage } from './pages/DashboardPage';
import { LiveMonitoringPage } from './pages/LiveMonitoringPage';
import { ProjectsPage } from './pages/ProjectsPage';
import { RecoveryPage } from './pages/RecoveryPage';
import { SettingsPage } from './pages/SettingsPage';
import { StandardsCompliancePage } from './pages/StandardsCompliancePage';
import { SECTIONS, SECTION_LIST, type SectionId, type SectionMeta } from './sections';

/** A section plus the element rendered for it. */
export interface SectionRoute extends SectionMeta {
    /** Page element mounted at the section path. */
    element: ReactElement;
}

const PAGE_BY_SECTION: Readonly<Record<SectionId, ReactElement>> = {
    dashboard: <DashboardPage />,
    live: <LiveMonitoringPage />,
    projects: <ProjectsPage />,
    activity: <ActivityHistoryPage />,
    recovery: <RecoveryPage />,
    review: <AiReviewPage />,
    improvement: <CodeImprovementPage />,
    standards: <StandardsCompliancePage />,
    providers: <AiProvidersPage />,
    settings: <SettingsPage />,
};

/** Complete route table in sidebar order. */
export const SECTION_ROUTES: readonly SectionRoute[] = SECTION_LIST.map((section) => ({
    ...section,
    element: PAGE_BY_SECTION[section.id],
}));

/** Router outlet for the application shell. */
export function AppRoutes() {
    return (
        <Routes>
            {SECTION_ROUTES.map((route) => (
                <Route key={route.id} path={route.path} element={route.element} />
            ))}
            <Route path="*" element={<Navigate to={SECTIONS.dashboard.path} replace />} />
        </Routes>
    );
}
