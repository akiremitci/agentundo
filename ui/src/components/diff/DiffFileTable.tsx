/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: DiffFileTable.tsx
 * Author: Ahmet Kiremitci
 * Description: File header and hunk/line table of the diff viewer
 */

import { useI18n, type TranslationKey } from '../../i18n';
import { cn } from '../../lib/cn';
import { Badge } from '../ui';
import { CodeCell } from './CodeCell';
import { buildRows, resolveLanguage, statusTone, type DiffRow, type NumberedLine } from './diffModel';
import type { DiffFile, DiffViewMode } from './types';

/** Props of the internal {@link DiffFileTable}. */
export interface DiffFileTableProps {
    /** File to render. */
    file: DiffFile;
    /** Controlled layout mode. */
    mode: DiffViewMode;
    /** Fallback language when the file does not declare one. */
    defaultLanguage?: string;
    /** Ids of the selected hunks, kept as a set for constant-time lookups. */
    selectedHunkIds: ReadonlySet<string>;
    /** Hunk toggle callback, or `null` to render checkboxes disabled. */
    onToggleHunk: ((id: string) => void) | null;
}

/** Cell side derived from a line kind; `header` shares the `meta` styling. */
function sideOfKind(kind: NumberedLine['kind']): string {
    return kind === 'header' ? 'meta' : kind;
}

/** Line numbers render as text; missing numbers render as an empty gutter cell. */
function numberText(value: number | null | undefined): string {
    return typeof value === 'number' ? String(value) : '';
}

/** Localised change-type label; unknown statuses fall back to their raw value. */
function statusLabel(status: string, t: (key: TranslationKey) => string): string {
    switch (status.toLowerCase()) {
        case 'added':
        case 'new':
            return t('diff.statusAdded');
        case 'modified':
        case 'changed':
            return t('diff.statusModified');
        case 'deleted':
        case 'removed':
            return t('diff.statusDeleted');
        case 'renamed':
        case 'moved':
            return t('diff.statusRenamed');
        default:
            return status;
    }
}

/** Unified layout: two gutters, one sign column and a single code column. */
function UnifiedCells({ row, language }: { row: DiffRow; language: string }) {
    if (row.full !== null) {
        return (
            <td className="au-diff-cell au-diff-cell--meta" colSpan={4} data-line-kind={row.kind}>
                <CodeCell text={row.full.text} language="" />
            </td>
        );
    }

    const line = row.new ?? row.old;
    const side = row.kind === 'add' ? 'add' : row.kind === 'remove' ? 'remove' : 'context';
    const sign = row.kind === 'add' ? '+' : row.kind === 'remove' ? '-' : '\u00A0';

    return (
        <>
            <td
                className={cn('au-diff-gutter', 'au-diff-gutter--old', `au-diff-cell--${side}`)}
                data-gutter="old"
                data-line-number={numberText(row.old?.oldNumber)}
            >
                {row.old?.oldNumber ?? ''}
            </td>
            <td
                className={cn('au-diff-gutter', 'au-diff-gutter--new', `au-diff-cell--${side}`)}
                data-gutter="new"
                data-line-number={numberText(row.new?.newNumber)}
            >
                {row.new?.newNumber ?? ''}
            </td>
            <td
                className={cn('au-diff-sign', `au-diff-cell--${side}`)}
                aria-hidden="true"
                data-diff-sign={row.kind}
            >
                {sign}
            </td>
            <td
                className={cn('au-diff-cell', `au-diff-cell--${side}`)}
                data-line-kind={row.kind}
            >
                <CodeCell text={line?.text ?? ''} language={language} />
            </td>
        </>
    );
}

