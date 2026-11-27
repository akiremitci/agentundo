/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: improvement.ts
 * Author: Ahmet Kiremitci
 * Description: Code improvement IPC types shared by the client and the screen
 */

import type { AiReviewScopeDto } from './types';

/** One exact hunk of a proposal. */
export interface TextHunkDto {
    removed: readonly string[];
    added: readonly string[];
    contextBefore: readonly string[];
    contextAfter: readonly string[];
}

/** One improvement preview or start request. */
export interface ImprovementRequestDto {
    projectId: number;
    mode: 'finding' | 'direct';
    scope: AiReviewScopeDto;
    findingIds?: readonly number[];
    categories: readonly string[];
    customInstruction?: string | null;
    profileId?: string | null;
    providerId: number;
    model: string;
}

/** Request of the improvement start command. */
export interface ImprovementStartRequestDto extends ImprovementRequestDto {
    previewFingerprint: string;
    confirmExternal?: boolean;
    allowUnverifiedModel?: boolean;
}

/** One file the improvement will send. */
export interface ImprovementPreviewFileDto {
    path: string;
    language: string;
    baseHash: string;
    lineCount: number;
    selectedHunks: readonly number[];
}

/** One review finding handed to the improvement model. */
export interface ImprovementFindingDto {
    id: number;
    severity: string;
    category: string;
    title: string;
    description: string;
    path: string | null;
}

/** Token and cost estimate shown before the call. */
export interface ImprovementEstimateDto {
    inputTokens: number;
    cost: number | null;
    currency: string | null;
    priceKnown: boolean;
}

/** Context the request will not send. */
export interface ImprovementOmittedDto {
    path: string;
    reason: string;
}

/** Detected sensitive value summary. */
export interface ImprovementSecretDto {
    kind: string;
    count: number;
    paths: readonly string[];
}

/** Preview produced before any model call. */
export interface ImprovementPreviewDto {
    projectId: number;
    mode: 'finding' | 'direct';
    scope: unknown;
    changeSetIds: readonly number[];
    files: readonly ImprovementPreviewFileDto[];
    findings: readonly ImprovementFindingDto[];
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
    estimate: ImprovementEstimateDto;
    secrets: readonly ImprovementSecretDto[];
    omitted: readonly ImprovementOmittedDto[];
    fingerprint: string;
    batchCount: number;
}

/** Result of starting an improvement. */
export interface ImprovementStartedDto {
    sessionId: number;
    batchCount: number;
}

/** Event emitted while an improvement runs. */
export interface ImprovementEventDto {
    sessionId: number;
    status: string;
    stage: string;
    batchIndex: number;
    batchTotal: number;
    proposals: number;
    message: string | null;
}

/** One structured proposal returned to the frontend. */
export interface ImprovementProposalDto {
    id: number;
    sessionId: number;
    category: string;
    title: string;
    explanation: string;
    expectedImprovement: string | null;
    riskLevel: 'low' | 'medium' | 'high';
    path: string;
    baseHash: string;
    proposedHash: string;
    diffText: string;
    hunks: readonly TextHunkDto[];
    validationStatus: string;
    validationError: string | null;
    reviewModel: string;
    createdAt: number;
    status: 'open' | 'accepted' | 'rejected';
    findingIds: readonly number[];
}

/** One improvement session summary. */
export interface ImprovementSessionDto {
    id: number;
    projectId: number;
    mode: 'finding' | 'direct';
    scope: unknown;
    categories: readonly string[];
    customInstruction: string | null;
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
    proposalCount: number;
}

/** One application summary. */
export interface ImprovementApplicationDto {
    id: number;
    sessionId: number;
    status: string;
    fingerprint: string;
    changeSetId: number | null;
    operationId: number | null;
    startedAt: number;
    appliedAt: number | null;
    error: string | null;
}

/** Full session detail. */
export interface ImprovementDetailDto {
    session: ImprovementSessionDto;
    proposals: readonly ImprovementProposalDto[];
    applications: readonly ImprovementApplicationDto[];
}

/** Request of the proposal status command. */
export interface ProposalStatusRequestDto {
    proposalId: number;
    status: 'open' | 'accepted' | 'rejected';
    note?: string | null;
}

/** One selected proposal and the hunks to apply. */
export interface ImprovementApplySelectionDto {
    proposalId: number;
    hunks?: readonly number[];
}

/** Request of the apply preview and apply commands. */
export interface ImprovementApplyRequestDto {
    projectId: number;
    sessionId: number;
    selections: readonly ImprovementApplySelectionDto[];
    fingerprint?: string | null;
    confirm?: boolean;
}

/** One file of an apply preview. */
export interface ImprovementApplyPreviewFileDto {
    path: string;
    baseHash: string;
    targetHash: string;
    diffText: string;
}

/** Preview of an apply selection; nothing is written. */
export interface ImprovementApplyPreviewDto {
    fingerprint: string;
    files: readonly ImprovementApplyPreviewFileDto[];
}

/** Outcome of an apply attempt. */
export interface ImprovementApplyOutcomeDto {
    result: 'applied' | 'conflict' | 'rolled_back' | 'failed';
    applicationId: number | null;
    changeSetId: number | null;
    operationId: number | null;
    message: string;
    fileResults: Readonly<Record<string, string>>;
}

/** Request of an improvement undo or redo plan. */
export interface ImprovementChangePlanRequestDto {
    applicationId: number;
    direction: 'undo' | 'redo';
}

/** One file of an improvement recovery plan. */
export interface ImprovementChangeFileDto {
    path: string;
    action: string;
    isIdempotent: boolean;
    hasConflict: boolean;
    conflictReason: string | null;
    diffPreview: string;
}

/** Dry-run plan of undoing or redoing one applied improvement. */
export interface ImprovementChangePlanDto {
    direction: 'undo' | 'redo';
    changeSetId: number;
    fingerprint: string;
    summary: string;
    files: readonly ImprovementChangeFileDto[];
    actionableCount: number;
}

/** Request of the improvement change apply command. */
export interface ImprovementChangeApplyRequestDto {
    applicationId: number;
    direction: 'undo' | 'redo';
    fingerprint: string;
    confirm?: boolean;
}

/** Outcome of an improvement undo or redo. */
export interface ImprovementChangeOutcomeDto {
    result: 'applied' | 'conflict' | 'rolled_back' | 'failed';
    operationId: number | null;
    message: string;
    fileResults: Readonly<Record<string, string>>;
}
