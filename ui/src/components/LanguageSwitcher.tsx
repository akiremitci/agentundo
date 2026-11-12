/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LanguageSwitcher.tsx
 * Author: Ahmet Kiremitci
 * Description: Interface language selector bound to the i18n provider
 */

import { isLocale, LOCALE_LABELS, useI18n } from '../i18n';

/** Selects the interface language. */
export function LanguageSwitcher() {
    const { locale, setLocale, localeOptions, t } = useI18n();

    return (
        <label className="control-group">
            <span>{t('common.language')}</span>
            <select
                className="control-group__select"
                value={locale}
                onChange={(event) => {
                    const next = event.target.value;
                    if (isLocale(next)) {
                        setLocale(next);
                    }
                }}
            >
                {localeOptions.map((option) => (
                    <option key={option} value={option}>
                        {LOCALE_LABELS[option]}
                    </option>
                ))}
            </select>
        </label>
    );
}
