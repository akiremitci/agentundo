/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProfileSelector.tsx
 * Author: Ahmet Kiremitci
 * Description: Profile selector dropdown for standards compliance
 */

import { useCallback, useEffect, useRef, useState } from 'react';

import { useI18n } from '../../i18n';
import { ipc } from '../../ipc/client';
import type {
    StandardsProfileDto,
    SetProjectProfileRequestDto,
} from '../../ipc/types';

/**
 * ID of the explicitly neutral profile. It carries no rules, so a project
 * assigned to it has no active standards checks.
 */
export const NEUTRAL_PROFILE_ID = 'neutral';

/** Where a reported assignment came from: the stored value or a user selection. */
export type ProfileChangeOrigin = 'load' | 'user';

interface ProfileSelectorProps {
    /** Project ID to get/set the profile for. */
    projectId: number;
    /**
     * Called with the project's current assignment after every successful load
     * and after a user selection. Only actual changes are reported.
     */
    onProfileChange?: (profileId: string | null, origin: ProfileChangeOrigin) => void;
    /** Receives the load error message, and `null` once a load succeeds again. */
    onProfileError?: (message: string | null) => void;
    /** Bumped by the parent to reload the profile list after profiles changed. */
    refreshToken?: number;
    /** Whether the selector is disabled. */
    disabled?: boolean;
}

/** Dropdown to select the active standards profile for a project. */
export function ProfileSelector({
    projectId,
    onProfileChange,
    onProfileError,
    refreshToken = 0,
    disabled = false,
}: ProfileSelectorProps) {
    const { t } = useI18n();

    const [profiles, setProfiles] = useState<readonly StandardsProfileDto[]>([]);
    const [selectedProfileId, setSelectedProfileId] = useState<string | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);

    // The callback identities must not re-trigger the load effect, so they are
    // read through refs while the last reported value prevents feedback loops.
    const onProfileChangeRef = useRef(onProfileChange);
    const onProfileErrorRef = useRef(onProfileError);
    const lastReportedRef = useRef<string | null | undefined>(undefined);

    /** Token of the newest load request; older responses are discarded. */
    const requestRef = useRef(0);

    useEffect(() => {
        onProfileChangeRef.current = onProfileChange;
    }, [onProfileChange]);

    useEffect(() => {
        onProfileErrorRef.current = onProfileError;
    }, [onProfileError]);

    useEffect(() => {
        // A different project has its own assignment; report it again.
        lastReportedRef.current = undefined;
    }, [projectId]);

    const reportProfile = useCallback((profileId: string | null, origin: ProfileChangeOrigin) => {
        if (origin === 'load' && lastReportedRef.current === profileId) {
            return;
        }
        lastReportedRef.current = profileId;
        onProfileChangeRef.current?.(profileId, origin);
    }, []);

    const loadProfiles = useCallback(async () => {
        const request = requestRef.current + 1;
        requestRef.current = request;
        try {
            setLoading(true);
            const response = await ipc.listProfiles(projectId);
            // A response for a previous project must not overwrite current state.
            if (requestRef.current !== request) {
                return;
            }
            setProfiles(response.profiles);
            setSelectedProfileId(response.selectedProfileId);
            reportProfile(response.selectedProfileId, 'load');
            setError(null);
            onProfileErrorRef.current?.(null);
        } catch (cause) {
            if (requestRef.current !== request) {
                return;
            }
            const message = cause instanceof Error ? cause.message : String(cause);
            setError(message);
            onProfileErrorRef.current?.(message);
        } finally {
            if (requestRef.current === request) {
                setLoading(false);
            }
        }
    }, [projectId, reportProfile]);

    useEffect(() => {
        void loadProfiles();
    }, [loadProfiles, refreshToken]);

    const handleChange = async (event: React.ChangeEvent<HTMLSelectElement>) => {
        const newProfileId = event.target.value || null;
        if (disabled) return;

        try {
            await ipc.setProjectProfile({ projectId, profileId: newProfileId } as SetProjectProfileRequestDto);
            setSelectedProfileId(newProfileId);
            reportProfile(newProfileId, 'user');
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
            // Revert the select to the previous value
            await loadProfiles();
        }
    };

    if (loading) {
        return (
            <label className="recovery-field profile-selector">
                <span>{t('standards.selector.label')}</span>
                <select disabled>
                    <option value="" disabled>
                        {t('standards.selector.loading')}
                    </option>
                </select>
            </label>
        );
    }

    if (error) {
        return (
            <div className="recovery-alert" role="alert">
                <div>
                    <strong>{t('standards.selector.errorTitle')}</strong>
                    <p>{error}</p>
                </div>
                <button type="button" className="recovery-button recovery-button--ghost" onClick={() => void loadProfiles()}>
                    {t('standards.selector.retry')}
                </button>
            </div>
        );
    }

    return (
        <label className="recovery-field profile-selector">
            <span>{t('standards.selector.label')}</span>
            <select
                value={selectedProfileId ?? ''}
                onChange={handleChange}
                disabled={disabled}
            >
                <option value="">{t('standards.selector.defaultOption')}</option>
                {profiles.map((profile) => (
                    <option key={profile.id} value={profile.id}>
                        {profile.isBuiltin
                            ? `${profile.name} ${t('standards.selector.builtInSuffix')}`
                            : profile.name}
                    </option>
                ))}
            </select>
        </label>
    );
}
