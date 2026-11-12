/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AppHeader.tsx
 * Author: Ahmet Kiremitci
 * Description: Top bar with the active section title and global controls
 */

import { useLocation } from 'react-router-dom';

import { useI18n } from '../i18n';
import { findActiveSection } from '../sections';
import { LanguageSwitcher } from './LanguageSwitcher';
import { ThemeToggle } from './ThemeToggle';

/** Renders the active section title plus the theme and language controls. */
export function AppHeader() {
    const { t } = useI18n();
    const location = useLocation();
    const section = findActiveSection(location.pathname);

    return (
        <header className="app-header">
            <div>
                <div className="app-header__title">{t(section.titleKey)}</div>
                <div className="app-header__subtitle">{t('footer.phase')}</div>
            </div>
            <div className="app-header__controls">
                <LanguageSwitcher />
                <ThemeToggle />
            </div>
        </header>
    );
}
