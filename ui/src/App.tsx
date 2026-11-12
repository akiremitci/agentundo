/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: App.tsx
 * Author: Ahmet Kiremitci
 * Description: Root component composing the providers and the application router
 */

import { HashRouter } from 'react-router-dom';

import { AppLayout } from './components/AppLayout';
import { I18nProvider } from './i18n';
import { ThemeProvider } from './theme/ThemeProvider';

/**
 * Root component.
 *
 * A hash router is used because the desktop shell serves the bundle from a
 * custom protocol where path-based navigation would require extra rewriting;
 * the hash router also keeps plain-browser development working unchanged.
 */
export function App() {
    return (
        <ThemeProvider>
            <I18nProvider>
                <HashRouter>
                    <AppLayout />
                </HashRouter>
            </I18nProvider>
        </ThemeProvider>
    );
}
