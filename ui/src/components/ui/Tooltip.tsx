/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Tooltip.tsx
 * Author: Ahmet Kiremitci
 * Description: Accessible hover and focus tooltip without any external dependency
 */

import {
    cloneElement,
    isValidElement,
    useCallback,
    useId,
    useRef,
    useState,
    type ReactElement,
    type ReactNode,
} from 'react';

import { cn } from '../../lib/cn';

/** Preferred side of the trigger the tooltip appears on. */
export type TooltipPlacement = 'top' | 'bottom' | 'left' | 'right';

/** Props of {@link Tooltip}. */
export interface TooltipProps {
    /** Tooltip content; keep it to a short label or one sentence. */
    content: ReactNode;
    /** Single trigger element. */
    children: ReactElement;
    /** Side of the trigger. Defaults to `top`. */
    placement?: TooltipPlacement;
    /** Disables the tooltip, for example when a label is already visible. */
    disabled?: boolean;
    className?: string;
}

const OFFSET = 8;

/**
 * Computes a fixed-position point beside the trigger.
 *
 * The tooltip is positioned with `position: fixed` and measured from the
 * trigger rectangle, because the sidebar scrolls and would otherwise clip a
 * tooltip that lives inside it.
 */
function positionFor(rect: DOMRect, placement: TooltipPlacement): { top: number; left: number } {
    switch (placement) {
        case 'bottom':
            return { top: rect.bottom + OFFSET, left: rect.left + rect.width / 2 };
        case 'left':
            return { top: rect.top + rect.height / 2, left: rect.left - OFFSET };
        case 'right':
            return { top: rect.top + rect.height / 2, left: rect.right + OFFSET };
        case 'top':
        default:
            return { top: rect.top - OFFSET, left: rect.left + rect.width / 2 };
    }
}

/**
 * Small explanatory label shown on hover and keyboard focus.
 *
 * The trigger keeps its own accessible name; the tooltip is an additional hint
 * and is linked with `aria-describedby` while it is open. Escape closes it, and
 * the reduced-motion token set removes the fade.
 */
export function Tooltip({
    content,
    children,
    placement = 'top',
    disabled = false,
    className,
}: TooltipProps) {
    const id = useId();
    const anchorRef = useRef<HTMLSpanElement>(null);
    const [point, setPoint] = useState<{ top: number; left: number } | null>(null);

    const open = useCallback(() => {
        if (disabled) {
            return;
        }
        const node = anchorRef.current;
        if (!node) {
            return;
        }
        setPoint(positionFor(node.getBoundingClientRect(), placement));
    }, [disabled, placement]);

    const close = useCallback(() => setPoint(null), []);

    const isOpen = point !== null;
    const trigger = isValidElement(children)
        ? cloneElement(children as ReactElement<Record<string, unknown>>, {
              'aria-describedby': isOpen ? id : undefined,
          })
        : children;

    return (
        <span
            ref={anchorRef}
            className={cn('au-tooltip', className)}
            onMouseEnter={open}
            onMouseLeave={close}
            onFocus={open}
            onBlur={close}
            onKeyDown={(event) => {
                if (event.key === 'Escape' && isOpen) {
                    event.stopPropagation();
                    close();
                }
            }}
        >
            {trigger}
            {isOpen ? (
                <span
                    role="tooltip"
                    id={id}
                    className={cn('au-tooltip__bubble', `au-tooltip__bubble--${placement}`)}
                    style={{ top: point.top, left: point.left }}
                >
                    {content}
                </span>
            ) : null}
        </span>
    );
}
