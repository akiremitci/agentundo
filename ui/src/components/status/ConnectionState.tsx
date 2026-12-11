/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ConnectionState.tsx
 * Author: Ahmet Kiremitci
 * Description: Connection and adapter state indicator with icon plus text
 */

import type { ComponentType, ReactNode } from 'react';

import { useI18n, type TranslationKey } from '../../i18n';
import { cn } from '../../lib/cn';
import type { IconProps } from '../icons';
import { IconCheck, IconClose, IconInfo, IconSpinner, IconWarning } from '../icons';

import './status.css';

/** Observable connection states, including the honest `unknown` default. */
export type ConnectionStateValue =
    | 'connected'
    | 'connecting'
    | 'disconnected'
    | 'degraded'
    | 'unknown';

/** Props of {@link ConnectionState}. */
export interface ConnectionStateProps {
    /**
     * Observed state. Defaults to `unknown`: an unlabelled connection must
     * never be presented as connected.
     */
    state?: ConnectionStateValue;
    /** Overrides the translated state name. */
    label?: ReactNode;
    /** Renders the state icon. Defaults to `true`. */
    showIcon?: boolean;
    /** Adds the restrained live pulse for a freshly confirmed connection. */
    pulse?: boolean;
    className?: string;
}

/** Translation key per state; a literal map keeps `t()` type-checked. */
const STATE_KEYS: Record<ConnectionStateValue, TranslationKey> = {
    connected: 'status.connected',
    connecting: 'status.connecting',
    disconnected: 'status.disconnected',
    degraded: 'status.degraded',
    unknown: 'status.unknown',
};

/** Distinct glyph per state, so the icon shape alone separates the states. */
const STATE_GLYPHS: Record<ConnectionStateValue, ComponentType<IconProps>> = {
    connected: IconCheck,
    connecting: IconSpinner,
    disconnected: IconClose,
    degraded: IconWarning,
    unknown: IconInfo,
};

/**
 * Connection and adapter state.
 *
 * Every state renders an icon and a text label; the colour only re-states what
 * the glyph and the words already say. `role="status"` announces transitions
 * politely, which matters for a component that reports connection changes.
 */
export function ConnectionState({
    state = 'unknown',
    label,
    showIcon = true,
    pulse = false,
    className,
}: ConnectionStateProps) {
    const { t } = useI18n();
    const Glyph = STATE_GLYPHS[state];

    return (
        <span
            className={cn(
                'au-connection',
                `au-connection--${state}`,
                pulse && 'au-connection--pulse',
                className,
            )}
            role="status"
            data-state={state}
        >
            {showIcon ? (
                <span
                    className={cn(
                        'au-connection__icon',
                        state === 'connecting' && 'au-connection__icon--spin',
                    )}
                    aria-hidden="true"
                >
                    <Glyph size={14} />
                </span>
            ) : null}
            <span className="au-connection__label">{label ?? t(STATE_KEYS[state])}</span>
        </span>
    );
}
