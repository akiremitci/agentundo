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
    standardsScan: 'standards_scan',
    appVersion: 'app_version',
    storageInfo: 'storage_info',
    listProjects: 'list_projects',
    registerProject: 'register_project',
    removeProject: 'remove_project',
    activityPage: 'activity_page',
    activityDetail: 'activity_detail',
    activityAgents: 'activity_agents',
    recoveryStatus: 'recovery_status',
    recoveryHistory: 'recovery_history',
    listSessions: 'list_sessions',
    recoveryPlan: 'recovery_plan',
    recoveryApply: 'recovery_apply',
    recoveryCrashRecover: 'recovery_crash_recover',
    recoveryTree: 'recovery_tree',
    // Standards profiles (P3-7E)
    listProfiles: 'list_profiles',
    createProfile: 'create_profile',
    updateProfile: 'update_profile',
    deleteProfile: 'delete_profile',
    duplicateProfile: 'duplicate_profile',
    setProjectProfile: 'set_project_profile',
    // Desktop lifecycle (P3-9)
    monitorStatus: 'monitor_status',
    monitorSetPaused: 'monitor_set_paused',
    monitorSetWatcher: 'monitor_set_watcher',
    startupStatus: 'startup_status',
    startupSetAutostart: 'startup_set_autostart',
    desktopSetLocale: 'desktop_set_locale',
    // Tool integrations (P3-11)
    integrationStatus: 'integration_status',
    integrationSetEnabled: 'integration_set_enabled',
    // Live monitoring (P3-13)
    liveSnapshot: 'live_snapshot',
    liveEvents: 'live_events',
    // AI review (P3-14)
    reviewCategories: 'ai_review_categories',
    reviewPreview: 'ai_review_preview',
    reviewStart: 'ai_review_start',
    reviewCancel: 'ai_review_cancel',
    reviewHistory: 'ai_review_history',
    reviewDetail: 'ai_review_detail',
    reviewFileDiff: 'ai_review_file_diff',
    findingStatus: 'ai_finding_status',
    findingHistory: 'ai_finding_history',
    providerList: 'ai_provider_list',
    providerSave: 'ai_provider_save',
    providerDelete: 'ai_provider_delete',
    providerModelsSave: 'ai_provider_models_save',
    providerRefreshModels: 'ai_provider_refresh_models',
    // Code improvement (P3-15)
    improvementPreview: 'improvement_preview',
    improvementStart: 'improvement_start',
    improvementCancel: 'improvement_cancel',
    improvementHistory: 'improvement_history',
    improvementDetail: 'improvement_detail',
    improvementProposalStatus: 'improvement_proposal_status',
    improvementApplyPreview: 'improvement_apply_preview',
    improvementApply: 'improvement_apply',
    improvementChangePlan: 'improvement_change_plan',
    improvementChangeApply: 'improvement_change_apply',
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

/** Result of the `storage_info` command. */
export interface StorageInfoDto {
    /** Absolute path of the AgentUndo data directory as resolved by the shell. */
    dataDir: string;
    /** Whether the data directory currently exists on disk. */
    exists: boolean;
}

export interface StandardsFindingDto {
    ruleId: string;
    severity: 'error' | 'warning';
    path: string;
    line: number | null;
    message: string;
}

export interface StandardsRuleDto {
    id: string;
    title: string;
    description: string;
    severity: 'error' | 'warning';
}

export interface StandardsCountsDto {
    errors: number;
    warnings: number;
}

