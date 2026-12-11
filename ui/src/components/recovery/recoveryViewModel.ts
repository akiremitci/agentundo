/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: recoveryViewModel.ts
 * Author: Ahmet Kiremitci
 * Description: Bridges recovery plan data to DiffView props without changing semantics
 */

import type { DiffFile, DiffHunk, DiffLine } from '../diff';
import { parseDiffPreview } from '../../pages/recoveryModel';
import type { RecoveryPlannedFileDto } from '../../ipc/types';

/** Stable hunk id used by DiffView selection. */
export function recoveryHunkId(path: string, index: number): string {
    return `${path}::${index}`;
}

/** Parses a hunk id back into path and index. */
export function parseRecoveryHunkId(id: string): { path: string; index: number } | null {
    const sep = id.lastIndexOf('::');
    if (sep <= 0) {
        return null;
    }
    const index = Number(id.slice(sep + 2));
    if (!Number.isInteger(index) || index < 0) {
        return null;
    }
    return { path: id.slice(0, sep), index };
}

/** Converts a recovery diff preview into DiffView lines. */
function previewToLines(preview: string): DiffLine[] {
    return parseDiffPreview(preview).map((line) => ({ kind: line.kind, text: line.text }));
}

/**
 * Splits a unified preview into hunks by `@@` headers.
 * Falls back to a single synthetic hunk when no headers are present.
 */
function splitPreviewIntoHunks(path: string, preview: string): DiffHunk[] {
    const lines = previewToLines(preview);
    if (lines.length === 0) {
        return [];
    }
    const hunks: DiffHunk[] = [];
    let currentHeader = '@@ -0,0 +0,0 @@';
    let currentLines: DiffLine[] = [];
    let index = 0;

    const flush = () => {
        if (currentLines.length === 0) {
            return;
        }
        hunks.push({
            id: recoveryHunkId(path, index),
            header: currentHeader,
            lines: currentLines,
        });
        index += 1;
        currentLines = [];
    };

    for (const line of lines) {
        if (line.kind === 'header') {
            flush();
            currentHeader = line.text;
            continue;
        }
        currentLines.push(line);
    }
    flush();

    if (hunks.length === 0) {
        return [{ id: recoveryHunkId(path, 0), header: currentHeader, lines }];
    }
    return hunks;
}

/** Converts a planned file to a DiffView file. */
export function planFileToDiffFile(file: RecoveryPlannedFileDto): DiffFile {
    if (file.merge !== null && file.merge.hunks.length > 0) {
        return {
            path: file.path,
            status: file.action,
            hunks: file.merge.hunks.map((hunk) => ({
                id: recoveryHunkId(file.path, hunk.index),
                header: hunk.header,
                lines: previewToLines(hunk.diff),
            })),
            meta:
                file.diffPreview.trim() === '' && file.isIdempotent
                    ? 'file already matches the target content'
                    : undefined,
        };
    }

    const hunks = splitPreviewIntoHunks(file.path, file.diffPreview);
    return {
        path: file.path,
        status: file.action,
        hunks,
        meta:
            file.diffPreview.trim() === '' && file.isIdempotent
                ? 'file already matches the target content'
                : undefined,
    };
}

/** Builds DiffView files for the selected plan paths. */
export function planFilesToDiffFiles(
    files: readonly RecoveryPlannedFileDto[],
    selectedPaths: ReadonlySet<string>,
): DiffFile[] {
    const source = selectedPaths.size > 0 ? files.filter((f) => selectedPaths.has(f.path)) : files;
    return source.map(planFileToDiffFile);
}

/** Collects selected hunk ids for DiffView from the recovery hunk selection map. */
export function hunkSelectionToIds(
    files: readonly RecoveryPlannedFileDto[],
    selection: Readonly<Record<string, readonly number[]>>,
    planSelection: Readonly<Record<string, readonly number[]>>,
): string[] {
    const ids: string[] = [];
    for (const file of files) {
        if (file.merge === null) {
            continue;
        }
        const chosen = selection[file.path] ?? planSelection[file.path] ?? [];
        for (const index of chosen) {
            ids.push(recoveryHunkId(file.path, index));
        }
    }
    return ids;
}

/** Applies a DiffView selection change back to the recovery hunk selection map. */
export function idsToHunkSelection(
    ids: readonly string[],
    files: readonly RecoveryPlannedFileDto[],
    previous: Readonly<Record<string, readonly number[]>>,
    planSelection: Readonly<Record<string, readonly number[]>>,
): Record<string, readonly number[]> {
    const byPath = new Map<string, number[]>();
    for (const id of ids) {
        const parsed = parseRecoveryHunkId(id);
        if (parsed === null) {
            continue;
        }
        const list = byPath.get(parsed.path) ?? [];
        list.push(parsed.index);
        byPath.set(parsed.path, list);
    }
    const next: Record<string, readonly number[]> = { ...previous };
    for (const file of files) {
        if (file.merge === null) {
            continue;
        }
        const selected = (byPath.get(file.path) ?? []).sort((a, b) => a - b);
        next[file.path] = selected;
    }
    // Keep entries for files not in this plan set unchanged.
    void planSelection;
    return next;
}
