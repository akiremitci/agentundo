/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StatusPill.tsx
 * Author: Ahmet Kiremitci
 * Description: Compact labelled status pill with a dedicated unknown variant
 */

import type { ComponentType, HTMLAttributes, ReactNode } from 'react';

import { cn } from '../../lib/cn';
import type { IconProps } from '../icons';
import { IconCheck, IconError, IconInfo, IconWarning } from '../icons';

import './status.css';

/** Semantic state carried by a pill. */
export type StatusPillVariant = 'success' | 'warning' | 'danger' | 'info' | 'neutral' | 'unknown';

/** Text size of a pill. */
export type StatusPillSize = 'sm' | 'md';

/** Props of {@link StatusPill}. */
export interface StatusPillProps extends Omit<HTMLAttributes<HTMLSpanElement>, 'children'> {
    /** Semantic state. Defaults to `neutral`. */
    variant?: StatusPillVariant;
    /** Text size. Defaults to `sm`. */
    size?: StatusPillSize;
    /** Short, factual label. Required: a pill never carries colour alone. */
    label: ReactNode;
    /** Replaces the default glyph of the variant. */
    icon?: ReactNode;
    /** Renders the default glyph of the variant. Defaults to `true`. */
    showIcon?: boolean;
    /** Adds the restrained live pulse. Defaults to `false`. */
    pulse?: boolean;
}

/**
 * Default glyph per variant.
 *
 * There is no question-mark glyph in the icon set, so `unknown` borrows
 * `IconInfo`: the dashed outline of the unknown variant is what distinguishes
 * it from an informational state.
 */
const VARIANT_GLYPHS: Record<StatusPillVariant, ComponentType<IconProps> | null> = {
    success: IconCheck,
    warning: IconWarning,
    danger: IconError,
    info: IconInfo,
    neutral: null,
    unknown: IconInfo,
};

/**
 * Compact state label.
 *
 * AgentUndo only ever reports what it observed, so `unknown` is a real
 * variant: missing evidence renders as a dashed, muted pill instead of an
 * optimistic success colour. The label is mandatory because colour is never
 * the only carrier of meaning.
 */
export function StatusPill({
    variant = 'neutral',
    size = 'sm',
    label,
    icon,
    showIcon = true,
    pulse = false,
    className,
    ...rest
}: StatusPillProps) {
    const glyph = showIcon ? (icon ?? defaultGlyph(variant, size)) : null;

    return (
        <span
            className={cn(
                'au-status-pill',
                `au-status-pill--${variant}`,
                `au-status-pill--${size}`,
                pulse && 'au-status-pill--pulse',
                className,
            )}
            {...rest}
        >
            {glyph ? (
                <span className="au-status-pill__icon" aria-hidden="true">
                    {glyph}
                </span>
            ) : null}
            <span className="au-status-pill__label">{label}</span>
        </span>
    );
}

function defaultGlyph(variant: StatusPillVariant, size: StatusPillSize): ReactNode {
    const Glyph = VARIANT_GLYPHS[variant];
    if (!Glyph) {
        return null;
    }
    return <Glyph size={size === 'md' ? 14 : 12} />;
}
