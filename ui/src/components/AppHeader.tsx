/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AppHeader.tsx
 * Author: Ahmet Kiremitci
 * Description: Top bar with the active section context and global controls
 */

import { useLocation } from 'react-router-dom';

import { useI18n } from '../i18n';
import { findActiveSection, findSectionGroup } from '../sections';
import { LanguageSwitcher } from './LanguageSwitcher';
import { ThemeToggle } from './ThemeToggle';

/**
 * Renders the active section context plus the language and theme controls.
 *
 * The title here is deliberately not a heading: each screen owns its single
 * level-1 heading, and the header only states where the user is.
 */
export function AppHeader() {
    const { t } = useI18n();
    const location = useLocation();
    const section = findActiveSection(location.pathname);
    const group = findSectionGroup(section.id);

    return (
        <header className="app-header">
            <div className="app-header__titles">
                <span className="app-header__eyebrow">{t(group.labelKey)}</span>
                <span className="app-header__title">{t(section.titleKey)}</span>
            </div>
            <div className="app-header__controls">
                <LanguageSwitcher />
                <ThemeToggle />
            </div>
        </header>
    );
}
