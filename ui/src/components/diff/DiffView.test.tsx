/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: DiffView.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for the diff viewer component
 */

import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';

import { I18nProvider, type Locale } from '../../i18n';
import { diff as diffEn } from '../../i18n/locales/en/diff';
import { diff as diffTr } from '../../i18n/locales/tr/diff';
import { DiffView } from './DiffView';
import type { DiffFile, DiffLine, DiffViewProps } from './types';

/** One small TypeScript hunk covering context, removals and additions. */
const TSX_LINES: DiffLine[] = [
    { kind: 'context', text: "import { panel } from './panel';" },
    { kind: 'remove', text: 'const panel = createPanel({ mode: "old" });' },
    { kind: 'add', text: 'const panel = createPanel({ mode: "new" });' },
    { kind: 'add', text: 'export const title = panel.title;' },
    { kind: 'context', text: '' },
];

const ONE_FILE: DiffFile[] = [
    {
        path: 'src/panels/review.tsx',
        status: 'modified',
        hunks: [{ id: 'h1', header: '@@ -10,3 +10,5 @@', lines: TSX_LINES }],
    },
];

const TWO_FILES: DiffFile[] = [
    ...ONE_FILE,
    {
        path: 'src/lib/store.ts',
        status: 'added',
        hunks: [
            {
                id: 'h2',
                header: '@@ -1,2 +1,3 @@',
                lines: [
                    { kind: 'remove', text: 'export const version = 1;' },
                    { kind: 'add', text: 'export const version = 2;' },
                ],
            },
        ],
    },
];

const DEFAULT_PROPS: DiffViewProps = {
    files: ONE_FILE,
    viewMode: 'unified',
    selectedHunkIds: [],
};

/** Renders the diff viewer inside the i18n provider with stable defaults. */
function renderDiff(props: Partial<DiffViewProps> = {}, locale: Locale = 'en') {
    return render(
        <I18nProvider initialLocale={locale}>
            <DiffView {...DEFAULT_PROPS} {...props} />
        </I18nProvider>,
    );
}

/** Controlled wrapper that keeps view mode and selection in local state. */
function ControlledHarness({ files }: { files: DiffFile[] }) {
    const [mode, setMode] = useState<'unified' | 'split'>('unified');
    const [ids, setIds] = useState<string[]>([]);

    return (
        <I18nProvider initialLocale="en">
            <DiffView
                files={files}
                viewMode={mode}
                onViewModeChange={setMode}
                selectedHunkIds={ids}
                onHunkSelectionChange={(next) => setIds([...next])}
            />
        </I18nProvider>
    );
}

describe('DiffView structure', () => {
    it('renders file headers with path and localised status', () => {
        const { container } = renderDiff();

        const file = container.querySelector('article[data-file-path="src/panels/review.tsx"]');
        expect(file).not.toBeNull();
        expect(file).toHaveAttribute('data-language', 'tsx');
        expect(within(file as HTMLElement).getByText('Modified')).toBeInTheDocument();
        expect(file?.querySelector('[data-file-status]')).toHaveAttribute(
            'data-file-status',
            'modified',
        );
    });

    it('renders the hunk header as a styled section with its @@ text', () => {
        const { container } = renderDiff();

        const header = container.querySelector('[data-hunk-header="h1"]');
        expect(header).not.toBeNull();
        expect(header).toHaveTextContent('@@ -10,3 +10,5 @@');
        expect(header).toHaveAttribute('data-selected', 'false');
    });

    it('renders the empty state instead of a table when there are no files', () => {
        const { container } = renderDiff({ files: [] });

        expect(container.querySelector('[data-diff-empty]')).toBeInTheDocument();
        expect(screen.getByText('No changes to compare')).toBeInTheDocument();
        expect(container.querySelector('table')).not.toBeInTheDocument();
    });

    it('renders a file-level meta note without a table when a file has no hunks', () => {
        const { container } = renderDiff({
            files: [
                {
                    path: 'assets/logo.png',
                    status: 'modified',
                    meta: 'Binary files differ',
                    hunks: [],
                },
            ],
        });

        expect(container.querySelector('[data-file-meta]')).toHaveTextContent(
            'Binary files differ',
        );
        expect(container.querySelector('[data-no-hunks]')).toBeInTheDocument();
        expect(container.querySelector('table')).not.toBeInTheDocument();
    });
});

