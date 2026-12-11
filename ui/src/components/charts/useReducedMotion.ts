/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: useReducedMotion.ts
 * Author: Ahmet Kiremitci
 * Description: Live subscription to the reduced motion system preference
 */

import { useEffect, useState } from 'react';

/** Media query that reports the operating system motion preference. */
const QUERY = '(prefers-reduced-motion: reduce)';

/** Reads the preference once; a missing matchMedia API means "no preference". */
function readPreference(): boolean {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
        return false;
    }
    return window.matchMedia(QUERY).matches;
}

/**
 * Returns `true` while the user prefers reduced motion.
 *
 * recharts disables its own entrance animation when this is set, and the
 * components additionally stamp `data-reduced-motion` on their root so the CSS
 * side of the animation contract is observable and testable. The value stays
 * live: flipping the system setting re-renders every mounted chart.
 */
export function useReducedMotion(): boolean {
    const [reduced, setReduced] = useState(readPreference);

    useEffect(() => {
        if (typeof window.matchMedia !== 'function') {
            return;
        }
        const query = window.matchMedia(QUERY);
        const onChange = () => setReduced(query.matches);
        onChange();
        query.addEventListener('change', onChange);
        return () => query.removeEventListener('change', onChange);
    }, []);

    return reduced;
}
