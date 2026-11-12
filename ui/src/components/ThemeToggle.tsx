/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ThemeToggle.tsx
 * Author: Ahmet Kiremitci
 * Description: Button that switches between the light and dark theme
 */

import { useI18n } from '../i18n';
import { useTheme } from '../theme/ThemeProvider';

/** Switches the interface color theme. */
export function ThemeToggle() {
    const { t } = useI18n();
    const { theme, toggleTheme } = useTheme();
    const isDark = theme === 'dark';

    return (
        <button
            type="button"
            className="control-button"
            onClick={toggleTheme}
            aria-pressed={isDark}
            title={t('common.themeToggleLabel')}
        >
            <span>
                {t('common.theme')}: {isDark ? t('common.themeDark') : t('common.themeLight')}
            </span>
        </button>
    );
}
