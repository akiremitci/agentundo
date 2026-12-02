/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: diffModel.ts
 * Author: Ahmet Kiremitci
 * Description: Pure derivation logic for the diff viewer (languages, numbering, row pairing)
 */

import type { DiffLine, DiffLineKind, DiffViewMode } from './types';

/**
 * Prism grammars bundled with `prism-react-renderer` that the viewer supports.
 *
 * Anything outside this list resolves to the plain-text fallback instead of
 * being passed to Prism, so an unknown language can never throw at render time.
 */
const SUPPORTED_LANGUAGES: readonly string[] = [
    'c',
    'cpp',
    'css',
    'go',
    'graphql',
    'javascript',
    'jsx',
    'json',
    'kotlin',
    'markup',
    'markdown',
    'python',
    'rust',
    'sql',
    'swift',
    'tsx',
    'typescript',
    'xml',
    'yaml',
];

/** File extension to Prism grammar map for the languages the product renders. */
const LANGUAGE_BY_EXTENSION: Readonly<Record<string, string>> = {
    c: 'c',
    cc: 'cpp',
    cjs: 'javascript',
    cpp: 'cpp',
    cts: 'typescript',
    css: 'css',
    cxx: 'cpp',
    go: 'go',
    gql: 'graphql',
    graphql: 'graphql',
    h: 'c',
    hpp: 'cpp',
    htm: 'markup',
    html: 'markup',
    js: 'javascript',
    jsx: 'jsx',
    json: 'json',
    kt: 'kotlin',
    kts: 'kotlin',
    markdown: 'markdown',
    md: 'markdown',
    mjs: 'javascript',
    mts: 'typescript',
    py: 'python',
    rs: 'rust',
    sql: 'sql',
    svg: 'xml',
    swift: 'swift',
    ts: 'typescript',
    tsx: 'tsx',
    xml: 'xml',
    yaml: 'yaml',
    yml: 'yaml',
};

/** Spellings that mean "render without highlighting". */
const PLAIN_TEXT_ALIASES: readonly string[] = ['', 'none', 'plain', 'plaintext', 'text', 'txt'];

/** Explicit alias resolutions for values callers commonly pass. */
const LANGUAGE_ALIASES: Readonly<Record<string, string>> = {
    es6: 'javascript',
    js: 'javascript',
    javascript: 'javascript',
    javascriptreact: 'jsx',
    jsonc: 'json',
    md: 'markdown',
    python: 'python',
    rs: 'rust',
    rust: 'rust',
    shell: '',
    sh: '',
    bash: '',
    ts: 'typescript',
    typescript: 'typescript',
    typescriptreact: 'tsx',
    html: 'markup',
    markup: 'markup',
};

/** A parsed `@@ -oldStart,oldCount +newStart,newCount @@` hunk header. */
export interface HunkRange {
    /** First old-file line number of the hunk. */
    oldStart: number;
    /** Number of old-file lines covered by the hunk. */
    oldCount: number;
    /** First new-file line number of the hunk. */
    newStart: number;
    /** Number of new-file lines covered by the hunk. */
    newCount: number;
}

/** A diff line with resolved old/new line numbers (`null` when not applicable). */
export interface NumberedLine {
    /** Semantic kind of the line. */
    kind: DiffLineKind;
    /** Line text without its unified-diff prefix. */
    text: string;
    /** Old-file line number, or `null` for additions and non-code lines. */
    oldNumber: number | null;
    /** New-file line number, or `null` for removals and non-code lines. */
    newNumber: number | null;
}

/** Row kinds: the five line kinds plus `change`, the paired add/remove row of split view. */
export type DiffRowKind = DiffLineKind | 'change';

/** One rendered row of the diff table. */
export interface DiffRow {
    /** Semantic kind used for row classes and `data-row-kind`. */
    kind: DiffRowKind;
    /** Old-file side of the row; `null` when the side is blank. */
    old: NumberedLine | null;
    /** New-file side of the row; `null` when the side is blank. */
    new: NumberedLine | null;
    /** Full-width line for `header` and `meta` rows only. */
    full: NumberedLine | null;
}

/** Resolves the base name of a path so extensions can be read from it. */
function fileExtension(path: string): string {
    const base = path.split(/[\\/]/).pop() ?? '';
    const dot = base.lastIndexOf('.');
    return dot > 0 ? base.slice(dot + 1).toLowerCase() : '';
}

/**
 * Normalises a caller supplied language id to a bundled Prism grammar.
 *
 * Returns `''` for plain text and for anything the bundle does not ship, which
 * makes the renderer fall back to unhighlighted text instead of guessing.
 */
function normalizeLanguage(raw: string): string {
    const value = raw.trim().toLowerCase();
    if (PLAIN_TEXT_ALIASES.includes(value)) {
        return '';
    }
    if (value in LANGUAGE_ALIASES) {
        return LANGUAGE_ALIASES[value] ?? '';
    }
    return SUPPORTED_LANGUAGES.includes(value) ? value : '';
}

/**
 * Picks the Prism grammar for a file.
 *
 * An explicit language wins; otherwise the file extension decides; unknown
 * extensions and unknown languages fall back to plain text.
 */
