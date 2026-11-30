/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ThemeToggle.tsx
 * Author: Ahmet Kiremitci
 * Description: Icon button that switches between the light and dark theme
 */

import { useI18n } from '../i18n';
import { useTheme } from '../theme/ThemeProvider';
import { IconMoon, IconSun } from './icons';
import { Button } from './ui';

/**
 * Switches the interface colour theme.
 *
 * The glyph shows the active theme and `aria-pressed` states it for assistive
 * technology; the label is translated.
 */
export function ThemeToggle() {
    const { t } = useI18n();
    const { theme, toggleTheme } = useTheme();
    const isDark = theme === 'dark';
    const stateLabel = isDark ? t('common.themeDark') : t('common.themeLight');

    return (
        <Button
            variant="ghost"
            size="sm"
            onClick={toggleTheme}
            aria-pressed={isDark}
            aria-label={t('common.themeToggleLabel')}
            title={`${t('common.theme')}: ${stateLabel}`}
            icon={isDark ? <IconMoon size={16} /> : <IconSun size={16} />}
        >
            {/* The glyph alone does not name the current state, so the state is
                spelled out for assistive technology and for tests. */}
            <span className="sr-only">{`${t('common.theme')}: ${stateLabel}`}</span>
        </Button>
    );
}
