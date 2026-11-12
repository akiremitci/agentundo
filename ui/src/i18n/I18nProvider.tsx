/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: I18nProvider.tsx
 * Author: Ahmet Kiremitci
 * Description: Context based i18n provider with locale detection and persistence
 */

import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useState,
    type ReactNode,
} from 'react';

import { readStoredString, writeStoredString } from '../lib/storage';
import { translate } from './translations';
import { isLocale, SUPPORTED_LOCALES, type Locale, type TranslationKey } from './types';

/** Storage key of the persisted locale. */
export const LOCALE_STORAGE_KEY = 'agentundo.locale';

/** Translation API exposed to components. */
export interface I18nContextValue {
    /** Active interface locale. */
    locale: Locale;
    /** Switches the interface locale. */
    setLocale: (locale: Locale) => void;
    /** Translates a dotted key for the active locale. */
    t: (key: TranslationKey) => string;
    /** Locales offered by the language switcher. */
    localeOptions: readonly Locale[];
}

const I18nContext = createContext<I18nContextValue | null>(null);

/**
 * Picks the initial locale: an explicit override for tests, then the persisted
 * choice, then the operating system language, then English.
 */
function detectInitialLocale(explicitLocale?: Locale): Locale {
    if (explicitLocale) {
        return explicitLocale;
    }

    const stored = readStoredString(LOCALE_STORAGE_KEY);
    if (isLocale(stored)) {
        return stored;
    }

    const systemLanguage =
        typeof navigator === 'undefined' ? undefined : navigator.language?.toLowerCase();
    if (systemLanguage?.startsWith('tr')) {
        return 'tr';
    }

    return 'en';
}

/** Props of {@link I18nProvider}. */
export interface I18nProviderProps {
    children: ReactNode;
    /** Forces a locale and disables detection; used by tests. */
    initialLocale?: Locale;
}

/** Provides translation state to the whole application. */
export function I18nProvider({ children, initialLocale }: I18nProviderProps) {
    const [locale, setLocale] = useState<Locale>(() => detectInitialLocale(initialLocale));

    useEffect(() => {
        document.documentElement.lang = locale;
        writeStoredString(LOCALE_STORAGE_KEY, locale);
    }, [locale]);

    const t = useCallback((key: TranslationKey) => translate(locale, key), [locale]);

    const value = useMemo<I18nContextValue>(
        () => ({
            locale,
            setLocale,
            t,
            localeOptions: SUPPORTED_LOCALES,
        }),
        [locale, t],
    );

    return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

/** Returns the translation API; throws when used outside the provider. */
export function useI18n(): I18nContextValue {
    const value = useContext(I18nContext);
    if (!value) {
        throw new Error('useI18n must be used inside an I18nProvider');
    }
    return value;
}
