/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Skeleton.tsx
 * Author: Ahmet Kiremitci
 * Description: Shape-preserving loading placeholder for text, blocks and avatars
 */

import type { CSSProperties } from 'react';

import { cn } from '../../lib/cn';

/** Props of {@link Skeleton}. */
export interface SkeletonProps {
    /** Shape of the placeholder. */
    variant?: 'text' | 'rect' | 'circle';
    /** Number of text lines; ignored for the other variants. */
    lines?: number;
    /** Explicit width, as a CSS length or a number of pixels. */
    width?: string | number;
    /** Explicit height, as a CSS length or a number of pixels. */
    height?: string | number;
    className?: string;
}

function toLength(value: string | number | undefined): string | undefined {
    if (typeof value === 'number') {
        return `${value}px`;
    }
    return value;
}

/**
 * Loading placeholder that keeps the layout stable while data arrives.
 *
 * Skeletons are purely decorative: they are hidden from assistive technology,
 * and the surrounding region should expose a real busy state instead.
 */
export function Skeleton({
    variant = 'text',
    lines = 1,
    width,
    height,
    className,
}: SkeletonProps) {
    const style: CSSProperties = {
        width: toLength(width),
        height: toLength(height),
    };
    const count = variant === 'text' ? Math.max(1, lines) : 1;

    return (
        <span
            className={cn(
                'au-skeleton',
                count > 1 ? 'au-skeleton--group' : `au-skeleton--${variant}`,
                className,
            )}
            aria-hidden="true"
            style={count > 1 ? undefined : style}
        >
            {count > 1
                ? Array.from({ length: count }, (_, index) => (
                      <span
                          key={index}
                          className="au-skeleton__line"
                          style={{ width: index === count - 1 ? '70%' : style.width }}
                      />
                  ))
                : null}
        </span>
    );
}