export interface StandardsScanReportDto {
    projectId: number;
    root: string;
    scannedFiles: number;
    skippedFiles: number;
    findings: readonly StandardsFindingDto[];
    rules: readonly StandardsRuleDto[];
    counts: StandardsCountsDto;
    truncated: boolean;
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

/** Result of the `remove_project` command. */
export interface ProjectRemovalSummary {
    /** Identifier the caller asked to remove. */
    id: number;
    /**
     * `true` when an active project is now hidden from the registry.
     *
     * `false` means the identifier is unknown or the project had already been
     * removed. Removal is registry-only: the project folder, its files and all
     * recorded history are never touched.
     */
    removed: boolean;
}

/** Request payload of the `activity_page` command. */
export interface ActivityRequestDto {
    /** Restricts the history to one project; `null` browses every project. */
    projectId: number | null;
    /** Restricts the history to one agent; `null` keeps every agent. */
    agent: string | null;
    /**
     * Restricts the history to one provider; `null` keeps every provider.
     *
     * Optional because the backend treats a missing value exactly like `null`.
     */
    provider?: string | null;
    /** Restricts the history to one model; `null` keeps every model. */
    model?: string | null;
    /**
     * Restricts the history to one task reference; `null` keeps every task.
     *
     * The backend scopes the comparison to the project, so two projects that
     * reuse one reference never merge.
     */
    taskRef?: string | null;
    /**
     * Case-sensitive substring of a project-relative file path; `null` keeps
     * every change set. The backend normalizes the value.
     */
    filePath: string | null;
    /** Number of entries to skip. */
    offset: number;
    /** Requested page size; the backend bounds it. */
    limit: number;
}

/** One recorded change set as listed by the activity history. */
export interface ActivityEntryDto {
    /** Identifier of the recorded change set; the key of the detail lookup. */
    changeSetId: number;
    /** Project the change set belongs to. */
    projectId: number;
    /** Session that recorded the change set. */
    sessionId: number;
    /**
     * Agent operation the change set describes.
     *
     * This is the agent's operation record, not a recovery journal operation.
     */
    operationId: number;
    /** Agent recorded on the session, when the session has one. */
    agentName: string | null;
    /**
     * Provider recorded on the operation, when one was recorded.
     *
     * The value is forwarded exactly as stored. `null` means "not recorded",
     * never "recorded as empty"; older backends that predate the tracking fields
     * omit the key, which reads the same way.
     */
    provider?: string | null;
    /** Model recorded on the operation, when one was recorded. */
    model?: string | null;
    /** Task reference recorded on the session, when one was recorded. */
    taskRef?: string | null;
    /** Creation time of the change set as an RFC 3339 UTC string. */
    createdAt: string;
    /** Number of files the change set touched. */
    fileCount: number;
    /** Number of files the change set created. */
    createdCount: number;
    /** Number of files the change set modified. */
    modifiedCount: number;
    /** Number of files the change set deleted. */
    deletedCount: number;
}

/** One page of the activity history plus the total number of matches. */
export interface ActivityPageDto {
    /** Entries of this page, newest first. */
    entries: ActivityEntryDto[];
    /** Number of entries matching the filters, across every page. */
    total: number;
}

/** Kind of a single file change. */
export type ActivityFileKind = 'created' | 'modified' | 'deleted';

/** One changed file of a change set, as shown in the detail panel. */
export interface ActivityFileDto {
    /** Project-relative portable path, for example `src/lib.rs`. */
    path: string;
    /** Change kind. */
    kind: ActivityFileKind;
    /**
     * Permission bits recorded before the change; `null` for an absent file or
     * for legacy data whose bits were never stored.
     */
    beforeMode: number | null;
    /** Permission bits recorded after the change; `null` mirrors `beforeMode`. */
    afterMode: number | null;
    /** Size in bytes before the change; `null` when the file did not exist. */
    beforeSize: number | null;
    /** Size in bytes after the change; `null` when the file did not exist. */
    afterSize: number | null;
}

/** Full detail of one activity entry: its context and every changed file. */
export interface ActivityChangeSetDto {
    /** Identifier of the change set. */
    changeSetId: number;
    /** Project the change set belongs to. */
    projectId: number;
    /** Session that recorded the change set. */
    sessionId: number;
    /** Agent operation the change set describes. */
    operationId: number;
    /** Creation time of the change set as an RFC 3339 UTC string. */
    createdAt: string;
    /** Every changed file, in the order the change set recorded them. */
    files: ActivityFileDto[];
}

/** Direction of a recovery request. */
export type RecoveryDirection = 'undo' | 'redo';

/**
 * Scope kinds offered by the recovery screen.
 *
 * `sessionTree` is the camelCase spelling used by the screen and the route
 * prefill; {@link toScopeRequest} maps it to the `session_tree` tag the backend
 * deserializes, so the wire vocabulary stays snake_case.
 */
export type RecoveryScopeKind =
    | 'project'
    | 'agent'
    | 'session'
    | 'sessionTree'
    | 'task'
    | 'file'
    | 'operation'
    | 'changeSet'
    | 'tool'
    | 'toolInstance'
    | 'agentId'
    | 'agentSubtree'
    | 'provider'
    | 'router'
    | 'model'
    | 'executionSegment';

/**
 * `kind` tag of a scope request as the backend deserializes it.
 *
 * The values are the `snake_case` tags of the engine's `Selection` enum.
 */
export type RecoveryScopeRequestKind =
    | 'project'
    | 'agent'
    | 'session'
    | 'session_tree'
    | 'task'
    | 'file'
    | 'operation'
    | 'change_set'
    | 'tool'
    | 'tool_instance'
    | 'agent_id'
    | 'agent_subtree'
    | 'provider'
    | 'router'
    | 'model'
    | 'execution_segment'
    | 'file_change'
    | 'multiple';

/** Scope value sent over the IPC boundary: a name, path or identifier. */
export type RecoveryScopeValue = string | number;

/** Scope sent with a plan or apply request. */
export interface RecoveryScopeRequestDto {
    /** Scope kind, in the backend's snake_case vocabulary. */
    kind: RecoveryScopeRequestKind;
    /** Scope value; omitted for project scope. */
    value?: RecoveryScopeValue;
    /** Agent a model scope is narrowed to. */
    agentId?: number;
    /** Tool a model scope is narrowed to. */
    tool?: string;
    /** Router a model scope is narrowed to. */
    router?: string;
    /** Whether a model scope selects only records without a router. */
    routerUnset?: boolean;
    /** Change set a `file_change` scope narrows to. */
    changeSetId?: number;
    /** Entries of a `multiple` scope. */
    selections?: readonly RecoveryScopeRequestDto[];
}

/** Scope echoed back by the backend. */
export interface RecoveryScopeDto {
    /** Requested or resolved scope kind. */
    kind: string;
    /** Text form of the scope value, or `null` when the scope has none. */
    value: string | null;
}

/** What the apply step does with one file. */
export type RecoveryFileAction = 'restore' | 'delete' | 'keep_current' | 'restore_anyway';

/** Resolution options offered for a conflict. */
export type RecoveryConflictOption = 'keep_current' | 'restore_anyway' | 'abort';

/** One planned file action. */
export interface RecoveryPlannedFileDto {
    /** Project-relative path. */
    path: string;
    /** Planned action. */
    action: RecoveryFileAction;
    /** Whether the file already matches the target state. */
    isIdempotent: boolean;
    /** Whether the file conflicts with the recorded state. */
    hasConflict: boolean;
    /** Explanation of the conflict, when one was detected. */
    conflictReason: string | null;
    /** Resolution options offered for this file. */
    conflictOptions: RecoveryConflictOption[];
    /** Unified-style preview of the content change. */
    diffPreview: string;
    /** Content hash observed on disk while planning. */
    currentHash: string | null;
    /** Content hash the action restores. */
    targetHash: string | null;
    /** Content hash recorded for the state the operation starts from. */
    expectedHash: string | null;
    /** Executable bit the restored file must have. */
    targetExecutable: boolean;
    /**
     * Permission bits the apply step will give the restored file.
     *
     * The value is the recorded permissions masked to `0o7777`. `null` marks a
     * legacy change whose bits were never recorded: an existing file keeps its
     * current bits and an absent file gets a private default.
     */
    targetMode: number | null;
    /** Per-hunk view when the file can be restored at hunk level. */
    merge: RecoveryHunkMergeDto | null;
}

/** Hunk level view of one planned file. */
export interface RecoveryHunkMergeDto {
    /** Snapshot hash of the recorded expected state. */
    expectedSnapshot: string;
    /** Snapshot hash of the recorded target state. */
    targetSnapshot: string;
    /** Every recorded hunk with its safety and selection state. */
    hunks: RecoveryHunkDto[];
}

/** One recorded hunk of a hunk level restore. */
export interface RecoveryHunkDto {
    /** Zero-based index in the recorded diff. */
    index: number;
    /** Unified header of this hunk. */
    header: string;
    /** Unified diff body of this hunk only. */
    diff: string;
    /** Whether the previewed plan restores this hunk. */
    selected: boolean;
    /** Whether the hunk can be restored without guessing. */
    safe: boolean;
    /** Why the hunk cannot be selected; `null` when it is safe. */
    reason: string | null;
}

/** Hunk indices selected for one file of a plan. */
export interface RecoveryHunkSelectionDto {
    /** Project-relative portable path. */
    path: string;
    /** Zero-based hunk indices selected by the user. */
    indices: number[];
}

/** One conflict raised by a plan. */
export interface RecoveryPlanConflictDto {
    /** Project-relative path. */
    path: string;
    /** Why the conflict occurred. */
    reason: string;
    /** Resolution options offered for this path. */
    options: RecoveryConflictOption[];
}

/** Dry-run plan returned by `recovery_plan`. */
export interface RecoveryPlanDto {
    /** Undo or redo. */
    direction: RecoveryDirection;
    /** Whether the plan is a redo plan. */
    isRedo: boolean;
    /** Project the plan belongs to. */
    projectId: number;
    /** Scope the caller requested. */
    requestedScope: RecoveryScopeDto;
    /** Scope the engine actually planned for. */
    resolvedScope: RecoveryScopeDto;
    /** Change sets included in the plan. */
    changeSetIds: number[];
    /** Human readable plan summary. */
    summary: string;
    /** Stable plan fingerprint. */
    fingerprint: string;
    /** Per-file actions, ordered by path. */
    files: RecoveryPlannedFileDto[];
    /** Conflicts detected while planning. */
    conflicts: RecoveryPlanConflictDto[];
    /** Number of files that would be written or removed. */
    actionableCount: number;
    /** Number of files already in their target state. */
    idempotentCount: number;
}

/** Level of the hierarchical tracking tree. */
export type RecoveryTreeLevel = 'tool' | 'agent' | 'model' | 'segment' | 'change_set';

/** Parent node whose children the tracking tree loads. */
export interface RecoveryTreeRequestDto {
    /** Parent level; omitted for the tool level. */
    level?: RecoveryTreeLevel;
    /** Effective tool key of the parent. */
    tool?: string;
    /** Effective tool instance key of the parent. */
    instance?: string;
    /** Effective agent id of the parent. */
    agentId?: number;
    /** Effective provider of the parent. */
    provider?: string;
    /** Effective model of the parent. */
    model?: string;
    /** Effective router of the parent. */
    router?: string;
    /** Execution segment id of the parent. */
    segmentId?: number;
    /** Only one tool; `unknown` selects unreported tools. */
    filterTool?: string;
    /** Only one agent name; `unknown` selects unreported agents. */
    filterAgent?: string;
    /** Only one provider; `unknown` selects unreported providers. */
    filterProvider?: string;
    /** Only one model; `unknown` selects unreported models. */
    filterModel?: string;
    /** Only one router; `unknown` selects unreported routers. */
    filterRouter?: string;
    /** Case-insensitive search over file paths and identity labels. */
    search?: string;
    /** Inclusive lower bound of the change set time, in milliseconds. */
    fromMs?: number;
    /** Inclusive upper bound of the change set time, in milliseconds. */
    toMs?: number;
    /** Page start. */
    offset?: number;
    /** Page size. */
    limit?: number;
}

/** One aggregated node of the tracking tree. */
export interface RecoveryTreeNodeDto {
    /** Stable key inside the project. */
    key: string;
    /** Node level. */
    level: RecoveryTreeLevel;
    /** Display label. */
    label: string;
    /** Effective tool key. */
    tool: string | null;
    /** Effective tool display name. */
    toolDisplay: string | null;
    /** Effective tool instance key. */
    instance: string | null;
    /** Effective agent id. */
    agentId: number | null;
    /** Effective agent name. */
    agentName: string | null;
    /** Effective agent kind. */
    agentKind: string | null;
    /** Parent agent id. */
    parentAgentId: number | null;
    /** Effective provider. */
    provider: string | null;
    /** Effective model. */
    model: string | null;
    /** Effective router. */
    router: string | null;
    /** Execution segment id. */
    segmentId: number | null;
    /** Segment ordinal inside its session. */
    ordinal: number | null;
    /** Session id of a leaf. */
    sessionId: number | null;
    /** Task reference of a leaf's session. */
    taskRef: string | null;
    /** Change set id of a leaf. */
    changeSetId: number | null;
    /** Distinct sessions behind the node. */
    sessionCount: number;
    /** Distinct segments behind the node. */
    segmentCount: number;
    /** Distinct operations behind the node. */
    operationCount: number;
    /** Change sets behind the node. */
    changeSetCount: number;
    /** File changes behind the node. */
    fileCount: number;
    /** Recorded insertions. */
    insertions: number;
    /** Recorded deletions. */
    deletions: number;
    /** Whether every file change carries line counts. */
    lineStatsComplete: boolean;
    /** Earliest activity, in milliseconds. */
    firstAt: number | null;
    /** Newest activity, in milliseconds. */
    lastAt: number | null;
    /** Whether an undo can target this change set. */
    undoable: boolean;
    /** Whether a redo can target this change set. */
    redoable: boolean;
    /** Whether the newest undo moved only some recorded hunks. */
    partiallyUndone: boolean;
    /** Whether the identity was never reported by the tool. */
    unknownAttribution: boolean;
}

/** One page of tracking tree children. */
export interface RecoveryTreePageDto {
    /** Nodes of the requested level, newest activity first. */
    nodes: RecoveryTreeNodeDto[];
    /** Total nodes of this level matching the query. */
    total: number;
}

/** Journaled file action kind. */
export type RecoveryFileActionKind = 'restore' | 'delete' | 'rename';

/** Journaled file action status. */
export type RecoveryFileActionStatus =
    | 'pending'
    | 'applied'
    | 'skipped'
    | 'conflict'
    | 'failed';

/** One journaled file action. */
export interface RecoveryFileActionDto {
    /** Project-relative path. */
    path: string;
    /** Action kind. */
    action: RecoveryFileActionKind;
    /** Current per-file outcome. */
    status: RecoveryFileActionStatus;
    /** Hash expected before the action ran. */
    expectedCurrentHash: string | null;
    /** Hash the action restored. */
    targetHash: string | null;
    /** Explanation recorded for a conflict. */
    conflictReason: string | null;
    /** When the action was applied. */
    appliedAt: string | null;
}

/** Journaled operation kind. */
export type RecoveryOperationKind = 'undo' | 'redo';

/** Journaled operation status. */
export type RecoveryOperationStatus =
    | 'planned'
    | 'applying'
    | 'applied'
    | 'failed'
    | 'rolled_back';

/** One journaled recovery operation. */
export interface RecoveryOperationDto {
    /** Journal row identifier. */
    id: number;
    /** Project the operation belongs to. */
    projectId: number;
    /** Undo or redo. */
    kind: RecoveryOperationKind;
    /** Lifecycle status. */
    status: RecoveryOperationStatus;
    /** JSON description of the selected scope. */
    scopeJson: string;
    /** Plan fingerprint recorded with the operation. */
    fingerprint: string;
    /** Change set the operation targets, when any. */
    targetChangeSetId: number | null;
    /** Journaled operation this redo reverts, when any. */
    redoOf: number | null;
    /** When the operation was planned. */
    createdAt: string;
    /** When the operation started writing to disk. */
    startedAt: string | null;
    /** When the operation reached a terminal state. */
    finishedAt: string | null;
    /** Failure or rollback explanation. */
    errorMessage: string | null;
    /** Number of file actions in the operation. */
    fileCount: number;
    /** Per-file outcomes. */
    fileActions: RecoveryFileActionDto[];
}

/** Per-status counts returned by `recovery_status`. */
export interface RecoveryStatusDto {
    /** Project the summary describes. */
    projectId: number;
    /** Number of planned operations. */
    planned: number;
    /** Number of operations currently applying. */
    applying: number;
    /** Number of successfully applied operations. */
    applied: number;
    /** Number of failed operations. */
    failed: number;
    /** Number of rolled-back operations. */
    rolledBack: number;
    /** Total number of journaled operations. */
    total: number;
    /** Newest operation, when any. */
    latest: RecoveryOperationDto | null;
    /**
     * Whether a cross-process project lock is present.
     *
     * A lock whose content cannot be parsed also counts as held.
     */
    lockHeld: boolean;
    /** Pid recorded by the lock holder, when the lock is attributable. */
    lockHolderPid: number | null;
    /** Age of the lock in milliseconds, when the lock is attributable. */
    lockHolderAgeMs: number | null;
    /** Whether the recorded pid belongs to this very process, when attributable. */
    lockHolderOwnsProcess: boolean | null;
    /**
     * Liveness of the recorded lock owner, when the lock is attributable.
     *
     * `null` means no lock is present or its content cannot be parsed.
     */
    lockHolderLiveness: 'alive' | 'dead' | 'unknown' | null;
    /**
     * Whether the next lock acquisition would take the lock over as stale.
     *
     * An unattributable lock is reported as not stale.
     */
    lockStale: boolean;
    /** Newest recorded change set of the project, when any. */
    latestChangeSetId: number | null;
}

/** A session that recorded changes in a project. */
export interface RecoverySessionDto {
    /** Session identifier. */
    id: number;
    /** Agent recorded on the session, when known. */
    agent: string | null;
    /** Number of change sets recorded for the session. */
    changeSetCount: number;
    /** Creation time of the newest change set of the session. */
    latestChangeAt: string;
}

/** High-level result of an apply attempt. */
export type RecoveryApplyResult = 'applied' | 'conflict' | 'rolled_back' | 'failed';

/** Per-file result of an apply attempt. */
export type RecoveryFileApplyResult = 'applied' | 'skipped' | 'conflict' | 'failed';

/** Outcome of `recovery_apply`. */
export interface RecoveryApplyOutcomeDto {
    /** High-level result. */
    result: RecoveryApplyResult;
    /** Journal operation created for this attempt, when one was created. */
    operationId: number | null;
    /** Human readable explanation of the result. */
    message: string;
    /** Per-file outcomes keyed by project-relative path. */
    fileResults: Record<string, RecoveryFileApplyResult>;
    /** Conflicts that blocked the attempt, or that were explicitly overridden. */
    conflicts: RecoveryPlanConflictDto[];
    /** Safety snapshots taken before a restore-anyway overwrite. */
    safetySnapshots: Record<string, string>;
    /** Number of safety snapshots taken. */
    safetySnapshotCount: number;
}

/** Request payload of `recovery_plan`. */
export interface RecoveryPlanRequestDto {
    /** Undo or redo. */
    direction: RecoveryDirection;
    /** Scope to plan for. */
    scope: RecoveryScopeRequestDto;
    /** Explicit hunk selection per project-relative path. */
    hunkSelections?: RecoveryHunkSelectionDto[];
}

/** Request payload of `recovery_apply`. */
export interface RecoveryApplyRequestDto {
    /** Undo or redo. */
    direction: RecoveryDirection;
    /** Scope to apply. */
    scope: RecoveryScopeRequestDto;
    /**
     * Permission to overwrite content that changed outside AgentUndo.
     *
     * Kept for backward compatibility; per-file resolutions take precedence.
     */
    allowRestoreAnyway: boolean;
    /**
     * Fingerprint of the plan the user previewed.
     *
     * A mismatch makes the backend refuse the apply before anything is written.
     */
    fingerprint: string | null;
    /** Per-file conflict resolutions keyed by project-relative path. */
    resolutions: RecoveryConflictResolutionDto[];
    /**
     * Hunk selection the previewed plan used.
     *
     * Apply rebuilds the plan from this selection so the verified fingerprint
     * describes exactly what the user reviewed.
     */
    hunkSelections?: RecoveryHunkSelectionDto[];
    /** Explicit user confirmation; the backend refuses to apply without it. */
    confirm: boolean;
}

/** Resolution carried by an apply request for one conflicted path. */
export interface RecoveryConflictResolutionDto {
    /** Project-relative path this resolution applies to. */
    path: string;
    /** Resolution chosen for the path. */
    resolution: RecoveryConflictOption;
}
/** Category of a standards rule. */
export type RuleCategory = 'file-header' | 'repository' | 'commit-message' | 'language' | 'security' | 'custom';

/** Severity of a rule. */
export type RuleSeverity = 'error' | 'warning';

/** Rule data as returned by the backend. */
export interface ProfileRuleDto {
    /** Stable rule identifier (e.g., "AU-HDR-001"). */
    id: string;
    /** Severity of findings this rule produces. */
    severity: RuleSeverity;
    /** Whether the rule is enabled in this profile. */
    enabled: boolean;
    /** Short English title shown next to a finding. */
    title: string;
    /** What the rule requires, in one or two sentences. */
    description: string;
    /** Category for grouping in the UI. */
    category: RuleCategory;
    /** Optional JSON parameters for parametric rules. */
    params: unknown;
}

/** Standards profile as returned by the backend. */
export interface StandardsProfileDto {
    /** Unique profile identifier (slug-like). */
    id: string;
    /** Human-readable profile name. */
    name: string;
    /** Profile description. */
    description: string;
    /** Profile version number. */
    version: number;
    /** Base profile ID for inheritance, null for root profiles. */
    baseProfile: string | null;
    /** Whether this is a built-in profile shipped with AgentUndo. */
    isBuiltin: boolean;
    /** Creation timestamp as Unix milliseconds. */
    createdAt: number;
    /** Last update timestamp as Unix milliseconds. */
    updatedAt: number;
    /** Rules belonging to this profile. */
    rules: ProfileRuleDto[];
}

/** Request payload for creating a custom profile. */
export interface CreateProfileRequestDto {
    /** Profile identifier (slug-like, user-provided). */
    id: string;
    /** Human-readable profile name. */
    name: string;
    /** Profile description. */
    description: string;
    /** Optional base profile ID for inheritance. */
    baseProfile: string | null;
    /** Rules to include in the profile. */
    rules: ProfileRuleDto[];
}

/** Request payload for updating a custom profile. */
export interface UpdateProfileRequestDto {
    /** Human-readable profile name. */
    name: string;
    /** Profile description. */
    description: string;
    /** Optional base profile ID for inheritance. */
    baseProfile: string | null;
    /** Rules to include in the profile. */
    rules: ProfileRuleDto[];
}

/**
 * Request payload for duplicating a profile.
 *
 * The source may be built-in or custom; the backend copies its name,
 * description and rules into a new custom profile and never modifies the
 * source itself.
 */
export interface DuplicateProfileRequestDto {
    /** Identifier of the profile to copy. */
    profileId: string;
    /** Identifier of the new custom profile (slug-like, user-provided). */
    newId: string;
    /**
     * Optional name of the copy; when omitted the backend keeps the source
     * name. A provided value must be non-empty.
     */
    name?: string | null;
}

/** Response of the duplicate command: the newly created profile. */
export type DuplicateProfileResponseDto = StandardsProfileDto;

/** Response of the profile list command. */
export interface ListProfilesResponseDto {
    /** All available profiles. */
    profiles: StandardsProfileDto[];
    /**
     * The project's stored assignment as returned by `list_profiles`:
     * `null` means no profile is assigned (the project is not configured for
     * standards checks); any ID, including `neutral`, is an explicit assignment.
     */
    selectedProfileId: string | null;
}

/** Request to set the active profile for a project. */
export interface SetProjectProfileRequestDto {
    /** Project identifier. */
    projectId: number;
    /** Profile ID to assign, or `null` to clear the assignment (project becomes not configured). */
    profileId: string | null;
}

/** Response of the set project profile command. */
export interface SetProjectProfileResponseDto {
    /** The project that was updated. */
    projectId: number;
    /** The profile ID that was assigned (null = the assignment was cleared). */
    profileId: string | null;
}

/** Result of deleting a custom profile. */
export interface DeleteProfileResponseDto {
    /** The profile ID that was deleted. */
    id: string;
    /** Whether the deletion succeeded. */
    deleted: boolean;
}

/**
 * Global monitoring state.
 *
 * `paused` means no new changes are recorded; recorded history is untouched.
 */
export type MonitorStateDto = 'active' | 'paused';

/** Snapshot of the background monitor. */
export interface MonitorStatusDto {
    /** Current global monitoring state. */
    state: MonitorStateDto;
    /** Whether the user enabled the experimental file watcher. */
    watcherEnabled: boolean;
    /** Whether the watcher thread is actually running. */
    watcherRunning: boolean;
    /** Number of project roots currently watched. */
    watchedProjects: number;
    /** RFC 3339 time of the newest change set the watcher recorded. */
    lastRecordedAt: string | null;
    /** Last watcher error, shown instead of hiding a failure. */
    lastError: string | null;
}


/** Support level of one capability, as proven by the adapter. */
export type IntegrationCapabilityStatus = 'supported' | 'partial' | 'unsupported';

/** One capability row of an adapter's honest capability matrix. */
export interface IntegrationCapabilityRowDto {
    /** Stable capability key such as `tool-detection` or `file-changes`. */
    capability: string;
    /** What the adapter can actually report. */
    status: IntegrationCapabilityStatus;
    /** How the fact is learned, when supported. */
    mechanism: string | null;
}

/** One adapter as shown in the integration management screen. */
export interface IntegrationAdapterDto {
    /** Stable tool key. */
    tool: string;
    /** Display name. */
    displayName: string;
    /** Whether the tool's local data was detected. */
    installed: boolean;
    /** Reported tool version, when a record exposes one. */
    version: string | null;
    /** Whether the adapter is enabled. */
    enabled: boolean;
    /** Last adapter error, shown instead of hiding a failure. */
    lastError: string | null;
    /** Time of the last event in Unix milliseconds. */
    lastEventAt: number | null;
    /** Every capability, with its honest support level. */
    capabilities: readonly IntegrationCapabilityRowDto[];
    /** Limitation note from detection. */
    note: string | null;
    /** Steps the user may take to make the adapter useful. */
    setupSteps: readonly string[];
}

/** One live event emitted by the integration runtime. */
export interface IntegrationLiveEventDto {
    /** Stable event kind such as `session.started` or `file.changed`. */
    kind: string;
    /** Stable tool key. */
    tool: string;
    /** Project the event belongs to. */
    projectId: number;
    /** Adapter session reference, when the event has one. */
    session: string | null;
    /** Agent name, when reported. */
    agent: string | null;
    /** Router, when reported. */
    router: string | null;
    /** Provider, when reported. */
    provider: string | null;
    /** Model, when reported. */
    model: string | null;
    /** Observation time in Unix milliseconds. */
    at: number;
    /** Human readable detail for errors and notes. */
    message: string | null;
}

/** Auto-start state as reported by the operating system. */
export interface StartupStatusDto {
    /** Whether the OS currently starts AgentUndo at login. */
    autostartEnabled: boolean;
    /** Whether the current platform supports the auto-start API. */
    autostartSupported: boolean;
    /** Diagnostic message when the OS check itself failed. */
    message: string | null;
}

/** Time window offered by the Live Monitoring screen. */
export type LiveWindowKey = '5m' | '15m' | '30m' | '1h' | 'today' | 'session';

/** Identity narrowing shared by the snapshot and the event stream. */
export interface LiveFilterDto {
    /** Effective tool key; `unknown` selects unreported tools. */
    tool?: string;
    /** Effective tool instance key; an empty string selects "no instance". */
    instance?: string;
    /** Effective agent id; a negative id selects unreported agents. */
    agentId?: number;
    /** Effective agent name; `unknown` selects unreported agents. */
    agent?: string;
    /** Effective provider; `unknown` selects unreported providers. */
    provider?: string;
    /** Effective model; `unknown` selects unreported models. */
    model?: string;
    /** Effective router; `unknown` selects unreported routers. */
    router?: string;
    /** Session id. */
    session?: number;
    /** Task reference. */
    task?: string;
}

/** Request of one live snapshot. */
export interface LiveSnapshotRequestDto {
    projectId: number | null;
    fromMs: number;
    toMs: number;
    bucketMs: number;
    activeWindowMs?: number;
    filter: LiveFilterDto;
}

/** Token usage counters. `supported` is false when no segment reported usage. */
export interface LiveTokenUsageDto {
    input: number;
    output: number;
    reportingSegments: number;
    supported: boolean;
}

/** Counters of one live window. */
export interface LiveCountsDto {
    monitoredProjects: number;
    detectedTools: number;
    connectedTools: number;
    activeTools: number;
    activeAgents: number;
    activeSubagents: number;
    activeModels: number;
    activeSessions: number;
    activeTasks: number;
    changedFiles: number;
    recordedOperations: number;
    changeSets: number;
    linesAdded: number;
    linesRemoved: number;
    incompleteLineStats: number;
    modelSwitches: number;
    recoveryConflicts: number;
    recoveryApplied: number;
    tokenUsage: LiveTokenUsageDto;
}

/** One agent card. */
export interface LiveAgentDto {
    projectId: number;
    tool: string | null;
    toolDisplay: string | null;
    instance: string | null;
    agentId: number | null;
    agentName: string | null;
    agentKind: string | null;
    parentAgentId: number | null;
    sessionId: number;
    parentSessionId: number | null;
    taskRef: string | null;
    segmentId: number;
    ordinal: number;
    router: string | null;
    provider: string | null;
    model: string | null;
    requestedModel: string | null;
    runState: string | null;
    state: string;
    startedAt: number;
    endedAt: number | null;
    lastObservedAt: number | null;
    sessionStartedAt: number;
    durationMs: number;
    changeSets: number;
    changedFiles: number;
    insertions: number;
    deletions: number;
    tokensInput: number;
    tokensOutput: number;
    active: boolean;
}

/** One bucket of the activity series. */
export interface LiveBucketDto {
    startMs: number;
    changeSets: number;
    changedFiles: number;
    insertions: number;
    deletions: number;
    operations: number;
    tokensInput: number;
    tokensOutput: number;
}

/** One distribution row. */
export interface LiveDistributionDto {
    key: string;
    label: string;
    changeSets: number;
    operations: number;
    changedFiles: number;
    insertions: number;
    deletions: number;
    tokensInput: number;
    tokensOutput: number;
}

/** One model switch of an agent. */
export interface LiveModelSwitchDto {
    projectId: number;
    tool: string | null;
    agentId: number | null;
    agentName: string | null;
    sessionId: number;
    segmentId: number;
    fromProvider: string | null;
    fromModel: string | null;
    toProvider: string | null;
    toModel: string | null;
    atMs: number;
}

/** One capability row of an adapter health entry. */
export interface LiveCapabilityDto {
    capability: string;
    status: IntegrationCapabilityStatus;
    mechanism: string | null;
}

/** One adapter health row. */
export interface LiveAdapterHealthDto {
    tool: string;
    displayName: string;
    installed: boolean;
    enabled: boolean;
    status: 'connected' | 'disconnected' | 'error' | 'detected';
    support: 'full' | 'partial' | 'detection_only';
    lastEventAt: number | null;
    lastError: string | null;
    note: string | null;
    capabilities: readonly LiveCapabilityDto[];
}

/** Watcher and adapter health. */
export interface LiveHealthDto {
    watcherState: string;
    watcherEnabled: boolean;
    watcherRunning: boolean;
    watchedProjects: number;
    lastRecordedAt: string | null;
    lastError: string | null;
    monitoredProjects: number;
    adapters: readonly LiveAdapterHealthDto[];
    lastSuccessfulPoll: number | null;
    lastEventAt: number | null;
    pollingIntervalMs: number;
    paused: boolean;
    pendingEvents: number | null;
    limitations: readonly string[];
}

/** Complete live snapshot. */
export interface LiveSnapshotDto {
    generatedAt: number;
    fromMs: number;
    toMs: number;
    bucketMs: number;
    counts: LiveCountsDto;
    agents: readonly LiveAgentDto[];
    series: readonly LiveBucketDto[];
    tools: readonly LiveDistributionDto[];
    agentDistribution: readonly LiveDistributionDto[];
    modelDistribution: readonly LiveDistributionDto[];
    modelSwitches: readonly LiveModelSwitchDto[];
    health: LiveHealthDto;
}

/** One event of the live stream. */
export interface LiveEventDto {
    id: number;
    key: string;
    kind: string;
    projectId: number;
    tool: string | null;
    agent: string | null;
    provider: string | null;
    model: string | null;
    router: string | null;
    sessionId: number | null;
    changeSetId: number | null;
    agentId: number | null;
    segmentId: number | null;
    at: number;
    observedAt: number;
    severity: 'info' | 'warning' | 'error';
    message: string | null;
    source: 'recorded' | 'live';
}

/** Request of the live event stream. */
export interface LiveEventsRequestDto {
    projectId: number | null;
    fromMs: number | null;
    toMs: number | null;
    filter: LiveFilterDto;
    eventTypes: readonly string[];
    limit: number;
}

/** Result of the live event stream. */
export interface LiveEventsPageDto {
    generatedAt: number;
    events: readonly LiveEventDto[];
}

/** Scope kinds offered by the AI review screen. */
export type AiReviewScopeKind =
    | 'project'
    | 'tool'
    | 'tool_instance'
    | 'agent'
    | 'agent_subtree'
    | 'provider'
    | 'router'
    | 'model'
    | 'execution_segment'
    | 'session'
    | 'session_tree'
    | 'task'
    | 'operation'
    | 'change_set'
    | 'file'
    | 'file_change'
    | 'hunks'
    | 'multiple';

/** One entry of the AI review scope selector. */
export interface AiReviewScopeDto {
    /** Scope kind in snake_case, matching the backend vocabulary. */
    kind: AiReviewScopeKind;
    /** Name, path or identifier the kind needs. */
    value?: string;
    /** Agent a model scope is narrowed to. */
    agentId?: number | null;
    /** Tool a model scope is narrowed to. */
    tool?: string | null;
    /** Router a model scope is narrowed to. */
    router?: string | null;
    /** Whether a model scope selects only records without a router. */
    routerUnset?: boolean;
    /** Change set a file change or hunk selection narrows to. */
    changeSetId?: number | null;
    /** Zero-based hunk indices of a hunks selection. */
    hunks?: number[];
    /** Entries of a multiple selection. */
    selections?: readonly AiReviewScopeDto[];
}

/** Request shared by the review preview and start commands. */
export interface AiReviewPreviewRequestDto {
    projectId: number;
    scope: AiReviewScopeDto;
    categories: readonly string[];
    profileId?: string | null;
    providerId: number;
    model: string;
}

/** Request of the review start command. */
export interface AiReviewStartRequestDto extends AiReviewPreviewRequestDto {
    /** The user accepted a model whose free status is not verified. */
    allowUnverifiedModel?: boolean;
    /** The user confirmed sending the selected code to the endpoint. */
    confirmExternal?: boolean;
}

/** One reviewed file shown in the preview. */
export interface AiReviewPreviewFileDto {
    changeSetId: number;
    path: string;
    changeKind: 'created' | 'modified' | 'deleted';
    language: string;
    hunkCount: number;
    insertions: number;
    deletions: number;
}

/** Summary of a detected sensitive value; the value itself is never sent. */
export interface AiReviewSecretWarningDto {
    kind: string;
    count: number;
    paths: readonly string[];
}

/** One piece of context the review will not send. */
export interface AiReviewOmittedDto {
    path: string;
    reason: string;
}

/** Token and cost estimate of a review. */
export interface AiReviewEstimateDto {
    inputTokens: number;
    cost: number | null;
    currency: string | null;
    priceKnown: boolean;
}

/** Preview produced before any model call. */
export interface AiReviewPreviewDto {
    projectId: number;
    changeSetIds: readonly number[];
    changeSetCount: number;
    fileCount: number;
    files: readonly AiReviewPreviewFileDto[];
    categories: readonly string[];
    profileId: string | null;
    profileName: string | null;
    providerId: number;
    providerLabel: string;
    providerKind: string;
    providerIsLocal: boolean;
    model: string;
    modelVerifiedFree: boolean;
    requiresApproval: boolean;
    estimate: AiReviewEstimateDto;
    secrets: readonly AiReviewSecretWarningDto[];
    omitted: readonly AiReviewOmittedDto[];
}

/** Result of the review start command. */
export interface AiReviewStartedDto {
    reviewId: number;
    batchCount: number;
}

/** Progress event of a running review. */
export interface AiReviewEventDto {
    reviewId: number;
    status: string;
    stage: string;
    batchIndex: number;
    batchTotal: number;
    findings: number;
    message: string | null;
}

/** Summary row of the review history. */
export interface AiReviewSummaryDto {
    id: number;
    projectId: number;
    scope: unknown;
    categories: readonly string[];
    profileId: string | null;
    providerLabel: string;
    model: string;
    actualModel: string | null;
    status: 'running' | 'completed' | 'failed' | 'cancelled' | 'interrupted';
    startedAt: number;
    endedAt: number | null;
    tokensInput: number;
    tokensOutput: number;
    estimatedCost: number | null;
    error: string | null;
    partial: boolean;
    stale: boolean;
    severityCounts: Readonly<Record<string, number>>;
}

/** One finding of a stored review. */
export interface AiReviewFindingDto {
    id: number;
    reviewId: number;
    severity: 'critical' | 'high' | 'medium' | 'low' | 'info';
    category: string;
    title: string;
    description: string;
    path: string | null;
    lineStart: number | null;
    lineEnd: number | null;
    changeSetId: number | null;
    hunkIndex: number | null;
    evidence: string | null;
    explanation: string | null;
    suggestedFix: string | null;
    confidence: number | null;
    referenceStatus: 'verified' | 'unverified_file' | 'unverified_range';
    status: 'open' | 'acknowledged' | 'resolved' | 'dismissed' | 'false_positive';
    reviewModel: string;
    createdAt: number;
}

/** One file covered by a stored review. */
export interface AiReviewCoveredFileDto {
    changeSetId: number;
    path: string;
    beforeHash: string | null;
    afterHash: string | null;
}

/** Detail of one stored review. */
export interface AiReviewDetailDto {
    review: AiReviewSummaryDto;
    files: readonly AiReviewCoveredFileDto[];
    findings: readonly AiReviewFindingDto[];
}

/** One hunk of a stored review diff. */
export interface AiReviewHunkDto {
    index: number;
    oldStart: number;
    newStart: number;
    removed: readonly string[];
    added: readonly string[];
    contextBefore: readonly string[];
    contextAfter: readonly string[];
}

/** Rebuilt diff of one file of a stored review. */
export interface AiReviewFileDiffDto {
    reviewId: number;
    changeSetId: number;
    path: string;
    language: string;
    changeKind: 'created' | 'modified' | 'deleted';
    hunks: readonly AiReviewHunkDto[];
}

/** One audit entry of a finding status. */
export interface AiFindingStatusEventDto {
    fromStatus: string;
    toStatus: string;
    note: string | null;
    at: number;
}

/** Configured AI provider with its declared models. */
export interface AiProviderDto {
    id: number;
    kind: 'ollama' | 'openai-compatible' | 'openrouter';
    label: string;
    baseUrl: string;
    defaultModel: string | null;
    enabled: boolean;
    isLocal: boolean;
    requiresKey: boolean;
    hasApiKey: boolean;
    models: readonly AiProviderModelDto[];
}

/** One declared model of a provider. */
export interface AiProviderModelDto {
    model: string;
    verifiedFree: boolean;
    contextWindow: number | null;
}

/** Request of the provider save command. */
export interface AiProviderSaveRequestDto {
    id?: number | null;
    kind: AiProviderDto['kind'];
    label: string;
    baseUrl: string;
    defaultModel?: string | null;
    enabled: boolean;
    isLocal: boolean;
    requiresKey: boolean;
    apiKey?: string;
    clearApiKey?: boolean;
}

/** Request of the provider model list command. */
export interface AiProviderModelsSaveRequestDto {
    providerId: number;
    models: readonly AiProviderModelDto[];
}

/** Request of the review history command. */
export interface AiReviewHistoryRequestDto {
    projectId: number;
    limit?: number;
}

/** Request of the finding status command. */
export interface AiFindingStatusRequestDto {
    findingId: number;
    status: AiReviewFindingDto['status'];
    note?: string | null;
}
