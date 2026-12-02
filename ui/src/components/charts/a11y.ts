/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: a11y.ts
 * Author: Ahmet Kiremitci
 * Description: Accessible surface attributes forwarded to the recharts SVG root
 */

/**
 * Attributes that give every chart surface its accessible name.
 *
 * recharts types expose `role`, `title` and `desc` on each chart but leave the
 * other SVG attributes untyped; they still reach the `<svg>` root through
 * `svgPropertiesNoEvents`. The ARIA label therefore arrives through this small,
 * documented shape: spreading it onto a chart makes the surface itself the
 * `role="img"` element, which hides the drawing internals from assistive
 * technology while keeping recharts' keyboard layer operable.
 */
export interface ChartSurfaceAttributes {
    role: 'img';
    title: string;
    'aria-label': string;
}

/** Builds the surface attributes that summarise a chart for assistive tech. */
export function chartSurface(label: string): ChartSurfaceAttributes {
    return { role: 'img', title: label, 'aria-label': label };
}