/** Split layout: old gutter + old code, then new gutter + new code. */
function SplitCells({ row, language }: { row: DiffRow; language: string }) {
    if (row.full !== null) {
        return (
            <td className="au-diff-cell au-diff-cell--meta" colSpan={4} data-line-kind={row.kind}>
                <CodeCell text={row.full.text} language="" />
            </td>
        );
    }

    const oldSide = row.old === null ? 'blank' : sideOfKind(row.old.kind);
    const newSide = row.new === null ? 'blank' : sideOfKind(row.new.kind);

    return (
        <>
            <td
                className={cn('au-diff-gutter', 'au-diff-gutter--old', `au-diff-cell--${oldSide}`)}
                data-gutter="old"
                data-line-number={numberText(row.old?.oldNumber)}
            >
                {row.old?.oldNumber ?? ''}
            </td>
            <td
                className={cn('au-diff-cell', `au-diff-cell--${oldSide}`)}
                data-line-kind={row.old?.kind ?? 'blank'}
            >
                {row.old === null ? null : <CodeCell text={row.old.text} language={language} />}
            </td>
            <td
                className={cn('au-diff-gutter', 'au-diff-gutter--new', `au-diff-cell--${newSide}`)}
                data-gutter="new"
                data-line-number={numberText(row.new?.newNumber)}
            >
                {row.new?.newNumber ?? ''}
            </td>
            <td
                className={cn('au-diff-cell', `au-diff-cell--${newSide}`)}
                data-line-kind={row.new?.kind ?? 'blank'}
            >
                {row.new === null ? null : <CodeCell text={row.new.text} language={language} />}
            </td>
        </>
    );
}

/**
 * Renders one file: a header with path and status, then a single table that
 * holds every hunk header row and line row.
 *
 * One table per file (rather than one per hunk) keeps the gutter columns of all
 * hunks aligned and lets long lines widen the whole file instead of a single
 * hunk, which is what makes the horizontal scroll behave predictably.
 */
export function DiffFileTable({
    file,
    mode,
    defaultLanguage,
    selectedHunkIds,
    onToggleHunk,
}: DiffFileTableProps) {
    const { t } = useI18n();
    const language = resolveLanguage(file.path, file.language ?? defaultLanguage);

    return (
        <article
            className="au-diff-file"
            data-file-path={file.path}
            data-language={language === '' ? 'plain' : language}
        >
            <header className="au-diff-file__header" data-file-status={file.status ?? ''}>
                <span className="au-diff-file__path">{file.path}</span>
                {file.status ? (
                    <Badge
                        size="sm"
                        tone={statusTone(file.status)}
                        className="au-diff-file__status"
                    >
                        {statusLabel(file.status, t)}
                    </Badge>
                ) : null}
            </header>

            {file.meta ? (
                <p className="au-diff-file__meta" data-file-meta="true">
                    {file.meta}
                </p>
            ) : null}

            {file.hunks.length === 0 ? (
                <p className="au-diff-file__empty" data-no-hunks="true">
                    {t('diff.noHunks')}
                </p>
            ) : (
                <table className="au-diff-table" data-diff-table={mode}>
                    <caption className="sr-only">{file.path}</caption>
                    <tbody>
                        {file.hunks.flatMap((hunk) => {
                            const isSelected = selectedHunkIds.has(hunk.id);
                            const rows = buildRows(hunk.lines, hunk.header, mode);

                            return [
                                <tr
                                    key={`${hunk.id}-header`}
                                    className="au-diff-hunk-row"
                                    data-hunk-header={hunk.id}
                                    data-selected={isSelected ? 'true' : 'false'}
                                >
                                    <th className="au-diff-hunk-header" colSpan={4}>
                                        <span className="au-diff-hunk-select">
                                            <input
                                                type="checkbox"
                                                className="au-diff-hunk-checkbox"
                                                data-hunk-checkbox={hunk.id}
                                                aria-label={`${t('diff.hunkSelect')} — ${hunk.header}`}
                                                checked={isSelected}
                                                disabled={onToggleHunk === null}
                                                onChange={() => onToggleHunk?.(hunk.id)}
                                            />
                                            <span className="au-diff-hunk-title">
                                                {hunk.header}
                                            </span>
                                        </span>
                                    </th>
                                </tr>,
                                ...rows.map((row, rowIndex) => (
                                    <tr
                                        key={`${hunk.id}-row-${rowIndex}`}
                                        className={cn('au-diff-row', `au-diff-row--${row.kind}`)}
                                        data-row-kind={row.kind}
                                        data-hunk-id={hunk.id}
                                    >
                                        {mode === 'unified' ? (
                                            <UnifiedCells row={row} language={language} />
                                        ) : (
                                            <SplitCells row={row} language={language} />
                                        )}
                                    </tr>
                                )),
                            ];
                        })}
                    </tbody>
                </table>
            )}
        </article>
    );
}
