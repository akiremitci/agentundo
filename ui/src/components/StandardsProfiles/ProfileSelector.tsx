/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProfileSelector.tsx
 * Author: Ahmet Kiremitci
 * Description: Profile selector dropdown for standards compliance
 */

import { useCallback, useEffect, useState } from 'react';

import { ipc } from '../../ipc/client';
import type {
    StandardsProfileDto,
    SetProjectProfileRequestDto,
} from '../../ipc/types';

interface ProfileSelectorProps {
    /** Project ID to get/set the profile for. */
    projectId: number;
    /** Called when the profile changes. */
    onProfileChange?: (profileId: string | null) => void;
    /** Whether the selector is disabled. */
    disabled?: boolean;
}

/** Dropdown to select the active standards profile for a project. */
export function ProfileSelector({ projectId, onProfileChange, disabled = false }: ProfileSelectorProps) {
    const [profiles, setProfiles] = useState<readonly StandardsProfileDto[]>([]);
    const [selectedProfileId, setSelectedProfileId] = useState<string | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);

    const loadProfiles = useCallback(async () => {
        try {
            setLoading(true);
            const response = await ipc.listProfiles(projectId);
            setProfiles(response.profiles);
            setSelectedProfileId(response.selectedProfileId);
            setError(null);
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
        } finally {
            setLoading(false);
        }
    }, [projectId]);

    useEffect(() => {
        void loadProfiles();
    }, [loadProfiles]);

    const handleChange = async (event: React.ChangeEvent<HTMLSelectElement>) => {
        const newProfileId = event.target.value || null;
        if (disabled) return;

        try {
            await ipc.setProjectProfile({ projectId, profileId: newProfileId } as SetProjectProfileRequestDto);
            setSelectedProfileId(newProfileId);
            onProfileChange?.(newProfileId);
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
            // Revert the select to the previous value
            await loadProfiles();
        }
    };

    if (loading) {
        return (
            <label className="recovery-field profile-selector">
                <span>Standards Profile</span>
                <select disabled>
                    <option value="" disabled>
                        Loading...
                    </option>
                </select>
            </label>
        );
    }

    if (error) {
        return (
            <div className="recovery-alert" role="alert">
                <div>
                    <strong>Failed to load profiles</strong>
                    <p>{error}</p>
                </div>
                <button type="button" className="recovery-button recovery-button--ghost" onClick={() => void loadProfiles()}>
                    Retry
                </button>
            </div>
        );
    }

    return (
        <label className="recovery-field profile-selector">
            <span>Standards Profile</span>
            <select
                value={selectedProfileId ?? ''}
                onChange={handleChange}
                disabled={disabled}
            >
                <option value="">Default (AgentUndo Default)</option>
                {profiles.map((profile) => (
                    <option key={profile.id} value={profile.id}>
                        {profile.name} {profile.isBuiltin ? '(built-in)' : ''}
                    </option>
                ))}
            </select>
        </label>
    );
}
