/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: settings.ts
 * Author: Ahmet Kiremitci
 * Description: English strings for the settings screen
 */

export const settings = {
    eyebrow: 'Preferences',
    refresh: 'Refresh',
    refreshing: 'Refreshing…',
    browserPreviewNote:
        'The desktop backend is not attached; version and data directory details are preview values.',
    themeTitle: 'Color theme',
    themeLegend: 'Choose a theme',
    themeHint: 'Applies immediately, here and in the header toggle, and is stored on this machine.',
    languageTitle: 'Interface language',
    languageLegend: 'Choose a language',
    languageHint:
        'Applies immediately, here and in the header switcher, and is stored on this machine.',
    appInfoTitle: 'Application information',
    appInfoLoading: 'Loading application information…',
    appInfoErrorTitle: 'Application information could not be read',
    productName: 'Product',
    version: 'Version',
    tauriVersion: 'Tauri runtime',
    tauriUnavailable: 'Not reported',
    dataTitle: 'Data directory',
    dataHint:
        'AgentUndo keeps its database and snapshots here. This screen only reports the location; it never creates or changes anything.',
    dataLoading: 'Resolving the data directory…',
    dataErrorTitle: 'The data directory could not be read',
    dataPath: 'Path',
    dataState: 'Status',
    dataPresent: 'Present',
    dataMissing: 'Missing',
    dataMissingHint:
        'The directory does not exist on disk. AgentUndo creates it the first time it stores data; opening this screen creates nothing.',
    retry: 'Retry',
    policyTitle: 'Safety safeguards',
    policyIntro:
        'Every apply goes through the same checks. No screen or preference in AgentUndo can switch them off.',
    policyConfirm:
        'Explicit confirmation: a plan is applied only after you confirm that you reviewed it.',
    policyFingerprint:
        'Fingerprint check: an apply is bound to the fingerprint of the plan you previewed and is refused when the plan changed in the meantime.',
    policyResolutions:
        'Per-file conflicts: each conflicted file is resolved on its own as keep current, restore anyway or abort.',
    policyFooter:
        'These safeguards are enforced by the backend, not by this screen. No setting, toggle or preference weakens them.',
    monitorTitle: 'Background monitoring',
    monitorHint:
        'AgentUndo keeps monitoring while the window is closed and stays in the system tray. Closing the window hides it; quitting from the tray stops the process.',
    monitorLoading: 'Reading the monitoring state…',
    monitorErrorTitle: 'The monitoring state could not be read',
    monitorState: 'State',
    monitorActive: 'Active',
    monitorPaused: 'Paused',
    monitorWatcher: 'File watcher',
    monitorOn: 'Enabled',
    monitorOff: 'Disabled',
    monitorWatchedProjects: 'Watched projects',
    monitorLastRecorded: 'Last recorded',
    monitorWatcherErrorTitle: 'File watcher error',
    monitorPause: 'Pause monitoring',
    monitorResume: 'Resume monitoring',
    watcherLabel: 'Watch project files (experimental)',
    watcherHint:
        'Off by default. When enabled, changes made while AgentUndo runs are recorded as change sets whose agent is unknown, because a file event carries no agent identity. Build output and internal state directories are ignored.',
    pauseHint:
        'While paused, nothing new is recorded. Already recorded history is never changed or deleted, and a recording that is in progress is allowed to finish. Changes made during the pause are not reconstructed retroactively: after resuming, the next observed change of a file is compared against its last recorded revision, so the real current difference is recorded then and history never claims a change nobody made.',
    startupTitle: 'Start at login',
    startupHint:
        'Starts AgentUndo automatically when you sign in. The tray opens first; no window is shown unless you open it.',
    startupLoading: 'Reading the auto-start state…',
    startupErrorTitle: 'The auto-start state could not be read',
    autostartLabel: 'Start AgentUndo at login',
    autostartUnsupported:
        'Auto-start is not supported on this platform. The setting is left untouched.',
    integrationsTitle: 'AI tool integrations',
    integrationsHint:
        'Each adapter is independent and read-only. AgentUndo reads only what a tool already wrote; it never changes a tool configuration, installs a plugin or installs a hook. A tool that is missing or broken never blocks the others.',
    integrationsLoading: 'Reading the tool adapters…',
    integrationsErrorTitle: 'The tool adapters could not be read',
    integrationsEmpty: 'No tool adapters are bundled in this build.',
    integrationsEnabled: 'Enabled',
    integrationsDisabled: 'Disabled',
    integrationsInstalled: 'Installed',
    integrationsNotInstalled: 'Not detected',
    integrationsVersion: 'Version',
    integrationsLastEvent: 'Last event',
    integrationsNoEvent: 'No event yet',
    integrationsError: 'Last error',
    integrationsNote: 'Note',
    integrationsSetup: 'Setup',
    integrationsCapabilities: 'Capabilities',
    integrationsNoSetup: 'No setup steps.',
    integrationsToggleFailed: 'The adapter switch could not be changed',
    integrationsLiveEvents: 'Live events',
    integrationsAwaitingEvents: 'Waiting for the tool to report an event.',
    integrationsClearEvents: 'Clear',
    integrationStatus: {
        supported: 'Supported',
        partial: 'Partial',
        unsupported: 'Unsupported',
    },
    capability: {
        'tool-detection': 'Tool detection',
        'agent-detection': 'Agent detection',
        'subagent-detection': 'Subagent detection',
        'model-detection': 'Model detection',
        'provider-detection': 'Provider detection',
        'router-detection': 'Router detection',
        'session-detection': 'Session detection',
        'task-detection': 'Task detection',
        'file-changes': 'File changes',
        'model-changes': 'Model changes',
        'agent-changes': 'Agent changes',
        'run-state': 'Run state',
        'token-usage': 'Token usage',
        'realtime-events': 'Realtime events',
    },
};
