/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: SidebarNav.tsx
 * Author: Ahmet Kiremitci
 * Description: Grouped, collapsible application navigation with the real logo
 */

import { NavLink } from 'react-router-dom';

import logoUrl from '../assets/logo.png';
import { useI18n } from '../i18n';
import { SECTION_GROUPS, SECTIONS } from '../sections';
import { IconPanelLeft } from './icons';
import { AppVersionBadge } from './AppVersionBadge';
import { Button, Tooltip } from './ui';

/** Props of {@link SidebarNav}. */
export interface SidebarNavProps {
    /** Whether the rail is collapsed to icons only. */
    collapsed: boolean;
    /** Toggles the collapsed state; owned by the application layout. */
    onToggle: () => void;
}

/**
 * The primary navigation.
 *
 * Expanded, it shows the logo, four captioned groups, an icon and a label per
 * section, and the collapse control. Collapsed, it keeps only the logo and the
 * icons; the label stays in the accessibility tree (it is faded out, not
 * removed) and a tooltip repeats it visually on hover and focus. The footer
 * carries the collapse control and the shell version.
 */
export function SidebarNav({ collapsed, onToggle }: SidebarNavProps) {
    const { t } = useI18n();
    const toggleLabel = t(collapsed ? 'shell.expandSidebar' : 'shell.collapseSidebar');

    return (
        <aside className="app-sidebar" data-collapsed={collapsed ? 'true' : 'false'}>
            <div className="app-brand">
                <img
                    className="app-brand__logo"
                    src={logoUrl}
                    width={26}
                    height={26}
                    alt=""
                    draggable={false}
                />
                <div className="app-brand__text">
                    <span className="app-brand__name">{t('app.name')}</span>
                    <span className="app-brand__slogan">{t('app.slogan')}</span>
                </div>
            </div>

            <nav className="app-nav" aria-label={t('common.mainNavigationLabel')}>
                {SECTION_GROUPS.map((group) => {
                    const captionId = `nav-group-${group.id}`;

                    return (
                        <div className="app-nav__group" key={group.id}>
                            <p className="app-nav__caption" id={captionId}>
                                {t(group.labelKey)}
                            </p>
                            <ul className="app-nav__list" aria-labelledby={captionId}>
                                {group.sections.map((sectionId) => {
                                    const section = SECTIONS[sectionId];
                                    const label = t(section.labelKey);
                                    const Icon = section.icon;

                                    return (
                                        <li key={section.id}>
                                            <Tooltip
                                                content={label}
                                                placement="right"
                                                disabled={!collapsed}
                                                className="app-nav__tooltip"
                                            >
                                                <NavLink
                                                    to={section.path}
                                                    end={section.path === '/'}
                                                    className={({ isActive }) =>
                                                        isActive
                                                            ? 'app-nav__link app-nav__link--active'
                                                            : 'app-nav__link'
                                                    }
                                                >
                                                    <span className="app-nav__icon">
                                                        <Icon size={18} />
                                                    </span>
                                                    <span className="app-nav__text">
                                                        <span className="app-nav__text-inner">
                                                            {label}
                                                        </span>
                                                    </span>
                                                </NavLink>
                                            </Tooltip>
                                        </li>
                                    );
                                })}
                            </ul>
                        </div>
                    );
                })}
            </nav>

            <footer className="app-sidebar__footer">
                <Tooltip content={toggleLabel} placement="right" disabled={!collapsed}>
                    <Button
                        variant="ghost"
                        size="sm"
                        fullWidth
                        icon={<IconPanelLeft size={16} />}
                        aria-label={toggleLabel}
                        title={toggleLabel}
                        aria-expanded={!collapsed}
                        onClick={onToggle}
                    >
                        {collapsed ? null : toggleLabel}
                    </Button>
                </Tooltip>
                {collapsed ? null : (
                    <p className="app-sidebar__tagline">{t('footer.slogan')}</p>
                )}
                <AppVersionBadge />
            </footer>
        </aside>
    );
}