export function resolveLanguage(path: string, explicit?: string): string {
    if (explicit !== undefined && explicit.trim() !== '') {
        return normalizeLanguage(explicit);
    }
    const mapped = LANGUAGE_BY_EXTENSION[fileExtension(path)];
    return mapped === undefined ? '' : mapped;
}

/** Parses a unified-diff hunk header; returns `null` when the shape is unknown. */
export function parseHunkHeader(header: string): HunkRange | null {
    const match = /@@\s*-(\d+)(?:,(\d+))?\s*\+(\d+)(?:,(\d+))?\s*@@/.exec(header);
    if (match === null) {
        return null;
    }
    return {
        oldStart: Number(match[1] ?? '0'),
        oldCount: match[2] === undefined ? 1 : Number(match[2]),
        newStart: Number(match[3] ?? '0'),
        newCount: match[4] === undefined ? 1 : Number(match[4]),
    };
}

/**
 * Resolves old/new line numbers for every line of a hunk.
 *
 * Explicit numbers on the input line win. Otherwise the counters start from
 * the hunk header (or `1` when the header is unparseable) and only the side a
 * line belongs to advances, so gutters stay aligned with the real file.
 */
export function numberLines(lines: readonly DiffLine[], header: string): NumberedLine[] {
    const range = parseHunkHeader(header);
    let oldCursor = range?.oldStart ?? 1;
    let newCursor = range?.newStart ?? 1;

    return lines.map((line): NumberedLine => {
        if (typeof line.oldNumber === 'number' || typeof line.newNumber === 'number') {
            return {
                kind: line.kind,
                text: line.text,
                oldNumber: line.oldNumber ?? null,
                newNumber: line.newNumber ?? null,
            };
        }

        switch (line.kind) {
            case 'context': {
                const numbered: NumberedLine = {
                    kind: line.kind,
                    text: line.text,
                    oldNumber: oldCursor,
                    newNumber: newCursor,
                };
                oldCursor += 1;
                newCursor += 1;
                return numbered;
            }
            case 'remove':
                return {
                    kind: line.kind,
                    text: line.text,
                    oldNumber: oldCursor++,
                    newNumber: null,
                };
            case 'add':
                return {
                    kind: line.kind,
                    text: line.text,
                    oldNumber: null,
                    newNumber: newCursor++,
                };
            default:
                return { kind: line.kind, text: line.text, oldNumber: null, newNumber: null };
        }
    });
}

/**
 * Flattens a hunk into display rows for the requested layout.
 *
 * Unified view keeps the original line order (every line becomes its own row).
 * Split view pairs the k-th removal of a change block with the k-th addition so
 * both sides stay on the same visual row; unmatched lines get a blank
 * counterpart.
 */
export function buildRows(
    lines: readonly DiffLine[],
    header: string,
    mode: DiffViewMode,
): DiffRow[] {
    const numbered = numberLines(lines, header);

    if (mode === 'unified') {
        return numbered.map((line): DiffRow => {
            switch (line.kind) {
                case 'add':
                    return { kind: 'add', old: null, new: line, full: null };
                case 'remove':
                    return { kind: 'remove', old: line, new: null, full: null };
                case 'context':
                    return { kind: 'context', old: line, new: line, full: null };
                default:
                    return { kind: line.kind, old: null, new: null, full: line };
            }
        });
    }

    const rows: DiffRow[] = [];
    let index = 0;

    while (index < numbered.length) {
        const line = numbered[index];
        if (line === undefined) {
            break;
        }

        if (line.kind === 'add' || line.kind === 'remove') {
            const removals: NumberedLine[] = [];
            const additions: NumberedLine[] = [];
            while (index < numbered.length) {
                const next = numbered[index];
                if (next === undefined || (next.kind !== 'add' && next.kind !== 'remove')) {
                    break;
                }
                if (next.kind === 'add') {
                    additions.push(next);
                } else {
                    removals.push(next);
                }
                index += 1;
            }

            const pairs = Math.max(removals.length, additions.length);
            for (let pair = 0; pair < pairs; pair += 1) {
                rows.push({
                    kind: 'change',
                    old: removals[pair] ?? null,
                    new: additions[pair] ?? null,
                    full: null,
                });
            }
            continue;
        }

        index += 1;
        if (line.kind === 'context') {
            rows.push({ kind: 'context', old: line, new: line, full: null });
        } else {
            rows.push({ kind: line.kind, old: null, new: null, full: line });
        }
    }

    return rows;
}

/**
 * Maps a change status to a shared badge tone.
 *
 * Unknown statuses stay neutral instead of inventing a colour, so an
 * unexpected engine value never paints a misleading signal.
 */
export function statusTone(status: string): 'neutral' | 'success' | 'info' | 'danger' {
    switch (status.toLowerCase()) {
        case 'added':
        case 'new':
            return 'success';
        case 'modified':
        case 'changed':
            return 'info';
        case 'deleted':
        case 'removed':
            return 'danger';
        default:
            return 'neutral';
    }
}
