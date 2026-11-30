/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ui-icons.tsx
 * Author: Ahmet Kiremitci
 * Description: Shared interface glyphs for navigation, actions and status
 */

import { IconBase } from './IconBase';
import type { IconProps } from './types';

/** Chevron pointing left. */
export function IconChevronLeft(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="m14.5 5.5-6.5 6.5 6.5 6.5" />
        </IconBase>
    );
}

/** Chevron pointing right. */
export function IconChevronRight(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="m9.5 5.5 6.5 6.5-6.5 6.5" />
        </IconBase>
    );
}

/** Chevron pointing down. */
export function IconChevronDown(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="m5.5 9 6.5 6.5L18.5 9" />
        </IconBase>
    );
}

/** Magnifier. */
export function IconSearch(props: IconProps) {
    return (
        <IconBase {...props}>
            <circle cx="10.5" cy="10.5" r="6.5" />
            <path d="m15.5 15.5 5 5" />
        </IconBase>
    );
}

/** Dismiss or close. */
export function IconClose(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="m6 6 12 12M18 6 6 18" />
        </IconBase>
    );
}

/** Confirmation tick. */
export function IconCheck(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="m4.5 12.5 5 5 10-11" />
        </IconBase>
    );
}

/** Warning triangle. */
export function IconWarning(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M12 3.8 21.2 20H2.8z" />
            <path d="M12 9.5v4.6" />
            <path d="M12 17.3v.2" />
        </IconBase>
    );
}

/** Error circle. */
export function IconError(props: IconProps) {
    return (
        <IconBase {...props}>
            <circle cx="12" cy="12" r="8.5" />
            <path d="m9 9 6 6M15 9l-6 6" />
        </IconBase>
    );
}

/** Informational circle. */
export function IconInfo(props: IconProps) {
    return (
        <IconBase {...props}>
            <circle cx="12" cy="12" r="8.5" />
            <path d="M12 11v5.5" />
            <path d="M12 7.7v.3" />
        </IconBase>
    );
}

/** Start or play. */
export function IconPlay(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M7.5 4.8 19 12 7.5 19.2z" />
        </IconBase>
    );
}

/** Pause. */
export function IconPause(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M9 5v14M15 5v14" />
        </IconBase>
    );
}

/** Add or create. */
export function IconPlus(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M12 5v14M5 12h14" />
        </IconBase>
    );
}

/** Refresh or reload. */
export function IconRefresh(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M20 12a8 8 0 1 1-2.4-5.7" />
            <path d="M20 4v4.6h-4.6" />
        </IconBase>
    );
}

/** Open outside the current view. */
export function IconExternalLink(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M14 4h6v6" />
            <path d="M20 4 11 13" />
            <path d="M18 14.5V18a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h3.5" />
        </IconBase>
    );
}

/** Delete or remove. */
export function IconTrash(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M4 7h16" />
            <path d="M9 7V4.8A1.3 1.3 0 0 1 10.3 3.5h3.4A1.3 1.3 0 0 1 15 4.8V7" />
            <path d="m6 7 1 12.2a1.5 1.5 0 0 0 1.5 1.3h7a1.5 1.5 0 0 0 1.5-1.3L18 7" />
            <path d="M10 11v5.5M14 11v5.5" />
        </IconBase>
    );
}

/** Light theme. */
export function IconSun(props: IconProps) {
    return (
        <IconBase {...props}>
            <circle cx="12" cy="12" r="4" />
            <path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.2 5.2l1.4 1.4M17.4 17.4l1.4 1.4M18.8 5.2l-1.4 1.4M6.6 17.4l-1.4 1.4" />
        </IconBase>
    );
}

/** Dark theme. */
export function IconMoon(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M20 13.6A8.6 8.6 0 0 1 10.4 4a8.6 8.6 0 1 0 9.6 9.6z" />
        </IconBase>
    );
}

/** Interface language. */
export function IconGlobe(props: IconProps) {
    return (
        <IconBase {...props}>
            <circle cx="12" cy="12" r="8.5" />
            <path d="M3.5 12h17" />
            <path d="M12 3.5c2.4 2.3 3.6 5.2 3.6 8.5s-1.2 6.2-3.6 8.5c-2.4-2.3-3.6-5.2-3.6-8.5S9.6 5.8 12 3.5z" />
        </IconBase>
    );
}

/** Sidebar collapse or expand toggle. */
export function IconPanelLeft(props: IconProps) {
    return (
        <IconBase {...props}>
            <rect x="3.5" y="4.5" width="17" height="15" rx="2" />
            <path d="M9.5 4.5v15" />
        </IconBase>
    );
}

/** Loading or in-progress state. */
export function IconSpinner(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M12 3.5a8.5 8.5 0 1 0 8.5 8.5" />
        </IconBase>
    );
}
