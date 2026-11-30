/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: section-icons.tsx
 * Author: Ahmet Kiremitci
 * Description: One glyph per application section, referenced from sections.ts
 */

import { IconBase } from './IconBase';
import type { IconProps } from './types';

/** Dashboard: a four-tile overview grid. */
export function IconDashboard(props: IconProps) {
    return (
        <IconBase {...props}>
            <rect x="3.5" y="3.5" width="7" height="7" rx="1.6" />
            <rect x="13.5" y="3.5" width="7" height="7" rx="1.6" />
            <rect x="3.5" y="13.5" width="7" height="7" rx="1.6" />
            <rect x="13.5" y="13.5" width="7" height="7" rx="1.6" />
        </IconBase>
    );
}

/** Live monitoring: a heartbeat line. */
export function IconActivity(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M2.5 12h4l2.5-6 5 12 2.5-6h5" />
        </IconBase>
    );
}

/** Projects: a folder. */
export function IconProjects(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M3 7.5A1.5 1.5 0 0 1 4.5 6h4.2l2 2.5H19.5A1.5 1.5 0 0 1 21 10v7.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z" />
        </IconBase>
    );
}

/** Activity history: a clock. */
export function IconHistory(props: IconProps) {
    return (
        <IconBase {...props}>
            <circle cx="12" cy="12" r="8.5" />
            <path d="M12 7.2V12l3.2 2" />
        </IconBase>
    );
}

/** Recovery: an undo arrow curving back to the left. */
export function IconRecovery(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M4 9.5h9.2a5.3 5.3 0 0 1 0 10.6H8.5" />
            <path d="m8 5.5-4 4 4 4" />
        </IconBase>
    );
}

/** AI review: a magnifier with a confirmation tick. */
export function IconReview(props: IconProps) {
    return (
        <IconBase {...props}>
            <circle cx="10.8" cy="10.8" r="6.3" />
            <path d="m8.2 10.9 1.9 1.9 3.5-4.1" />
            <path d="m15.5 15.5 4.5 4.5" />
        </IconBase>
    );
}

/** Code improvement: a four-point spark. */
export function IconImprovement(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M11.5 3.5 13.2 9l5.5 1.7-5.5 1.8-1.7 5.5-1.8-5.5L4.2 10.7 9.7 9z" />
            <path d="M18.5 15.5v3.2M17 17.1h3" />
        </IconBase>
    );
}

/** Standards compliance: a shield with a check. */
export function IconStandards(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M12 3 19 5.4v5.9c0 4.5-2.9 7.7-7 9.7-4.1-2-7-5.2-7-9.7V5.4z" />
            <path d="m8.6 11.4 2.4 2.4 4.4-4.6" />
        </IconBase>
    );
}

/** AI providers: a processor chip. */
export function IconProviders(props: IconProps) {
    return (
        <IconBase {...props}>
            <rect x="6.5" y="6.5" width="11" height="11" rx="2" />
            <rect x="9.6" y="9.6" width="4.8" height="4.8" rx="1" />
            <path d="M9.5 3v3.5M14.5 3v3.5M9.5 17.5V21M14.5 17.5V21M3 9.5h3.5M3 14.5h3.5M17.5 9.5H21M17.5 14.5H21" />
        </IconBase>
    );
}

/** Settings: a gear. */
export function IconSettings(props: IconProps) {
    return (
        <IconBase {...props}>
            <path d="M19.3 13.6a7.5 7.5 0 0 0 0-3.2l1.8-1.4-1.8-3.1-2.1.9a7.5 7.5 0 0 0-2.8-1.6L14.1 3H9.9l-.3 2.2a7.5 7.5 0 0 0-2.8 1.6l-2.1-.9-1.8 3.1 1.8 1.4a7.5 7.5 0 0 0 0 3.2l-1.8 1.4 1.8 3.1 2.1-.9a7.5 7.5 0 0 0 2.8 1.6l.3 2.2h4.2l.3-2.2a7.5 7.5 0 0 0 2.8-1.6l2.1.9 1.8-3.1z" />
            <circle cx="12" cy="12" r="2.8" />
        </IconBase>
    );
}
