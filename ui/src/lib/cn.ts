/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: cn.ts
 * Author: Ahmet Kiremitci
 * Description: Tiny class name joiner used by the shared UI primitives
 */

/** Joins truthy class names with a single space. */
export function cn(...values: Array<string | false | null | undefined>): string {
    return values.filter((value): value is string => Boolean(value)).join(' ');
}
