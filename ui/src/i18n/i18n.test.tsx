/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: i18n.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Tests for the translation dictionaries and the i18n provider
 */

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';

import { en, I18nProvider, tr, useI18n } from './index';
import { translate } from './translations';
import type { TranslationKey } from './types';

/** Flattens a dictionary into sorted dotted keys. */
function flattenKeys(value: object, prefix = ''): string[] {
    return Object.entries(value)
        .flatMap(([key, child]) => {
            const path = prefix ? `${prefix}.${key}` : key;
            return typeof child === 'string' ? [path] : flattenKeys(child as object, path);
        })
        .sort();
}

function Probe() {
    const { t, locale, setLocale } = useI18n();

    return (
        <div>
            <p data-testid="dashboard-label">{t('nav.dashboard')}</p>
            <p data-testid="missing-label">{t('nav.doesNotExist' as TranslationKey)}</p>
            <p data-testid="locale">{locale}</p>
            <button type="button" onClick={() => setLocale('tr')}>
                switch
            </button>
        </div>
    );
}

describe('i18n', () => {
    it('returns English strings by default', () => {
        render(
            <I18nProvider>
                <Probe />
            </I18nProvider>,
        );

        expect(screen.getByTestId('dashboard-label')).toHaveTextContent('Dashboard');
        expect(screen.getByTestId('locale')).toHaveTextContent('en');
        expect(document.documentElement.lang).toBe('en');
    });

    it('falls back to the key when a translation is missing', () => {
        render(
            <I18nProvider>
                <Probe />
            </I18nProvider>,
        );

        expect(screen.getByTestId('missing-label')).toHaveTextContent('nav.doesNotExist');
        expect(translate('tr', 'missing.key')).toBe('missing.key');
    });

    it('switches to the Turkish locale and updates the document language', async () => {
        const user = userEvent.setup();

        render(
            <I18nProvider>
                <Probe />
            </I18nProvider>,
        );

        await user.click(screen.getByRole('button', { name: 'switch' }));

        expect(screen.getByTestId('dashboard-label')).toHaveTextContent('Kontrol Paneli');
        expect(document.documentElement.lang).toBe('tr');
    });

    it('keeps every locale structurally aligned with English', () => {
        expect(flattenKeys(tr)).toEqual(flattenKeys(en));
    });
});
