/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: prismTheme.ts
 * Author: Ahmet Kiremitci
 * Description: Token-driven Prism theme bound to the AgentUndo design tokens
 */

import type { PrismTheme } from 'prism-react-renderer';

/**
 * Syntax palette for the diff viewer.
 *
 * Every colour is a CSS variable declared in `diff.css` on `.au-diff-view`,
 * and every one of those variables resolves to a token from `tokens.css`. No
 * raw colour ever reaches the theme object, so light and dark mode switch by
 * re-resolving the same variables instead of shipping two theme objects.
 *
 * The palette deliberately avoids the rationed orange accent: syntax colour
 * is content, and the brand signal must stay reserved for chrome state.
 */
export const diffPrismTheme: PrismTheme = {
    plain: {
        color: 'var(--au-diff-syntax-text)',
        backgroundColor: 'transparent',
    },
    styles: [
        {
            types: ['comment', 'prolog', 'doctype', 'cdata'],
            style: {
                color: 'var(--au-diff-syntax-comment)',
                fontStyle: 'italic',
            },
        },
        {
            types: ['punctuation', 'operator', 'entity'],
            style: { color: 'var(--au-diff-syntax-punctuation)' },
        },
        {
            types: [
                'keyword',
                'selector',
                'attr-name',
                'char',
                'builtin',
                'control',
                'directive',
                'important',
            ],
            style: { color: 'var(--au-diff-syntax-keyword)' },
        },
        {
            types: ['string', 'regex', 'attr-value', 'template-string'],
            style: { color: 'var(--au-diff-syntax-string)' },
        },
        {
            types: ['number', 'boolean', 'constant', 'symbol', 'deleted'],
            style: { color: 'var(--au-diff-syntax-number)' },
        },
        {
            types: ['function', 'class-name', 'namespace', 'maybe-class-name'],
            style: { color: 'var(--au-diff-syntax-function)' },
        },
        {
            types: ['inserted'],
            style: { color: 'var(--au-diff-syntax-inserted)' },
        },
        {
            types: ['property', 'tag', 'variable', 'parameter'],
            style: { color: 'var(--au-diff-syntax-variable)' },
        },
        {
            types: ['url', 'atrule'],
            style: { color: 'var(--au-diff-syntax-function)' },
        },
    ],
};
