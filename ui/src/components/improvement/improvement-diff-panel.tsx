/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: improvement-diff-panel.tsx
 * Author: Ahmet Kiremitci
 * Description: Improvement diff panel that renders proposal and apply-preview diffs through DiffView
 */

import { useMemo, useState } from 'react';

import { useI18n } from '../../i18n';
import { DiffView } from '../diff';
import type { DiffFile, DiffHunk, DiffLine } from '../diff/types';

/** One diff source rendered by the panel. */
interface ImprovementDiffSource {
    readonly path: string;
    readonly language?: string;
    /** Unified-style diff text. */
    readonly diffText: string;
}

/** Parses one unified-diff hunk header line, when present. */
function parseHunkHeader(line: string): { oldStart: number; newStart: number } | null {
    const match = line.match(/^@@\s+-(\d+)(?:,\d+)?\s+\+(\d+)(?:,\d+)?\s+@@/);
    if (match === null) {
        return null;
    }
    return { oldStart: Number(match[1]), newStart: Number(match[2]) };
}

/** Converts unified-diff text into DiffView hunks. */
function diffTextToHunks(diffText: string): DiffHunk[] {
    const lines = diffText.split('\n');
    const hunks: DiffHunk[] = [];
    let currentLines: DiffLine[] | null = null;
    let currentHeader = '';
    let currentId = '';
    let oldLine = 1;
    let newLine = 1;
    let hunkCounter = 0;

    const flush = (): void => {
        if (currentLines !== null) {
            hunks.push({ id: currentId, header: currentHeader, lines: currentLines });
        }
        currentLines = null;
    };

    const startHunk = (header: string): void => {
        currentId = `hunk-${hunkCounter += 1}`;
        currentHeader = header;
        currentLines = [];
    };

    for (const raw of lines) {
        if (raw.startsWith('---') || raw.startsWith('+++')) {
            continue;
        }
        if (raw.startsWith('@@')) {
            flush();
            startHunk(raw);
            const hint = parseHunkHeader(raw);
            oldLine = hint?.oldStart ?? 1;
            newLine = hint?.newStart ?? 1;
            continue;
        }
        if (currentLines === null) {
            startHunk(`@@ -${oldLine},0 +${newLine},0 @@`);
        }
        const sink = currentLines!;
        if (raw.startsWith('-')) {
            sink.push({ kind: 'remove', text: raw.slice(1), oldNumber: oldLine });
            oldLine += 1;
        } else if (raw.startsWith('+')) {
            sink.push({ kind: 'add', text: raw.slice(1), newNumber: newLine });
            newLine += 1;
        } else {
            sink.push({
                kind: 'context',
                text: raw.startsWith(' ') ? raw.slice(1) : raw,
                oldNumber: oldLine,
                newNumber: newLine,
            });
            oldLine += 1;
            newLine += 1;
        }
    }
    flush();
    if (hunks.length === 0) {
        hunks.push({ id: 'hunk-0', header: '@@ @@', lines: [] });
    }
    return hunks;
}

/** Maps one diff source into a DiffView file. */
function sourceToFile(source: ImprovementDiffSource): DiffFile {
    return {
        path: source.path,
        language: source.language,
        hunks: diffTextToHunks(source.diffText),
    };
}

interface ImprovementDiffPanelProps {
    readonly sources: readonly ImprovementDiffSource[];
    readonly language?: string;
    readonly onViewModeChange?: (mode: 'unified' | 'split') => void;
}

export function ImprovementDiffPanel({
    sources,
    language,
    onViewModeChange,
}: ImprovementDiffPanelProps) {
    const { t } = useI18n();
    const [viewMode, setViewMode] = useState<'unified' | 'split'>('unified');

    const files = useMemo<readonly DiffFile[]>(() => sources.map(sourceToFile), [sources]);

    const handleViewModeChange = (mode: 'unified' | 'split'): void => {
        setViewMode(mode);
        onViewModeChange?.(mode);
    };

    return (
        <section className="review-panel review-diff" aria-label={t('improvement.hunksTitle')}>
            <div className="review-panel__head">
                <h3 className="review-panel__title">{t('improvement.hunksTitle')}</h3>
                <span className="review-panel__hint">{t('improvement.decisionHint')}</span>
            </div>
            {files.length === 0 ? (
                <p className="review-note">{t('improvement.applyPreviewEmpty')}</p>
            ) : (
                <DiffView
                    files={files}
                    viewMode={viewMode}
                    onViewModeChange={handleViewModeChange}
                    selectedHunkIds={[]}
                    onHunkSelectionChange={undefined}
                    language={language}
                />
            )}
        </section>
    );
}
