/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: storage.ts
 * Author: Ahmet Kiremitci
 * Description: Defensive localStorage helpers for persisted UI preferences
 */

/**
 * Reads a persisted preference.
 *
 * Storage access can throw when the webview runs in a restricted context
 * (private mode, disabled storage), so failures degrade to "no preference".
 */
export function readStoredString(key: string): string | null {
    try {
        return window.localStorage.getItem(key);
    } catch {
        return null;
    }
}

/** Writes a persisted preference, ignoring storage failures. */
export function writeStoredString(key: string, value: string): void {
    try {
        window.localStorage.setItem(key, value);
    } catch {
        // Preferences are a convenience; the UI keeps working without persistence.
    }
}
