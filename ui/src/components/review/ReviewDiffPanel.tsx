/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ReviewDiffPanel.tsx
 * Author: Ahmet Kiremitci
 * Description: Finding diff panel that renders a stored review diff through DiffView
 */

import { useMemo, useState } from 'react';

import { useI18n } from '../../i18n';
import { DiffView } from '../diff';
import type { DiffFile, DiffHunk, DiffLine } from '../diff/types';
import type { AiReviewFileDiffDto, AiReviewFindingDto } from '../../ipc/types';

/** Stable identifier for one hunk inside a review file diff. */
function hunkId(diff: AiReviewFileDiffDto, index: number): string {
    return `${diff.changeSetId}:${diff.path}:${index}`;
}

/** Builds the unified-diff header line of one hunk. */
function hunkHeader(hunk: { oldStart: number; newStart: number; removed: readonly string[]; added: readonly string[]; contextBefore: readonly string[]; contextAfter: readonly string[] }): string {
    const oldCount = hunk.contextBefore.length + hunk.removed.length;
    const newCount = hunk.contextAfter.length + hunk.added.length;
    return `@@ -${hunk.oldStart},${oldCount} +${hunk.newStart},${newCount} @@`;
}

/** Converts one stored review hunk into DiffView hunk rows. */
function hunkToLines(hunk: { index: number; oldStart: number; newStart: number; removed: readonly string[]; added: readonly string[]; contextBefore: readonly string[]; contextAfter: readonly string[] }): DiffLine[] {
    const lines: DiffLine[] = [];
    let oldLine = hunk.oldStart;
    let newLine = hunk.newStart;
    for (const text of hunk.contextBefore) {
        lines.push({ kind: 'context', text, oldNumber: oldLine, newNumber: newLine });
        oldLine += 1;
        newLine += 1;
    }
    for (const text of hunk.removed) {
        lines.push({ kind: 'remove', text, oldNumber: oldLine });
        oldLine += 1;
    }
    for (const text of hunk.added) {
        lines.push({ kind: 'add', text, newNumber: newLine });
        newLine += 1;
    }
    for (const text of hunk.contextAfter) {
        lines.push({ kind: 'context', text, oldNumber: oldLine, newNumber: newLine });
        oldLine += 1;
        newLine += 1;
    }
    return lines;
}

/** Maps a stored review file diff to the file shape DiffView expects. */
function mapDiffFile(diff: AiReviewFileDiffDto): DiffFile {
    return {
        path: diff.path,
        language: diff.language,
        status: diff.changeKind,
        hunks: diff.hunks.map((hunk): DiffHunk => ({
            id: hunkId(diff, hunk.index),
            header: hunkHeader(hunk),
            lines: hunkToLines(hunk),
        })),
        meta: `Rebuilt from the snapshots of review ${diff.reviewId}`,
    };
}

interface ReviewDiffPanelProps {
    readonly diff: AiReviewFileDiffDto | null;
    readonly loading: boolean;
    readonly error: string | null;
    readonly finding: AiReviewFindingDto | null;
    readonly onRetry: () => void;
}

export function ReviewDiffPanel({
    diff,
    loading,
    error,
    finding,
    onRetry,
}: ReviewDiffPanelProps) {
    const { t } = useI18n();
    const [viewMode, setViewMode] = useState<'unified' | 'split'>('unified');

    const files = useMemo<readonly DiffFile[]>(() => (diff === null ? [] : [mapDiffFile(diff)]), [diff]);

    const targetHunkId = useMemo(() => {
        if (finding === null || diff === null || finding.changeSetId === null || finding.hunkIndex === null) {
            return null;
        }
        return hunkId(diff, finding.hunkIndex);
    }, [finding, diff]);

    const selectedHunkIds = targetHunkId === null ? [] : [targetHunkId];

    return (
        <section className="review-panel review-diff" aria-label={t('review.diffTitle')}>
            <div className="review-panel__head">
                <h3 className="review-panel__title">{t('review.diffTitle')}</h3>
                <span className="review-panel__hint">{t('review.diffHint')}</span>
            </div>
            {diff !== null && (
                <p className="review-diff__path">
                    {diff.path} · <span>{diff.language}</span>
                </p>
            )}
            {loading ? (
                <p className="review-note">{t('review.diffLoading')}</p>
            ) : error !== null ? (
                <div className="review-empty">
                    <p>{t('review.diffError')}</p>
                    <p className="review-error">{error}</p>
                    <button type="button" className="review-button" onClick={onRetry}>
                        {t('review.retry')}
                    </button>
                </div>
            ) : diff === null ? (
                <p className="review-note">{t('review.selectFindingHint')}</p>
            ) : files.length === 0 ? (
                <p className="review-note">{t('review.noHunks')}</p>
            ) : (
                <DiffView
                    files={files}
                    viewMode={viewMode}
                    onViewModeChange={setViewMode}
                    selectedHunkIds={selectedHunkIds}
                    onHunkSelectionChange={undefined}
                    language={diff.language ?? undefined}
                />
            )}
        </section>
    );
}
