/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: index.ts
 * Author: Ahmet Kiremitci
 * Description: Public surface of the diff viewer component
 */

export { DiffView } from './DiffView';
export type { DiffViewProps } from './types';
export type {
    DiffFile,
    DiffHunk,
    DiffLine,
    DiffLineKind,
    DiffPreviewState,
    DiffViewMode,
} from './types';
export { diffPrismTheme } from './prismTheme';
export { buildRows, numberLines, parseHunkHeader, resolveLanguage, statusTone } from './diffModel';
export type { DiffRow, DiffRowKind, HunkRange, NumberedLine } from './diffModel';
