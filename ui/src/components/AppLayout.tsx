/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AppLayout.tsx
 * Author: Ahmet Kiremitci
 * Description: Application shell combining the sidebar, header and routed content
 */

import { useEffect } from 'react';
import { useLocation } from 'react-router-dom';

import { useI18n } from '../i18n';
import { AppRoutes } from '../routes';
import { findActiveSection } from '../sections';
import { AppHeader } from './AppHeader';
import { SidebarNav } from './SidebarNav';

/** Renders the persistent shell around the routed section pages. */
export function AppLayout() {
    const { t } = useI18n();
    const location = useLocation();
    const section = findActiveSection(location.pathname);

    useEffect(() => {
        // Updates the webview document title only. The native window title is
        // owned by the desktop shell and stays as configured in
        // `src-tauri/tauri.conf.json`; syncing the two is out of scope here.
        document.title = `${t(section.titleKey)} · ${t('app.name')}`;
    }, [section, t]);

    return (
        <div className="app-shell">
            <SidebarNav />
            <div className="app-main">
                <AppHeader />
                <main className="app-content" id="main-content">
                    <AppRoutes />
                </main>
            </div>
        </div>
    );
}