describe('DiffView view modes', () => {
    it('renders unified rows with both gutters and a sign column', () => {
        const { container } = renderDiff({ viewMode: 'unified' });

        const view = container.querySelector('[data-diff-view]');
        expect(view).toHaveAttribute('data-diff-view', 'unified');

        expect(container.querySelectorAll('tr[data-row-kind="add"]')).toHaveLength(2);
        expect(container.querySelectorAll('tr[data-row-kind="remove"]')).toHaveLength(1);
        expect(container.querySelectorAll('tr[data-row-kind="context"]')).toHaveLength(2);

        const addRow = container.querySelector('tr[data-row-kind="add"]');
        expect(addRow).toHaveClass('au-diff-row--add');
        expect(addRow?.querySelector('td[data-diff-sign="add"]')).toHaveTextContent('+');
        expect(container.querySelector('td[data-diff-sign="remove"]')).toHaveTextContent('-');
        expect(container.querySelector('td[data-diff-sign="context"]')?.textContent).toBe('\u00A0');
    });

    it('keeps unified line numbers on the side each line belongs to', () => {
        const { container } = renderDiff({ viewMode: 'unified' });

        const contextRow = container.querySelector('tr[data-row-kind="context"]');
        expect(contextRow?.querySelector('td[data-gutter="old"]')).toHaveAttribute(
            'data-line-number',
            '10',
        );
        expect(contextRow?.querySelector('td[data-gutter="new"]')).toHaveAttribute(
            'data-line-number',
            '10',
        );

        const removeRow = container.querySelector('tr[data-row-kind="remove"]');
        expect(removeRow?.querySelector('td[data-gutter="old"]')).toHaveAttribute(
            'data-line-number',
            '11',
        );
        expect(removeRow?.querySelector('td[data-gutter="new"]')).toHaveAttribute(
            'data-line-number',
            '',
        );

        const addRows = container.querySelectorAll('tr[data-row-kind="add"]');
        expect(addRows[0]?.querySelector('td[data-gutter="old"]')).toHaveAttribute(
            'data-line-number',
            '',
        );
        expect(addRows[0]?.querySelector('td[data-gutter="new"]')).toHaveAttribute(
            'data-line-number',
            '11',
        );
        expect(addRows[1]?.querySelector('td[data-gutter="new"]')).toHaveAttribute(
            'data-line-number',
            '12',
        );
    });

    it('pairs additions with removals and blanks the empty side in split view', () => {
        const { container } = renderDiff({ viewMode: 'split' });
        const view = container.querySelector('[data-diff-view]');
        expect(view).toHaveAttribute('data-diff-view', 'split');

        const changeRows = container.querySelectorAll('tr[data-row-kind="change"]');
        expect(changeRows).toHaveLength(2);

        const first = changeRows[0] as HTMLElement;
        expect(first.querySelector('td[data-line-kind="remove"]')).toHaveTextContent(
            'const panel = createPanel({ mode: "old" });',
        );
        expect(first.querySelector('td[data-line-kind="add"]')).toHaveTextContent(
            'const panel = createPanel({ mode: "new" });',
        );
        expect(first.querySelector('td[data-gutter="old"]')).toHaveAttribute(
            'data-line-number',
            '11',
        );
        expect(first.querySelector('td[data-gutter="new"]')).toHaveAttribute(
            'data-line-number',
            '11',
        );

        const second = changeRows[1] as HTMLElement;
        expect(second.querySelector('td[data-line-kind="blank"]')).toBeInTheDocument();
        expect(second.querySelector('td[data-line-kind="add"]')).toHaveTextContent(
            'export const title = panel.title;',
        );
        expect(second.querySelector('td[data-gutter="new"]')).toHaveAttribute(
            'data-line-number',
            '12',
        );
    });

    it('reports mode switches through the controlled callback', async () => {
        const user = userEvent.setup();
        const onViewModeChange = vi.fn();
        renderDiff({ viewMode: 'unified', onViewModeChange });

        const splitButton = screen.getByRole('button', { name: 'Side by side' });
        expect(splitButton).toHaveAttribute('aria-pressed', 'false');

        await user.click(splitButton);

        expect(onViewModeChange).toHaveBeenCalledWith('split');
    });

    it('marks the active mode with aria-pressed in a controlled round trip', async () => {
        const user = userEvent.setup();
        render(
            <I18nProvider initialLocale="en">
                <ControlledHarness files={ONE_FILE} />
            </I18nProvider>,
        );

        expect(screen.getByRole('button', { name: 'Unified' })).toHaveAttribute(
            'aria-pressed',
            'true',
        );

        await user.click(screen.getByRole('button', { name: 'Side by side' }));

        expect(screen.getByRole('button', { name: 'Side by side' })).toHaveAttribute(
            'aria-pressed',
            'true',
        );
        expect(screen.getByRole('button', { name: 'Unified' })).toHaveAttribute(
            'aria-pressed',
            'false',
        );
    });
});

