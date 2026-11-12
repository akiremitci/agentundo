/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: SectionPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Shared placeholder rendered by every section route
 */

import { useI18n } from '../i18n';
import { SECTIONS, type SectionId } from '../sections';

/** Props of {@link SectionPage}. */
export interface SectionPageProps {
    /** Section whose metadata and translation keys are rendered. */
    sectionId: SectionId;
}

/**
 * Phase 1 placeholder for a section screen.
 *
 * The heading, description and route are already translated and wired so that
 * later phases only replace the body, not the navigation contract.
 */
export function SectionPage({ sectionId }: SectionPageProps) {
    const { t } = useI18n();
    const section = SECTIONS[sectionId];
    const titleId = `section-${sectionId}-title`;

    return (
        <section className="section" aria-labelledby={titleId}>
            <span className="section__eyebrow">{t('common.statusScaffolded')}</span>
            <h1 className="section__title" id={titleId}>
                {t(section.titleKey)}
            </h1>
            <p className="section__description">{t(section.descriptionKey)}</p>

            <div className="section__card">
                <h2 className="section__card-title">{t('common.placeholderTitle')}</h2>
                <p className="section__card-body">{t('common.placeholderNote')}</p>
            </div>

            <dl className="section__meta">
                <div>
                    <dt>{t('common.routeLabel')}</dt>
                    <dd className="section__meta-value">{section.path}</dd>
                </div>
                <div>
                    <dt>{t('common.statusLabel')}</dt>
                    <dd>{t('common.statusScaffolded')}</dd>
                </div>
            </dl>
        </section>
    );
}
