/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: CodeCell.tsx
 * Author: Ahmet Kiremitci
 * Description: One syntax-highlighted diff line with visible whitespace markers
 */

import { Highlight } from 'prism-react-renderer';
import type { ReactNode } from 'react';

import { useI18n } from '../../i18n';
import { diffPrismTheme } from './prismTheme';

/** Props of the internal {@link CodeCell}. */
export interface CodeCellProps {
    /** Line text without its unified-diff prefix. */
    text: string;
    /** Resolved Prism grammar id; `''` renders plain text. */
    language: string;
}

/** One run of a token that is either plain, a tab, or trailing whitespace. */
interface WhitespaceSegment {
    text: string;
    kind: 'plain' | 'tab' | 'trailing';
}

/**
 * Splits one token into whitespace segments so tabs and trailing spaces can be
 * drawn with a quiet marker instead of staying invisible.
 *
 * `tokenStart` is the absolute offset of the token inside the line and
 * `trailingStart` the offset where the line's trailing whitespace begins, which
 * keeps the segmentation stable across token boundaries.
 */
function segmentWhitespace(
    content: string,
    tokenStart: number,
    trailingStart: number,
): WhitespaceSegment[] {
    const segments: WhitespaceSegment[] = [];
    let buffer = '';
    let current: WhitespaceSegment['kind'] = 'plain';

    function flush(): void {
        if (buffer !== '') {
            segments.push({ text: buffer, kind: current });
        }
        buffer = '';
    }

    for (let index = 0; index < content.length; index += 1) {
        const char = content[index] ?? '';
        let kind: WhitespaceSegment['kind'] = 'plain';
        if (char === '\t') {
            kind = 'tab';
        } else if (char === ' ' && tokenStart + index >= trailingStart) {
            kind = 'trailing';
        }
        if (kind !== current) {
            flush();
            current = kind;
        }
        buffer += char;
    }
    flush();

    return segments;
}

/**
 * Renders one diff line as highlighted code.
 *
 * Unknown or empty languages fall back to plain text (`data-highlight` says
 * which path ran), and empty lines keep their row height through a
 * non-breaking space instead of collapsing.
 */
export function CodeCell({ text, language }: CodeCellProps) {
    const { t } = useI18n();

    const highlight = language === '' ? 'fallback' : 'prism';
    const trailingMatch = /[ \t]+$/.exec(text);
    const trailingStart = text.length - (trailingMatch?.[0].length ?? 0);
    const tabTitle = t('diff.tabCharacter');
    const trailingTitle = t('diff.trailingWhitespace');

    let body: ReactNode;
    if (text === '') {
        body = '\u00A0';
    } else {
        body = (
            <Highlight
                theme={diffPrismTheme}
                language={language === '' ? 'none' : language}
                code={text}
            >
                {({ tokens, getTokenProps }) => {
                    let cursor = 0;
                    return (
                        <>
                            {tokens.flat().map((token, tokenIndex) => {
                                const tokenStart = cursor;
                                cursor += token.content.length;
                                const tokenProps = getTokenProps({ token, key: tokenIndex });
                                const segments = segmentWhitespace(
                                    token.content,
                                    tokenStart,
                                    trailingStart,
                                );

                                return (
                                    <span
                                        key={`token-${tokenIndex}`}
                                        className={tokenProps.className}
                                        style={tokenProps.style}
                                    >
                                        {segments.map((segment, segmentIndex) =>
                                            segment.kind === 'plain' ? (
                                                segment.text
                                            ) : (
                                                <span
                                                    key={`ws-${segmentIndex}`}
                                                    className={
                                                        segment.kind === 'tab'
                                                            ? 'au-diff-ws au-diff-ws--tab'
                                                            : 'au-diff-ws au-diff-ws--trailing'
                                                    }
                                                    title={
                                                        segment.kind === 'tab'
                                                            ? tabTitle
                                                            : trailingTitle
                                                    }
                                                >
                                                    {segment.text}
                                                </span>
                                            ),
                                        )}
                                    </span>
                                );
                            })}
                        </>
                    );
                }}
            </Highlight>
        );
    }

    return (
        <code className="au-diff-code" data-highlight={highlight}>
            {body}
        </code>
    );
}
