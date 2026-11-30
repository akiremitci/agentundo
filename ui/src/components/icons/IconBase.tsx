/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: IconBase.tsx
 * Author: Ahmet Kiremitci
 * Description: Shared 24x24 stroke wrapper that keeps every icon visually consistent
 */

import type { ReactNode } from 'react';

import type { IconProps } from './types';

/** Props of the internal {@link IconBase} wrapper. */
export interface IconBaseProps extends IconProps {
    /** Glyph paths drawn inside the 24x24 viewBox. */
    children: ReactNode;
}

/**
 * Wraps a glyph in one consistent SVG frame.
 *
 * Every icon uses the same viewBox, stroke width, cap and join style, and
 * `currentColor`, so a glyph inherits the text colour of its context and the
 * whole set reads as one family. Icons never carry a fill unless the glyph
 * explicitly needs one, which is why the frame stays unfilled.
 */
export function IconBase({ size = 20, title, children, ...rest }: IconBaseProps) {
    const labelled = typeof title === 'string' && title.length > 0;

    return (
        <svg
            {...rest}
            width={size}
            height={size}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.75}
            strokeLinecap="round"
            strokeLinejoin="round"
            role={labelled ? 'img' : undefined}
            aria-hidden={labelled ? undefined : true}
            focusable="false"
        >
            {labelled ? <title>{title}</title> : null}
            {children}
        </svg>
    );
}
