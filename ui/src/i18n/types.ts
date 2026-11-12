/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: types.ts
 * Author: Ahmet Kiremitci
 * Description: Locale identifiers and type-safe translation key definitions
 */

import type { Translations } from './locales/en';

/** Interface locales shipped with the desktop application. */
export type Locale = 'en' | 'tr';

/** English is the fallback for every missing translation. */
export const DEFAULT_LOCALE: Locale = 'en';

/** Locales offered by the language switcher, in display order. */
export const SUPPORTED_LOCALES: readonly Locale[] = ['en', 'tr'];

/** Native language names; intentionally not translated. */
export const LOCALE_LABELS: Readonly<Record<Locale, string>> = {
    en: 'English',
    tr: 'Türkçe',
};

/**
 * Flattens the nested dictionary into dotted keys such as `nav.recovery`, so a
 * typo in a translation key becomes a compile error instead of a blank screen.
 */
type JoinKeys<T> = T extends string
    ? never
    : {
          [K in keyof T & string]: T[K] extends string ? K : `${K}.${JoinKeys<T[K]>}`;
      }[keyof T & string];

/** Every valid dotted translation key. */
export type TranslationKey = JoinKeys<Translations>;

/** Returns whether an arbitrary value is a supported locale. */
export function isLocale(value: unknown): value is Locale {
    return typeof value === 'string' && (SUPPORTED_LOCALES as readonly string[]).includes(value);
}