describe('DiffView styling hooks', () => {
    it('exposes add, remove and context hooks on rows and cells', () => {
        const { container } = renderDiff();

        const addCells = container.querySelectorAll('td[data-line-kind="add"]');
        expect(addCells).toHaveLength(2);
        for (const cell of addCells) {
            expect(cell).toHaveClass('au-diff-cell--add');
        }

        const removeCell = container.querySelector('td[data-line-kind="remove"]');
        expect(removeCell).toHaveClass('au-diff-cell--remove');

        const contextCell = container.querySelector('td[data-line-kind="context"]');
        expect(contextCell).toHaveClass('au-diff-cell--context');
        expect(contextCell).toHaveTextContent("import { panel } from './panel';");
    });

    it('keeps header and meta lines as full-width annotated rows', () => {
        const { container } = renderDiff({
            files: [
                {
                    path: 'src/lib/store.ts',
                    hunks: [
                        {
                            id: 'meta-hunk',
                            header: '@@ -1,1 +1,1 @@',
                            lines: [
                                { kind: 'context', text: 'export const value = 1;' },
                                { kind: 'meta', text: '(context omitted for brevity)' },
                            ],
                        },
                    ],
                },
            ],
        });

        const metaRow = container.querySelector('tr[data-row-kind="meta"]');
        expect(metaRow).toHaveClass('au-diff-row--meta');
        expect(metaRow?.querySelector('td[data-line-kind="meta"]')).toHaveAttribute('colspan', '4');
        expect(metaRow).toHaveTextContent('(context omitted for brevity)');
    });

    it('marks trailing whitespace and tabs without altering the text', () => {
        const { container } = renderDiff({
            files: [
                {
                    path: 'src/lib/ws.ts',
                    hunks: [
                        {
                            id: 'ws-hunk',
                            header: '@@ -1,2 +1,2 @@',
                            lines: [
                                { kind: 'context', text: '\tconst value = 1;   ' },
                                { kind: 'add', text: 'export const other = 2;' },
                            ],
                        },
                    ],
                },
            ],
        });

        const contextCell = container.querySelector('td[data-line-kind="context"]');
        expect(contextCell?.textContent).toBe('\tconst value = 1;   ');

        const tabMarker = contextCell?.querySelector('.au-diff-ws--tab');
        expect(tabMarker?.textContent).toBe('\t');
        expect(tabMarker).toHaveAttribute('title', 'Tab character');

        const trailingMarker = contextCell?.querySelector('.au-diff-ws--trailing');
        expect(trailingMarker?.textContent).toBe('   ');
        expect(trailingMarker).toHaveAttribute('title', 'Trailing whitespace');
    });
});

