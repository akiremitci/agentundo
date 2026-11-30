/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: sidebar.ts
 * Author: Ahmet Kiremitci
 * Description: Persistence of the collapsed sidebar preference
 */

import { readStoredString, writeStoredString } from './storage';

/** Storage key of the persisted sidebar state. */
export const SIDEBAR_STORAGE_KEY = 'agentundo.sidebar.collapsed';

/** Reads the persisted sidebar state; `false` when nothing valid is stored. */
export function readSidebarCollapsed(): boolean {
    return readStoredString(SIDEBAR_STORAGE_KEY) === 'true';
}

/** Persists the sidebar state, ignoring storage failures. */
export function writeSidebarCollapsed(collapsed: boolean): void {
    writeStoredString(SIDEBAR_STORAGE_KEY, collapsed ? 'true' : 'false');
}
