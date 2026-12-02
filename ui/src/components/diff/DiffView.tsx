/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: DiffView.tsx
 * Author: Ahmet Kiremitci
 * Description: IDE-style code comparison panel with unified and side-by-side layouts
 */

import { useEffect, useMemo, useRef } from 'react';

import { useI18n, type TranslationKey } from '../../i18n';
import { cn } from '../../lib/cn';
import { IconWarning } from '../icons';
import { DiffFileTable } from './DiffFileTable';
import type { DiffPreviewState, DiffViewProps } from './types';

import './diff.css';

/** Localised preview-state description; only rendered when a state is set. */
function previewText(state: DiffPreviewState, t: (key: TranslationKey) => string): string {
    switch (state) {
        case 'before':
            return t('diff.previewBefore');
        case 'after':
            return t('diff.previewAfter');
        default:
            return t('diff.previewDryRun');
    }
}

/**
 * Diff comparison panel.
 *
 * Pure presentation: every piece of data (files, hunks, selection, conflict
 * reason, preview state) arrives through props, so the Recovery screen keeps
 * ownership of planning logic while this component only renders and reports
 * user intent (view mode, hunk selection).
 */
export function DiffView({
    files,
    viewMode = 'unified',
    onViewModeChange,
    selectedHunkIds = [],
    onHunkSelectionChange,
    conflictReason = null,
    previewState = null,
    language,
    className,
}: DiffViewProps) {
    const { t } = useI18n();

    const hunkIds = useMemo(
        () => files.flatMap((file) => file.hunks.map((hunk) => hunk.id)),
        [files],
    );
    const selected = useMemo(() => new Set(selectedHunkIds), [selectedHunkIds]);

    const selectedCount = hunkIds.reduce(
        (count, id) => (selected.has(id) ? count + 1 : count),
        0,
    );
    const allSelected = hunkIds.length > 0 && selectedCount === hunkIds.length;
    const someSelected = selectedCount > 0 && !allSelected;

    const selectAllRef = useRef<HTMLInputElement>(null);
    useEffect(() => {
        if (selectAllRef.current !== null) {
            selectAllRef.current.indeterminate = someSelected;
        }
    }, [someSelected]);

    function toggleHunk(id: string): void {
        if (onHunkSelectionChange === undefined) {
            return;
        }
        onHunkSelectionChange(
            selected.has(id)
                ? selectedHunkIds.filter((value) => value !== id)
                : [...selectedHunkIds, id],
        );
    }

    function toggleAll(): void {
        if (onHunkSelectionChange === undefined) {
            return;
        }
        onHunkSelectionChange(allSelected ? [] : hunkIds);
    }

    const hasConflict = conflictReason !== null && conflictReason.trim() !== '';

    return (
        <section
            className={cn('au-diff-view', className)}
            data-diff-view={viewMode}
            aria-label={t('diff.regionLabel')}
        >
            {hasConflict ? (
                <div className="au-diff-conflict" role="alert" data-conflict="true">
                    <IconWarning size={18} className="au-diff-conflict__icon" />
                    <div className="au-diff-conflict__body">
                        <p className="au-diff-conflict__title">{t('diff.conflictTitle')}</p>
                        <p className="au-diff-conflict__reason">{conflictReason}</p>
                    </div>
                </div>
            ) : null}

            <div className="au-diff-view__toolbar">
                <div className="au-diff-view__toolbar-start">
                    <div
                        className="au-diff-view__modes"
                        role="group"
                        aria-label={t('diff.viewModeLabel')}
                    >
                        <button
                            type="button"
                            className={cn(
                                'au-diff-view__mode',
                                viewMode === 'unified' && 'au-diff-view__mode--active',
                            )}
                            aria-pressed={viewMode === 'unified'}
                            disabled={onViewModeChange === undefined}
                            onClick={() => onViewModeChange?.('unified')}
                        >
                            {t('diff.viewUnified')}
                        </button>
                        <button
                            type="button"
                            className={cn(
                                'au-diff-view__mode',
                                viewMode === 'split' && 'au-diff-view__mode--active',
                            )}
                            aria-pressed={viewMode === 'split'}
                            disabled={onViewModeChange === undefined}
                            onClick={() => onViewModeChange?.('split')}
                        >
                            {t('diff.viewSplit')}
                        </button>
                    </div>

                    <label className="au-diff-view__select-all">
                        <input
                            ref={selectAllRef}
                            type="checkbox"
                            aria-label={t('diff.selectAll')}
                            checked={allSelected}
                            disabled={onHunkSelectionChange === undefined || hunkIds.length === 0}
                            onChange={toggleAll}
                        />
                        <span aria-hidden="true">{t('diff.selectAll')}</span>
                    </label>
                </div>

                {previewState !== null ? (
                    <p
                        className={cn(
                            'au-diff-view__preview',
                            `au-diff-view__preview--${previewState}`,
                        )}
                        role="status"
                        data-preview-state={previewState}
                    >
                        <span className="au-diff-view__preview-label">
                            {t('diff.previewLabel')}:
                        </span>{' '}
                        {previewText(previewState, t)}
                    </p>
                ) : null}
            </div>

            <div className="au-diff-view__scroll" style={{ overflowX: 'auto' }}>
                {files.length === 0 ? (
                    <div className="au-diff-view__empty" data-diff-empty="true">
                        <p className="au-diff-view__empty-title">{t('diff.emptyTitle')}</p>
                        <p className="au-diff-view__empty-body">{t('diff.emptyBody')}</p>
                    </div>
                ) : (
                    files.map((file) => (
                        <DiffFileTable
                            key={file.path}
                            file={file}
                            mode={viewMode}
                            defaultLanguage={language}
                            selectedHunkIds={selected}
                            onToggleHunk={onHunkSelectionChange === undefined ? null : toggleHunk}
                        />
                    ))
                )}
            </div>
        </section>
    );
}
