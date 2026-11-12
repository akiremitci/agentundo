/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: SidebarNav.tsx
 * Author: Ahmet Kiremitci
 * Description: Brand block and nine-section navigation sidebar
 */

import { NavLink } from 'react-router-dom';

import { useI18n } from '../i18n';
import { SECTION_LIST } from '../sections';

/** Renders the application brand and the primary section navigation. */
export function SidebarNav() {
    const { t } = useI18n();

    return (
        <aside className="app-sidebar">
            <div className="app-brand">
                <span className="app-brand__mark" aria-hidden="true">
                    AU
                </span>
                <div className="app-brand__text">
                    <span className="app-brand__name">{t('app.name')}</span>
                    <span className="app-brand__slogan">{t('app.slogan')}</span>
                </div>
            </div>

            <nav className="nav" aria-label={t('common.mainNavigationLabel')}>
                <span className="nav__label">{t('nav.label')}</span>
                <ul className="nav__list">
                    {SECTION_LIST.map((section, index) => (
                        <li key={section.id}>
                            <NavLink
                                to={section.path}
                                end={section.path === '/'}
                                className={({ isActive }) =>
                                    isActive ? 'nav__link nav__link--active' : 'nav__link'
                                }
                            >
                                <span className="nav__index" aria-hidden="true">
                                    {String(index + 1).padStart(2, '0')}
                                </span>
                                <span>{t(section.labelKey)}</span>
                            </NavLink>
                        </li>
                    ))}
                </ul>
            </nav>

            <footer className="app-sidebar__footer">
                <p>{t('footer.phase')}</p>
                <p>{t('footer.slogan')}</p>
            </footer>
        </aside>
    );
}
