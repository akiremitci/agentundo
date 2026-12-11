/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: types.ts
 * Author: Ahmet Kiremitci
 * Description: Shared props of every AgentUndo interface icon
 */

import type { SVGProps } from 'react';

/**
 * Props accepted by every icon component.
 *
 * Icons are decorative by default: the surrounding label carries the meaning,
 * so the SVG is hidden from assistive technology unless a `title` is given.
 */
export interface IconProps extends Omit<SVGProps<SVGSVGElement>, 'children' | 'viewBox'> {
    /** Rendered edge length in pixels; the glyph is square. */
    size?: number;
    /** Accessible name. When omitted the icon is treated as decoration. */
    title?: string;
}
