/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: nodeFs.d.ts
 * Author: Ahmet Kiremitci
 * Description: Narrow ambient declaration for the node:fs call used by the stylesheet tests
 */

/*
 * The UI package does not ship `@types/node`, so TypeScript cannot resolve the
 * `node:fs` import even though Vitest executes the tests in Node and the
 * module resolves at runtime. This declaration covers exactly the single call
 * the stylesheet guard tests use, nothing more.
 */
declare module 'node:fs' {
    /** Reads a whole file as UTF-8 text. */
    export function readFileSync(path: string | URL, encoding: 'utf8'): string;
}