describe('DiffView overflow and highlighting', () => {
    it('scrolls long lines inside the diff pane only and keeps the text intact', () => {
        const longLine = `export const token = "${'x'.repeat(400)}";`;
        const { container } = renderDiff({
            files: [
                {
                    path: 'src/lib/long.ts',
                    hunks: [
                        {
                            id: 'long-hunk',
                            header: '@@ -1,1 +1,1 @@',
                            lines: [{ kind: 'add', text: longLine }],
                        },
                    ],
                },
            ],
        });

        const scroll = container.querySelector('.au-diff-view__scroll');
        expect(scroll).not.toBeNull();
        expect(scroll).toHaveStyle({ overflowX: 'auto' });

        const cell = container.querySelector('td[data-line-kind="add"]');
        expect(cell?.textContent).toBe(longLine);
    });

    it('falls back to plain text for unknown languages', () => {
        const { container } = renderDiff({
            files: [
                {
                    path: 'src/lib/unknown.customlang',
                    language: 'definitely-not-a-prism-grammar',
                    hunks: [
                        {
                            id: 'unknown-hunk',
                            header: '@@ -1,1 +1,1 @@',
                            lines: [{ kind: 'add', text: 'Frobnicate the wibble;' }],
                        },
                    ],
                },
            ],
        });

        const file = container.querySelector('article[data-file-path]');
        expect(file).toHaveAttribute('data-language', 'plain');
        expect(file?.querySelector('code[data-highlight="fallback"]')).toHaveTextContent(
            'Frobnicate the wibble;',
        );
        expect(file?.querySelector('code[data-highlight="prism"]')).not.toBeInTheDocument();
    });

    it('highlights supported languages with Prism', () => {
        const { container } = renderDiff();

        const code = container.querySelector('code[data-highlight="prism"]');
        expect(code).not.toBeNull();
        expect(code).toHaveTextContent("import { panel } from './panel';");
    });
});

describe('DiffView hunk selection', () => {
    it('reports a single hunk toggle through the controlled callback', async () => {
        const user = userEvent.setup();
        const onHunkSelectionChange = vi.fn();
        renderDiff({ onHunkSelectionChange });

        const checkbox = screen.getByRole('checkbox', {
            name: 'Select hunk — @@ -10,3 +10,5 @@',
        });
        expect(checkbox).not.toBeChecked();

        await user.click(checkbox);

        expect(onHunkSelectionChange).toHaveBeenCalledTimes(1);
        expect(onHunkSelectionChange).toHaveBeenCalledWith(['h1']);
    });

    it('keeps an unselected hunk unchecked and toggles it off again', async () => {
        const user = userEvent.setup();
        const onHunkSelectionChange = vi.fn();
        renderDiff({ selectedHunkIds: ['h1'], onHunkSelectionChange });

        const checkbox = screen.getByRole('checkbox', {
            name: 'Select hunk — @@ -10,3 +10,5 @@',
        });
        expect(checkbox).toBeChecked();

        await user.click(checkbox);

        expect(onHunkSelectionChange).toHaveBeenCalledWith([]);
    });

    it('selects every hunk with the select-all affordance', async () => {
        const user = userEvent.setup();
        const onHunkSelectionChange = vi.fn();
        renderDiff({
            files: TWO_FILES,
            selectedHunkIds: ['h1'],
            onHunkSelectionChange,
        });

        const selectAll = screen.getByRole('checkbox', {
            name: 'Select all hunks',
        }) as HTMLInputElement;
        expect(selectAll.indeterminate).toBe(true);

        await user.click(selectAll);

        expect(onHunkSelectionChange).toHaveBeenCalledTimes(1);
        expect(onHunkSelectionChange).toHaveBeenCalledWith(['h1', 'h2']);
    });

    it('clears the whole selection when every hunk is selected', async () => {
        const user = userEvent.setup();
        const onHunkSelectionChange = vi.fn();
        renderDiff({
            files: TWO_FILES,
            selectedHunkIds: ['h1', 'h2'],
            onHunkSelectionChange,
        });

        const selectAll = screen.getByRole('checkbox', {
            name: 'Select all hunks',
        }) as HTMLInputElement;
        expect(selectAll).toBeChecked();
        expect(selectAll.indeterminate).toBe(false);

        await user.click(selectAll);

        expect(onHunkSelectionChange).toHaveBeenCalledWith([]);
    });

    it('round-trips selection state through the parent in a controlled harness', async () => {
        const user = userEvent.setup();
        render(
            <I18nProvider initialLocale="en">
                <ControlledHarness files={TWO_FILES} />
            </I18nProvider>,
        );

        await user.click(
            screen.getByRole('checkbox', { name: 'Select hunk — @@ -10,3 +10,5 @@' }),
        );

        expect(
            document.querySelector('[data-hunk-header="h1"]'),
        ).toHaveAttribute('data-selected', 'true');
        expect(
            document.querySelector('[data-hunk-header="h2"]'),
        ).toHaveAttribute('data-selected', 'false');

        await user.click(screen.getByRole('checkbox', { name: 'Select all hunks' }));

        expect(
            document.querySelector('[data-hunk-header="h1"]'),
        ).toHaveAttribute('data-selected', 'true');
        expect(
            document.querySelector('[data-hunk-header="h2"]'),
        ).toHaveAttribute('data-selected', 'true');
        expect(screen.getByRole('checkbox', { name: 'Select all hunks' })).toBeChecked();

        await user.click(screen.getByRole('checkbox', { name: 'Select all hunks' }));

        expect(
            document.querySelector('[data-hunk-header="h1"]'),
        ).toHaveAttribute('data-selected', 'false');
        expect(
            document.querySelector('[data-hunk-header="h2"]'),
        ).toHaveAttribute('data-selected', 'false');
    });
});

