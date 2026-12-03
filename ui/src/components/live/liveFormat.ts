/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: liveFormat.ts
 * Author: Ahmet Kiremitci
 * Description: Locale-aware clock formatting and status mappings for the command center
 */

import type { Locale, TranslationKey } from '../../i18n';
import type { LiveAdapterHealthDto } from '../../ipc/types';
import type { ConnectionStateValue, StatusPillVariant } from '../status';

/**
 * Formats an observation instant as a wall clock time.
 *
 * A zero, negative or non-finite value means no timestamp was recorded, so the
 * caller gets an em dash instead of 1970-01-01 rendered as if it happened.
 */
export function clockText(at: number, locale: Locale): string {
    if (!Number.isFinite(at) || at <= 0) {
        return '—';
    }
    return new Date(at).toLocaleTimeString(locale, {
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
    });
}

/** Translate key of every recorded agent state. */
const AGENT_STATE_LABELS: Readonly<Record<string, TranslationKey>> = {
    working: 'live.stateWorking',
    waiting: 'live.stateWaiting',
    testing: 'live.stateTesting',
    reviewing: 'live.stateReviewing',
    completed: 'live.stateCompleted',
    error: 'live.stateError',
    last_observed: 'live.stateLastObserved',
    unknown: 'live.stateUnknown',
};

/**
 * Pill tone of every recorded agent state.
 *
 * An unreported state maps to the dashed `unknown` variant, never to a neutral
 * one that could read as a confirmed fact.
 */
const AGENT_STATE_VARIANTS: Readonly<Record<string, StatusPillVariant>> = {
    working: 'info',
    waiting: 'warning',
    testing: 'info',
    reviewing: 'info',
    completed: 'success',
    error: 'danger',
    last_observed: 'unknown',
    unknown: 'unknown',
};

/** Translation key of an agent state, falling back to the honest unknown label. */
export function agentStateLabel(state: string): TranslationKey {
    return AGENT_STATE_LABELS[state] ?? 'live.stateUnknown';
}

/** Pill tone of an agent state, falling back to the unknown variant. */
export function agentStateVariant(state: string): StatusPillVariant {
    return AGENT_STATE_VARIANTS[state] ?? 'unknown';
}

/** Support level of an adapter expressed as a translation key. */
export function adapterSupportLabel(support: LiveAdapterHealthDto['support']): TranslationKey {
    switch (support) {
        case 'full':
            return 'live.supportFull';
        case 'partial':
            return 'live.supportPartial';
        default:
            return 'live.supportDetectionOnly';
    }
}

/**
 * Maps an adapter health status to the shared connection indicator.
 *
 * `detected` maps to `unknown` because detection proves the tool exists, not
 * that the adapter is talking to it; doing otherwise would be an optimistic
 * claim this screen cannot support.
 */
export function adapterConnectionState(
    status: LiveAdapterHealthDto['status'],
): ConnectionStateValue {
    switch (status) {
        case 'connected':
            return 'connected';
        case 'disconnected':
            return 'disconnected';
        case 'error':
            return 'degraded';
        default:
            return 'unknown';
    }
}
