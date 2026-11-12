/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: types.ts
 * Author: Ahmet Kiremitci
 * Description: TypeScript contract mirroring the Tauri IPC commands
 */

/**
 * Command names registered with `tauri::generate_handler!` in
 * `src-tauri/src/lib.rs`. Keep this object and the Rust handler list in sync;
 * a renamed command fails at runtime, not at compile time.
 */
export const IPC_COMMANDS = {
    appVersion: 'app_version',
    listProjects: 'list_projects',
} as const;

/** Union of every exposed IPC command name. */
export type IpcCommand = (typeof IPC_COMMANDS)[keyof typeof IPC_COMMANDS];

/** Result of the `app_version` command. */
export interface AppVersionInfo {
    /** Product name reported by the desktop shell. */
    name: string;
    /** Application version, resolved from `tauri.conf.json` by the shell. */
    version: string;
    /** Tauri runtime version reported by the shell. */
    tauriVersion: string;
}

/** Result rows of the `list_projects` command. */
export interface ProjectSummary {
    /** Stable numeric project identifier. */
    id: number;
    /** Display name. */
    name: string;
    /** Absolute canonical project root. */
    root: string;
    /** Registration time as an RFC 3339 UTC string. */
    createdAt: string;
    /** Last metadata change as an RFC 3339 UTC string. */
    updatedAt: string;
}
