/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProfileManager.tsx
 * Author: Ahmet Kiremitci
 * Description: Dialog for managing custom standards profiles
 */

import { useCallback, useEffect, useState } from 'react';

import { ipc } from '../../ipc/client';
import type {
    CreateProfileRequestDto,
    DeleteProfileResponseDto,
    ProfileRuleDto,
    StandardsProfileDto,
    UpdateProfileRequestDto,
} from '../../ipc/types';

interface ProfileManagerProps {
    /** Project ID for context (used to refresh after changes). */
    projectId: number;
    /** Called when the profile list should be refreshed. */
    onRefresh: () => void;
    /** Whether the manager is open. */
    isOpen: boolean;
    /** Called when the manager should close. */
    onClose: () => void;
}

const SEVERITY_OPTIONS = ['error', 'warning'] as const;
const CATEGORY_OPTIONS = [
    'file-header',
    'repository',
    'commit-message',
    'language',
    'security',
    'custom',
] as const;

const EMPTY_RULE: ProfileRuleDto = {
    id: '',
    severity: 'warning',
    enabled: true,
    title: '',
    description: '',
    category: 'custom',
    params: null,
};

export function ProfileManager({ projectId, onRefresh, isOpen, onClose }: ProfileManagerProps) {
    const [profiles, setProfiles] = useState<readonly StandardsProfileDto[]>([]);
    const [loading, setLoading] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [showCreate, setShowCreate] = useState(false);
    const [editingProfile, setEditingProfile] = useState<StandardsProfileDto | null>(null);

    // Form state for create/edit
    const [form, setForm] = useState({
        id: '',
        name: '',
        description: '',
        baseProfile: '' as string,
        rules: [EMPTY_RULE],
    });

    const loadProfiles = useCallback(async () => {
        try {
            setLoading(true);
            const response = await ipc.listProfiles(projectId);
            setProfiles(response.profiles);
            setError(null);
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
        } finally {
            setLoading(false);
        }
    }, [projectId]);

    useEffect(() => {
        if (isOpen) {
            setShowCreate(false);
            setEditingProfile(null);
            void loadProfiles();
        }
    }, [isOpen, loadProfiles]);

    // Reset form when opening create/edit
    useEffect(() => {
        if (showCreate) {
            setForm({
                id: '',
                name: '',
                description: '',
                baseProfile: '',
                rules: [EMPTY_RULE],
            });
        } else if (editingProfile) {
            setForm({
                id: editingProfile.id,
                name: editingProfile.name,
                description: editingProfile.description,
                baseProfile: editingProfile.baseProfile ?? '',
                rules: editingProfile.rules.map(r => ({
                    ...r,
                    params: r.params ?? null,
                })),
            });
        }
    }, [showCreate, editingProfile]);

    const handleSubmit = async (event: React.FormEvent) => {
        event.preventDefault();
        if (form.rules.some(r => !r.id || !r.title || !r.description)) {
            setError('All rules must have an ID, title, and description');
            return;
        }

        try {
            if (showCreate) {
                await ipc.createProfile({
                    id: form.id,
                    name: form.name,
                    description: form.description,
                    baseProfile: form.baseProfile || null,
                    rules: form.rules,
                } as CreateProfileRequestDto);
            } else if (editingProfile) {
                await ipc.updateProfile(editingProfile.id, {
                    name: form.name,
                    description: form.description,
                    baseProfile: form.baseProfile || null,
                    rules: form.rules,
                } as UpdateProfileRequestDto);
            }
            setShowCreate(false);
            setEditingProfile(null);
            await loadProfiles();
            onRefresh();
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
        }
    };

    const handleDelete = async (profileId: string) => {
        if (!window.confirm('Are you sure you want to delete this profile? This cannot be undone.')) {
            return;
        }
        try {
            const result = await ipc.deleteProfile(profileId) as DeleteProfileResponseDto;
            if (result.deleted) {
                await loadProfiles();
                onRefresh();
            } else {
                setError('Failed to delete profile');
            }
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
        }
    };

    const addRule = () => {
        setForm(prev => ({
            ...prev,
            rules: [...prev.rules, { ...EMPTY_RULE, id: `CUSTOM-${Date.now()}` }],
        }));
    };

    const removeRule = (index: number) => {
        setForm(prev => ({
            ...prev,
            rules: prev.rules.filter((_, i) => i !== index),
        }));
    };

    const updateRule = (index: number, field: keyof ProfileRuleDto, value: string | boolean) => {
        setForm(prev => ({
            ...prev,
            rules: prev.rules.map((r, i) => i === index ? { ...r, [field]: value } : r),
        }));
    };

    if (!isOpen) return null;

    return (
        <div className="modal-overlay" onClick={onClose} role="dialog" aria-modal="true" aria-labelledby="profile-manager-title">
            <div className="modal modal--wide" onClick={e => e.stopPropagation()}>
                <header className="modal__header">
                    <h2 id="profile-manager-title">Manage Standards Profiles</h2>
                    <button type="button" className="modal__close" onClick={onClose} aria-label="Close">
                        ×
                    </button>
                </header>

                {error && (
                    <div className="recovery-alert" role="alert">
                        <strong>Error</strong>
                        <p>{error}</p>
                    </div>
                )}

                {showCreate || editingProfile ? (
                    <form onSubmit={handleSubmit} className="profile-form">
                        <div className="form-field">
                            <label htmlFor="profile-id">Profile ID</label>
                            <input
                                id="profile-id"
                                type="text"
                                value={form.id}
                                onChange={e => setForm(prev => ({ ...prev, id: e.target.value }))}
                                disabled={!!editingProfile}
                                required
                                placeholder="custom-profile"
                            />
                            <small>Lowercase, hyphens/underscores only. Cannot be changed after creation.</small>
                        </div>

                        <div className="form-field">
                            <label htmlFor="profile-name">Profile Name</label>
                            <input
                                id="profile-name"
                                type="text"
                                value={form.name}
                                onChange={e => setForm(prev => ({ ...prev, name: e.target.value }))}
                                required
                                placeholder="My Custom Profile"
                            />
                        </div>

                        <div className="form-field">
                            <label htmlFor="profile-description">Description</label>
                            <textarea
                                id="profile-description"
                                value={form.description}
                                onChange={e => setForm(prev => ({ ...prev, description: e.target.value }))}
                                required
                                placeholder="What does this profile check?"
                            />
                        </div>

                        <div className="form-field">
                            <label htmlFor="profile-base">Base Profile (optional)</label>
                            <select
                                id="profile-base"
                                value={form.baseProfile}
                                onChange={e => setForm(prev => ({ ...prev, baseProfile: e.target.value }))}
                            >
                                <option value="">None (root profile)</option>
                                {profiles
                                    .filter(p => p.id !== form.id)
                                    .map(p => (
                                        <option key={p.id} value={p.id}>
                                            {p.name}
                                        </option>
                                    ))}
                            </select>
                        </div>

                        <fieldset className="form-field rules-fieldset">
                            <legend>Rules</legend>
                            {form.rules.map((rule, index) => (
                                <div key={index} className="rule-row">
                                    <div className="form-field rule-field">
                                        <label>Rule ID</label>
                                        <input
                                            type="text"
                                            value={rule.id}
                                            onChange={e => updateRule(index, 'id', e.target.value)}
                                            required
                                            placeholder="CUSTOM-001"
                                        />
                                    </div>
                                    <div className="form-field rule-field">
                                        <label>Severity</label>
                                        <select
                                            value={rule.severity}
                                            onChange={e => updateRule(index, 'severity', e.target.value)}
                                        >
                                            {SEVERITY_OPTIONS.map(s => (
                                                <option key={s} value={s}>{s}</option>
                                            ))}
                                        </select>
                                    </div>
                                    <div className="form-field rule-field">
                                        <label>Category</label>
                                        <select
                                            value={rule.category}
                                            onChange={e => updateRule(index, 'category', e.target.value)}
                                        >
                                            {CATEGORY_OPTIONS.map(c => (
                                                <option key={c} value={c}>{c}</option>
                                            ))}
                                        </select>
                                    </div>
                                    <div className="form-field rule-field rule-field--wide">
                                        <label>Enabled</label>
                                        <label className="checkbox-label">
                                            <input
                                                type="checkbox"
                                                checked={rule.enabled}
                                                onChange={e => updateRule(index, 'enabled', e.target.checked)}
                                            />
                                            <span>Active</span>
                                        </label>
                                    </div>
                                    <div className="form-field rule-field rule-field--wide">
                                        <label>Title</label>
                                        <input
                                            type="text"
                                            value={rule.title}
                                            onChange={e => updateRule(index, 'title', e.target.value)}
                                            required
                                            placeholder="Missing header"
                                        />
                                    </div>
                                    <div className="form-field rule-field rule-field--wide">
                                        <label>Description</label>
                                        <input
                                            type="text"
                                            value={rule.description}
                                            onChange={e => updateRule(index, 'description', e.target.value)}
                                            required
                                            placeholder="The file does not start with the required header"
                                        />
                                    </div>
                                    {form.rules.length > 1 && (
                                        <button
                                            type="button"
                                            className="rule-delete-button"
                                            onClick={() => removeRule(index)}
                                            aria-label="Remove rule"
                                        >
                                            ×
                                        </button>
                                    )}
                                </div>
                            ))}
                            <button
                                type="button"
                                className="recovery-button recovery-button--secondary"
                                onClick={addRule}
                            >
                                + Add Rule
                            </button>
                        </fieldset>

                        <div className="modal__actions">
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={() => {
                                    setShowCreate(false);
                                    setEditingProfile(null);
                                }}
                            >
                                Cancel
                            </button>
                            <button type="submit" className="recovery-button">
                                {showCreate ? 'Create Profile' : 'Update Profile'}
                            </button>
                        </div>
                    </form>
                ) : (
                    <>
                        <div className="profile-list-header">
                            <h3>Available Profiles</h3>
                            <button
                                type="button"
                                className="recovery-button recovery-button--secondary"
                                onClick={() => setShowCreate(true)}
                            >
                                + Create Custom Profile
                            </button>
                        </div>

                        {loading ? (
                            <p className="recovery-empty">Loading profiles...</p>
                        ) : profiles.length === 0 ? (
                            <p className="recovery-empty">No profiles found.</p>
                        ) : (
                            <ul className="profile-list" role="list">
                                {profiles.map(profile => (
                                    <li key={profile.id} className={`profile-item ${profile.isBuiltin ? 'profile-item--builtin' : ''}`}>
                                        <div className="profile-item__header">
                                            <div className="profile-item__identity">
                                                <span className="profile-item__id">{profile.id}</span>
                                                <span className="profile-item__name">{profile.name}</span>
                                                {profile.isBuiltin && (
                                                    <span className="profile-badge profile-badge--builtin">Built-in</span>
                                                )}
                                            </div>
                                            <div className="profile-item__actions">
                                                {!profile.isBuiltin && (
                                                    <>
                                                        <button
                                                            type="button"
                                                            className="recovery-button recovery-button--ghost recovery-button--small"
                                                            onClick={() => setEditingProfile(profile)}
                                                        >
                                                            Edit
                                                        </button>
                                                        <button
                                                            type="button"
                                                            className="recovery-button recovery-button--ghost recovery-button--small recovery-button--danger"
                                                            onClick={() => handleDelete(profile.id)}
                                                        >
                                                            Delete
                                                        </button>
                                                    </>
                                                )}
                                            </div>
                                        </div>
                                        <p className="profile-item__description">{profile.description}</p>
                                        <div className="profile-item__rules">
                                            {profile.rules.map(rule => (
                                                <span key={rule.id} className={`rule-tag ${rule.enabled ? '' : 'rule-tag--disabled'}`}>
                                                    {rule.id} ({rule.severity})
                                                </span>
                                            ))}
                                        </div>
                                    </li>
                                ))}
                            </ul>
                        )}
                    </>
                )}
            </div>
        </div>
    );
}
