/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: translations.ts
 * Author: Ahmet Kiremitci
 * Description: Dictionary registry and dotted-key lookup for the i18n scaffold
 */

import { en, type Translations } from './locales/en';
import { tr } from './locales/tr';
import { DEFAULT_LOCALE, type Locale } from './types';

/** Every shipped dictionary. */
export const DICTIONARIES: Readonly<Record<Locale, Translations>> = {
    en,
    tr,
};

/**
 * Resolves a dotted key inside a dictionary.
 *
 * Returns `undefined` for unknown paths instead of throwing: a missing
 * translation must never break the UI, it only falls back to English or to the
 * raw key.
 */
export function lookup(dictionary: Translations, key: string): string | undefined {
    let current: unknown = dictionary;

    for (const segment of key.split('.')) {
        if (typeof current !== 'object' || current === null || !(segment in current)) {
            return undefined;
        }
        current = (current as Record<string, unknown>)[segment];
    }

    return typeof current === 'string' ? current : undefined;
}

/**
 * Translates `key` for `locale`, falling back to English and finally to the key
 * itself so a missing string stays visible during development.
 */
export function translate(locale: Locale, key: string): string {
    return lookup(DICTIONARIES[locale], key) ?? lookup(DICTIONARIES[DEFAULT_LOCALE], key) ?? key;
}
