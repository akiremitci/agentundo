/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: testUtils.tsx
 * Author: Ahmet Kiremitci
 * Description: Shared render helper that wraps status components in the i18n provider
 */

import { render, type RenderResult } from '@testing-library/react';
import type { ReactElement, ReactNode } from 'react';

import { I18nProvider, type Locale } from '../../i18n';

/** Wraps children in the i18n provider with an explicit locale. */
export function withI18n(children: ReactNode, locale: Locale = 'en'): ReactNode {
    return <I18nProvider initialLocale={locale}>{children}</I18nProvider>;
}

/** Renders a component inside the i18n provider with an explicit locale. */
export function renderWithI18n(ui: ReactElement, locale: Locale = 'en'): RenderResult {
    return render(withI18n(ui, locale));
}