describe('DiffView chrome', () => {
    it('renders the conflict reason as a labelled alert', () => {
        const { container } = renderDiff({
            conflictReason: 'Target line 12 no longer exists in the working tree.',
        });

        const alert = screen.getByRole('alert');
        expect(alert).toHaveAttribute('data-conflict', 'true');
        expect(alert).toHaveTextContent('Conflict detected');
        expect(alert).toHaveTextContent('Target line 12 no longer exists in the working tree.');
        expect(container.querySelector('[data-diff-view]')).toBeInTheDocument();
    });

    it('hides the conflict banner when there is no reason', () => {
        renderDiff({ conflictReason: null });
        expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    });

    it('labels the preview state without performing any action', () => {
        const { container } = renderDiff({ previewState: 'dry-run' });

        const preview = container.querySelector('[data-preview-state="dry-run"]');
        expect(preview).toBeInTheDocument();
        expect(preview).toHaveTextContent('Preview');
        expect(preview).toHaveTextContent('Dry run — nothing has been written');
        expect(preview).toHaveAttribute('role', 'status');
    });

    it('omits the preview chip when no state is set', () => {
        const { container } = renderDiff({ previewState: null });
        expect(container.querySelector('[data-preview-state]')).not.toBeInTheDocument();
    });
});

describe('DiffView i18n', () => {
    it('ships identical key sets in English and Turkish', () => {
        expect(Object.keys(diffTr).sort()).toEqual(Object.keys(diffEn).sort());
        for (const [key, value] of Object.entries(diffEn)) {
            expect(typeof value).toBe('string');
            expect(value.length).toBeGreaterThan(0);
            expect(diffTr[key as keyof typeof diffTr].length).toBeGreaterThan(0);
        }
    });

    it('translates the chrome into Turkish', () => {
        renderDiff({ files: [] }, 'tr');

        expect(screen.getByText('Karşılaştırılacak değişiklik yok')).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Yan yana' })).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Birleşik' })).toBeInTheDocument();
        expect(
            screen.getByRole('checkbox', { name: 'Tüm blokları seç' }),
        ).toBeInTheDocument();
    });
});

describe('DiffView large fixtures', () => {
    it(
        'renders a 2000 line diff with every row present',
        () => {
            const lines: DiffLine[] = Array.from({ length: 2000 }, (_, index) => {
                if (index % 7 === 0) {
                    return { kind: 'add', text: `export const added${index} = ${index};` };
                }
                if (index % 5 === 0) {
                    return { kind: 'remove', text: `const removed${index} = ${index};` };
                }
                return { kind: 'context', text: `const context${index} = ${index};` };
            });

            const { container } = renderDiff({
                files: [
                    {
                        path: 'src/generated/large.ts',
                        hunks: [
                            {
                                id: 'h-large',
                                header: '@@ -1,2000 +1,2000 @@',
                                lines,
                            },
                        ],
                    },
                ],
            });

            expect(container.querySelectorAll('tr[data-hunk-id="h-large"]')).toHaveLength(2000);
            expect(container.querySelectorAll('td[data-line-kind="add"]').length).toBeGreaterThan(
                0,
            );
            expect(
                container.querySelector('td[data-line-kind="add"]'),
            ).toHaveTextContent('export const added0 = 0;');
        },
        60_000,
    );
});
