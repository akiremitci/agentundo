/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: statusCss.test.ts
 * Author: Ahmet Kiremitci
 * Description: Guards for the status stylesheet: tokens only and reduced motion
 */

import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

/**
 * The stylesheets are read from disk instead of imported: Vitest short-circuits
 * CSS module requests, so `?raw` would hand back an empty string.
 */
function readStylesheet(relativePath: string): string {
    return readFileSync(new URL(relativePath, import.meta.url), 'utf8');
}

const css = readStylesheet('./status.css');
const tokensCss = readStylesheet('../../styles/tokens.css');

describe('status.css', () => {
    it('declares every colour, radius and font size through design tokens', () => {
        // No raw colour literal may enter this stylesheet: both themes are
        // driven by the token layer only.
        expect(css).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
        expect(css).not.toMatch(/\brgba?\(/);
        expect(css).not.toMatch(/\bhsla?\(/);

        const fontSizes = [...css.matchAll(/font-size:\s*([^;]+);/g)].map((match) =>
            match[1]?.trim(),
        );
        expect(fontSizes.length).toBeGreaterThan(0);
        for (const size of fontSizes) {
            expect(size).toMatch(/^var\(--au-/);
        }

        const radii = [...css.matchAll(/border-radius:\s*([^;]+);/g)].map((match) =>
            match[1]?.trim(),
        );
        expect(radii.length).toBeGreaterThan(0);
        for (const radius of radii) {
            expect(radius).toMatch(/^var\(--au-/);
        }
    });

    it('only consumes variables that tokens.css actually declares', () => {
        const declared = new Set(
            [...tokensCss.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((match) => match[1] ?? ''),
        );
        const used = new Set(
            [...css.matchAll(/var\((--[a-z0-9-]+)\)/g)].map((match) => match[1] ?? ''),
        );

        expect(used.size).toBeGreaterThan(0);
        for (const name of used) {
            expect(declared.has(name)).toBe(true);
        }
    });

    it('gates every pulse and spinner behind prefers-reduced-motion', () => {
        const reducedIndex = css.indexOf('@media (prefers-reduced-motion: reduce)');
        expect(reducedIndex).toBeGreaterThan(-1);

        const block = css.slice(reducedIndex);
        expect(block).toContain('.au-status-pill--pulse');
        expect(block).toContain('.au-connection--pulse .au-connection__label');
        expect(block).toContain('.au-connection__icon--spin');
        expect(block).toContain('animation: none');
        expect(block).toContain('.au-health__fill');
        expect(block).toContain('transition: none');

        // The animations themselves exist outside the media query, and are
        // switched off inside it.
        expect(css.indexOf('@keyframes au-status-pill-pulse')).toBeLessThan(reducedIndex);
        expect(css.indexOf('@keyframes au-status-spin')).toBeLessThan(reducedIndex);
    });

    it('styles the unknown state as dashed and unfilled, unlike every real state', () => {
        expect(css).toMatch(/\.au-status-pill--unknown\s*\{[^}]*border-style:\s*dashed/s);
        expect(css).toMatch(/\.au-status-pill--unknown\s*\{[^}]*background-color:\s*transparent/s);
        expect(css).toMatch(/\.au-health__track--unknown\s*\{[^}]*border-style:\s*dashed/s);
    });
});
