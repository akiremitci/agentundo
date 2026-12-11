/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: types.ts
 * Author: Ahmet Kiremitci
 * Description: Self-contained prop data model of the diff viewer component
 */

/**
 * Semantic kinds of a rendered diff line.
 *
 * `header` is an `@@` hunk marker carried inside the line stream; `meta` covers
 * parenthesised notes such as "(file already matches the target content)".
 */
export type DiffLineKind = 'add' | 'remove' | 'context' | 'header' | 'meta';

/** One parsed preview line; shape mirrors the recovery preview parser. */
export interface DiffLine {
    /** Semantic kind of the line. */
    kind: DiffLineKind;
    /** Line text without its unified-diff prefix. */
    text: string;
    /** Explicit old-file line number; overrides the number derived from the hunk header. */
    oldNumber?: number | null;
    /** Explicit new-file line number; overrides the number derived from the hunk header. */
    newNumber?: number | null;
}

/** One hunk of a file diff. */
export interface DiffHunk {
    /** Stable identifier used for selection tracking. */
    id: string;
    /** Raw `@@ -old +new @@` header text. */
    header: string;
    /** Lines of the hunk in display order. */
    lines: readonly DiffLine[];
}

/** One file inside the comparison. */
export interface DiffFile {
    /** Path shown in the file header, normally project relative. */
    path: string;
    /** Change type such as `added`, `modified`, `deleted`, `renamed`. */
    status?: string;
    /** Prism language id or file-extension hint; falls back to the extension of `path`. */
    language?: string;
    /** Hunks of the file in display order. */
    hunks: readonly DiffHunk[];
    /** Optional non-localised note rendered under the file header (binary files, skips ...). */
    meta?: string;
}

/** Layout mode of the comparison body. */
export type DiffViewMode = 'unified' | 'split';

/** Presentation state of the preview; never performs an undo by itself. */
export type DiffPreviewState = 'before' | 'after' | 'dry-run';

/** Props of {@link DiffView}. */
export interface DiffViewProps {
    /** Files to compare; an empty array renders the empty state. */
    files: readonly DiffFile[];
    /** Controlled layout mode. Defaults to `unified`. */
    viewMode?: DiffViewMode;
    /** Called when the user switches layout mode through the toolbar control. */
    onViewModeChange?: (mode: DiffViewMode) => void;
    /** Ids of the hunks currently selected; owned by the parent screen. */
    selectedHunkIds?: readonly string[];
    /** Called with the complete new selection whenever a hunk toggles. */
    onHunkSelectionChange?: (ids: readonly string[]) => void;
    /** Conflict explanation shown as a non-destructive banner above the diff. */
    conflictReason?: string | null;
    /** Preview-state chip (`before`, `after`, `dry-run`); hidden when null. */
    previewState?: DiffPreviewState | null;
    /** Default Prism language for files that do not declare one. */
    language?: string;
    /** Extra class names for the root element. */
    className?: string;
}
