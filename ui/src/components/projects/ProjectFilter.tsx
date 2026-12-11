/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProjectFilter.tsx
 * Author: Ahmet Kiremitci
 * Description: Client-side project search field for the registry list
 */

import { useId } from 'react';

import { useI18n } from '../../i18n';
import { IconClose, IconSearch } from '../icons';

/** Props of {@link ProjectFilter}. */
export interface ProjectFilterProps {
    /** Current search fragment. */
    readonly value: string;
    /** Called with the next fragment on every keystroke. */
    readonly onChange: (value: string) => void;
    /** Rows currently visible after filtering. */
    readonly matched: number;
    /** Rows in the unfiltered registry. */
    readonly total: number;
}

/**
 * Search over the registry the screen already loaded.
 *
 * Filtering happens in memory: it narrows the visible rows only and never
 * issues an IPC read or changes which project is selected.
 */
export function ProjectFilter({ value, onChange, matched, total }: ProjectFilterProps) {
    const { t } = useI18n();
    const inputId = useId();

    return (
        <div className="projects-filter">
            <label className="projects-filter__label" htmlFor={inputId}>
                {t('projects.searchLabel')}
            </label>
            <div className="projects-filter__control">
                <span className="projects-filter__icon" aria-hidden="true">
                    <IconSearch size={15} />
                </span>
                <input
                    id={inputId}
                    type="text"
                    value={value}
                    placeholder={t('projects.searchPlaceholder')}
                    onChange={(event) => onChange(event.target.value)}
                />
                {value !== '' ? (
                    <button
                        type="button"
                        className="projects-filter__clear"
                        aria-label={t('projects.searchClear')}
                        title={t('projects.searchClear')}
                        onClick={() => onChange('')}
                    >
                        <IconClose size={14} />
                    </button>
                ) : null}
            </div>
            <p className="projects-filter__count" role="status">
                {`${t('projects.searchResults')} ${matched} / ${total}`}
            </p>
        </div>
    );
}
