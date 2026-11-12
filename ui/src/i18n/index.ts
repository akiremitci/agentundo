/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: index.ts
 * Author: Ahmet Kiremitci
 * Description: Public surface of the lightweight i18n module
 */

export { I18nProvider, useI18n, LOCALE_STORAGE_KEY } from './I18nProvider';
export type { I18nContextValue, I18nProviderProps } from './I18nProvider';
export { DICTIONARIES, lookup, translate } from './translations';
export { DEFAULT_LOCALE, LOCALE_LABELS, SUPPORTED_LOCALES, isLocale } from './types';
export type { Locale, TranslationKey } from './types';
export { en } from './locales/en';
export type { Translations } from './locales/en';
export { tr } from './locales/tr';
