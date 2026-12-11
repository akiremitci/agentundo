/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AppLayout.tsx
 * Author: Ahmet Kiremitci
 * Description: Application shell combining the sidebar, header and routed content
 */

import { useEffect, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';

import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import { readSidebarCollapsed, writeSidebarCollapsed } from '../lib/sidebar';
import { AppRoutes } from '../routes';
import { findActiveSection, SECTIONS } from '../sections';
import { AppHeader } from './AppHeader';
import { SidebarNav } from './SidebarNav';

/** Renders the persistent shell around the routed section pages. */
export function AppLayout() {
    const { t, locale } = useI18n();
    const location = useLocation();
    const navigate = useNavigate();
    const section = findActiveSection(location.pathname);
    const [sidebarCollapsed, setSidebarCollapsed] = useState(readSidebarCollapsed);

    useEffect(() => {
        writeSidebarCollapsed(sidebarCollapsed);
    }, [sidebarCollapsed]);

    useEffect(() => {
        // Updates the webview document title only. The native window title is
        // owned by the desktop shell and stays as configured in
        // `src-tauri/tauri.conf.json`; syncing the two is out of scope here.
        document.title = `${t(section.titleKey)} · ${t('app.name')}`;
    }, [section, t]);

    // The tray menu is native, so it cannot read the interface language. The
    // locale is mirrored to the backend here, which keeps the menu in the same
    // language as the window even before the user opens Settings.
    useEffect(() => {
        if (!isTauriRuntime()) {
            return;
        }
        void ipc.desktopSetLocale(locale).catch(() => {
            // A missing bridge must not break the shell; the UI locale stands.
        });
    }, [locale]);

    // The native tray can ask the window to open a page. The page never sends
    // this event itself, so an unknown payload is ignored rather than guessed.
    useEffect(() => {
        if (!isTauriRuntime()) {
            return;
        }
        let stop: (() => void) | undefined;
        let cancelled = false;
        void import('@tauri-apps/api/event')
            .then(({ listen }) =>
                listen<string>('agentundo://navigate', (event) => {
                    if (event.payload === 'settings') {
                        navigate(SECTIONS.settings.path);
                    }
                }),
            )
            .then((unlisten) => {
                if (cancelled) {
                    unlisten();
                } else {
                    stop = unlisten;
                }
            })
            .catch(() => {
                // A missing event bridge must not break the application shell.
            });
        return () => {
            cancelled = true;
            stop?.();
        };
    }, [navigate]);

    return (
        <div className="app-shell" data-sidebar={sidebarCollapsed ? 'collapsed' : 'expanded'}>
            <AppHeader />
            <div className="app-body">
                <SidebarNav
                    collapsed={sidebarCollapsed}
                    onToggle={() => setSidebarCollapsed((current) => !current)}
                />
                <main className="app-content" id="main-content">
                    <div className="app-content__inner">
                        <AppRoutes />
                    </div>
                </main>
            </div>
        </div>
    );
}
