/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProfileManager.tsx
 * Author: Ahmet Kiremitci
 * Description: Dialog for managing custom standards profiles
 */

import { useCallback, useEffect, useRef, useState } from 'react';

import { useI18n, type TranslationKey } from '../../i18n';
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

/** Translation keys of the severity option labels. */
const SEVERITY_KEY: Readonly<
    Record<(typeof SEVERITY_OPTIONS)[number], TranslationKey>
> = {
    error: 'standards.manager.severity.error',
    warning: 'standards.manager.severity.warning',
};

/** Translation keys of the category option labels. */
const CATEGORY_KEY: Readonly<
    Record<(typeof CATEGORY_OPTIONS)[number], TranslationKey>
> = {
    'file-header': 'standards.manager.category.fileHeader',
    repository: 'standards.manager.category.repository',
    'commit-message': 'standards.manager.category.commitMessage',
    language: 'standards.manager.category.language',
    security: 'standards.manager.category.security',
    custom: 'standards.manager.category.custom',
};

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
    const { t } = useI18n();

    const [profiles, setProfiles] = useState<readonly StandardsProfileDto[]>([]);
    const [loading, setLoading] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [showCreate, setShowCreate] = useState(false);
    const [editingProfile, setEditingProfile] = useState<StandardsProfileDto | null>(null);
    const [duplicatingProfile, setDuplicatingProfile] = useState<StandardsProfileDto | null>(null);
    const [duplicateSubmitting, setDuplicateSubmitting] = useState(false);
    const [duplicateForm, setDuplicateForm] = useState({ newId: '', name: '' });

    // Form state for create/edit
    const [form, setForm] = useState({
        id: '',
        name: '',
        description: '',
        baseProfile: '' as string,
        rules: [EMPTY_RULE],
    });

    /** Token of the newest load request; older responses are discarded. */
    const requestRef = useRef(0);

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
            setError(null);
        } catch (cause) {
            if (requestRef.current !== request) {
                return;
            }
            setError(cause instanceof Error ? cause.message : String(cause));
        } finally {
            if (requestRef.current === request) {
                setLoading(false);
            }
        }
    }, [projectId]);

    useEffect(() => {
        if (isOpen) {
            setShowCreate(false);
            setEditingProfile(null);
            setDuplicatingProfile(null);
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
            setError(t('standards.manager.validationRules'));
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
        if (!window.confirm(t('standards.manager.confirmDelete'))) {
            return;
        }
        try {
            const result = await ipc.deleteProfile(profileId) as DeleteProfileResponseDto;
            if (result.deleted) {
                // A successful delete clears the alert left by an earlier failure.
                setError(null);
                await loadProfiles();
                onRefresh();
            } else {
                setError(t('standards.manager.deleteFailed'));
            }
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
        }
    };

    /** Opens the duplicate form, prefilled with a friendly copy of the source. */
    const openDuplicate = (profile: StandardsProfileDto) => {
        setError(null);
        setShowCreate(false);
        setEditingProfile(null);
        setDuplicatingProfile(profile);
        setDuplicateForm({
            newId: `${profile.id}-copy`,
            name: `${profile.name} (copy)`,
        });
    };

    const closeDuplicate = () => {
        setDuplicatingProfile(null);
    };

    /**
     * Creates a copy of the selected profile.
     *
     * Both inputs are trimmed; a blank target identifier is rejected locally,
     * and a blank name is sent as `null` so the backend keeps the source name
     * instead of storing an empty one.
     */
    const handleDuplicateSubmit = async (event: React.FormEvent) => {
        event.preventDefault();
        if (!duplicatingProfile) {
            return;
        }
        const newId = duplicateForm.newId.trim();
        if (newId === '') {
            setError(t('standards.manager.duplicateForm.validationId'));
            return;
        }
        const name = duplicateForm.name.trim();

        setDuplicateSubmitting(true);
        try {
            await ipc.duplicateProfile({
                profileId: duplicatingProfile.id,
                newId,
                name: name === '' ? null : name,
            });
            // A successful copy clears the alert left by an earlier failure.
            setError(null);
            setDuplicatingProfile(null);
            await loadProfiles();
            onRefresh();
        } catch (cause) {
            setError(cause instanceof Error ? cause.message : String(cause));
        } finally {
            setDuplicateSubmitting(false);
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
                    <h2 id="profile-manager-title">{t('standards.manager.title')}</h2>
                    <button
                        type="button"
                        className="modal__close"
                        onClick={onClose}
                        aria-label={t('standards.manager.close')}
                    >
                        ×
                    </button>
                </header>

                {error && (
                    <div className="recovery-alert" role="alert">
                        <strong>{t('standards.manager.errorTitle')}</strong>
                        <p>{error}</p>
                    </div>
                )}

                {showCreate || editingProfile ? (
                    <form onSubmit={handleSubmit} className="profile-form">
                        <div className="form-field">
                            <label htmlFor="profile-id">
                                {t('standards.manager.form.idLabel')}
                            </label>
                            <input
                                id="profile-id"
                                type="text"
                                value={form.id}
                                onChange={e => setForm(prev => ({ ...prev, id: e.target.value }))}
                                disabled={!!editingProfile}
                                required
                                placeholder={t('standards.manager.form.idPlaceholder')}
                            />
                            <small>{t('standards.manager.form.idHint')}</small>
                        </div>

                        <div className="form-field">
                            <label htmlFor="profile-name">
                                {t('standards.manager.form.nameLabel')}
                            </label>
                            <input
                                id="profile-name"
                                type="text"
                                value={form.name}
                                onChange={e => setForm(prev => ({ ...prev, name: e.target.value }))}
                                required
                                placeholder={t('standards.manager.form.namePlaceholder')}
                            />
                        </div>

                        <div className="form-field">
                            <label htmlFor="profile-description">
                                {t('standards.manager.form.descriptionLabel')}
                            </label>
                            <textarea
                                id="profile-description"
                                value={form.description}
                                onChange={e => setForm(prev => ({ ...prev, description: e.target.value }))}
                                required
                                placeholder={t('standards.manager.form.descriptionPlaceholder')}
                            />
                        </div>

                        <div className="form-field">
                            <label htmlFor="profile-base">
                                {t('standards.manager.form.baseLabel')}
                            </label>
                            <select
                                id="profile-base"
                                value={form.baseProfile}
                                onChange={e => setForm(prev => ({ ...prev, baseProfile: e.target.value }))}
                            >
                                <option value="">{t('standards.manager.form.baseNone')}</option>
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
                            <legend>{t('standards.manager.form.rulesLegend')}</legend>
                            {form.rules.map((rule, index) => (
                                <div key={index} className="rule-row">
                                    <div className="form-field rule-field">
                                        <label htmlFor={`rule-${index}-id`}>
                                            {t('standards.manager.form.ruleIdLabel')}
                                        </label>
                                        <input
                                            id={`rule-${index}-id`}
                                            type="text"
                                            value={rule.id}
                                            onChange={e => updateRule(index, 'id', e.target.value)}
                                            required
                                            placeholder={t('standards.manager.form.ruleIdPlaceholder')}
                                        />
                                    </div>
                                    <div className="form-field rule-field">
                                        <label htmlFor={`rule-${index}-severity`}>
                                            {t('standards.manager.form.severityLabel')}
                                        </label>
                                        <select
                                            id={`rule-${index}-severity`}
                                            value={rule.severity}
                                            onChange={e => updateRule(index, 'severity', e.target.value)}
                                        >
                                            {SEVERITY_OPTIONS.map(s => (
                                                <option key={s} value={s}>
                                                    {t(SEVERITY_KEY[s])}
                                                </option>
                                            ))}
                                        </select>
                                    </div>
                                    <div className="form-field rule-field">
                                        <label htmlFor={`rule-${index}-category`}>
                                            {t('standards.manager.form.categoryLabel')}
                                        </label>
                                        <select
                                            id={`rule-${index}-category`}
                                            value={rule.category}
                                            onChange={e => updateRule(index, 'category', e.target.value)}
                                        >
                                            {CATEGORY_OPTIONS.map(c => (
                                                <option key={c} value={c}>
                                                    {t(CATEGORY_KEY[c])}
                                                </option>
                                            ))}
                                        </select>
                                    </div>
                                    <div className="form-field rule-field rule-field--wide">
                                        <label htmlFor={`rule-${index}-enabled`}>
                                            {t('standards.manager.form.enabledLabel')}
                                        </label>
                                        <label className="checkbox-label" htmlFor={`rule-${index}-enabled`}>
                                            <input
                                                id={`rule-${index}-enabled`}
                                                type="checkbox"
                                                checked={rule.enabled}
                                                onChange={e => updateRule(index, 'enabled', e.target.checked)}
                                            />
                                            <span>{t('standards.manager.form.activeLabel')}</span>
                                        </label>
                                    </div>
                                    <div className="form-field rule-field rule-field--wide">
                                        <label htmlFor={`rule-${index}-title`}>
                                            {t('standards.manager.form.titleLabel')}
                                        </label>
                                        <input
                                            id={`rule-${index}-title`}
                                            type="text"
                                            value={rule.title}
                                            onChange={e => updateRule(index, 'title', e.target.value)}
                                            required
                                            placeholder={t('standards.manager.form.titlePlaceholder')}
                                        />
                                    </div>
                                    <div className="form-field rule-field rule-field--wide">
                                        <label htmlFor={`rule-${index}-description`}>
                                            {t('standards.manager.form.ruleDescriptionLabel')}
                                        </label>
                                        <input
                                            id={`rule-${index}-description`}
                                            type="text"
                                            value={rule.description}
                                            onChange={e => updateRule(index, 'description', e.target.value)}
                                            required
                                            placeholder={t('standards.manager.form.ruleDescriptionPlaceholder')}
                                        />
                                    </div>
                                    {form.rules.length > 1 && (
                                        <button
                                            type="button"
                                            className="rule-delete-button"
                                            onClick={() => removeRule(index)}
                                            aria-label={t('standards.manager.form.removeRule')}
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
                                {t('standards.manager.form.addRule')}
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
                                {t('standards.manager.cancel')}
                            </button>
                            <button type="submit" className="recovery-button">
                                {showCreate
                                    ? t('standards.manager.create')
                                    : t('standards.manager.update')}
                            </button>
                        </div>
                    </form>
                ) : duplicatingProfile ? (
                    <form onSubmit={handleDuplicateSubmit} className="profile-form">
                        <h3>{t('standards.manager.duplicateForm.title')}</h3>

                        <div className="profile-item__identity">
                            <span>{t('standards.manager.duplicateForm.sourceLabel')}</span>
                            <span className="profile-item__id">{duplicatingProfile.id}</span>
                            <span className="profile-item__name">{duplicatingProfile.name}</span>
                            {duplicatingProfile.isBuiltin && (
                                <span className="profile-badge profile-badge--builtin">
                                    {t('standards.manager.builtIn')}
                                </span>
                            )}
                        </div>

                        <div className="form-field">
                            <label htmlFor="duplicate-profile-id">
                                {t('standards.manager.duplicateForm.newIdLabel')}
                            </label>
                            <input
                                id="duplicate-profile-id"
                                type="text"
                                value={duplicateForm.newId}
                                onChange={e =>
                                    setDuplicateForm(prev => ({ ...prev, newId: e.target.value }))
                                }
                                required
                                disabled={duplicateSubmitting}
                                placeholder={t('standards.manager.duplicateForm.newIdPlaceholder')}
                            />
                            <small>{t('standards.manager.duplicateForm.newIdHint')}</small>
                        </div>

                        <div className="form-field">
                            <label htmlFor="duplicate-profile-name">
                                {t('standards.manager.duplicateForm.nameLabel')}
                            </label>
                            <input
                                id="duplicate-profile-name"
                                type="text"
                                value={duplicateForm.name}
                                onChange={e =>
                                    setDuplicateForm(prev => ({ ...prev, name: e.target.value }))
                                }
                                disabled={duplicateSubmitting}
                                placeholder={t('standards.manager.duplicateForm.namePlaceholder')}
                            />
                            <small>{t('standards.manager.duplicateForm.nameHint')}</small>
                        </div>

                        <div className="modal__actions">
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={closeDuplicate}
                                disabled={duplicateSubmitting}
                            >
                                {t('standards.manager.cancel')}
                            </button>
                            <button
                                type="submit"
                                className="recovery-button"
                                disabled={duplicateSubmitting}
                            >
                                {t('standards.manager.duplicateForm.submit')}
                            </button>
                        </div>
                    </form>
                ) : (
                    <>
                        <div className="profile-list-header">
                            <h3>{t('standards.manager.availableProfiles')}</h3>
                            <button
                                type="button"
                                className="recovery-button recovery-button--secondary"
                                onClick={() => setShowCreate(true)}
                            >
                                {t('standards.manager.createButton')}
                            </button>
                        </div>

                        {loading ? (
                            <p className="recovery-empty">{t('standards.manager.loading')}</p>
                        ) : profiles.length === 0 ? (
                            <p className="recovery-empty">{t('standards.manager.empty')}</p>
                        ) : (
                            <ul className="profile-list" role="list">
                                {profiles.map(profile => (
                                    <li key={profile.id} className={`profile-item ${profile.isBuiltin ? 'profile-item--builtin' : ''}`}>
                                        <div className="profile-item__header">
                                            <div className="profile-item__identity">
                                                <span className="profile-item__id">{profile.id}</span>
                                                <span className="profile-item__name">{profile.name}</span>
                                                {profile.isBuiltin && (
                                                    <span className="profile-badge profile-badge--builtin">
                                                        {t('standards.manager.builtIn')}
                                                    </span>
                                                )}
                                            </div>
                                            <div className="profile-item__actions">
                                                <button
                                                    type="button"
                                                    className="recovery-button recovery-button--ghost recovery-button--small"
                                                    onClick={() => openDuplicate(profile)}
                                                >
                                                    {t('standards.manager.duplicate')}
                                                </button>
                                                {!profile.isBuiltin && (
                                                    <>
                                                        <button
                                                            type="button"
                                                            className="recovery-button recovery-button--ghost recovery-button--small"
                                                            onClick={() => setEditingProfile(profile)}
                                                        >
                                                            {t('standards.manager.edit')}
                                                        </button>
                                                        <button
                                                            type="button"
                                                            className="recovery-button recovery-button--ghost recovery-button--small recovery-button--danger"
                                                            onClick={() => handleDelete(profile.id)}
                                                        >
                                                            {t('standards.manager.delete')}
                                                        </button>
                                                    </>
                                                )}
                                            </div>
                                        </div>
                                        <p className="profile-item__description">{profile.description}</p>
                                        <div className="profile-item__rules">
                                            {profile.rules.map(rule => (
                                                <span key={rule.id} className={`rule-tag ${rule.enabled ? '' : 'rule-tag--disabled'}`}>
                                                    {rule.id} ({t(SEVERITY_KEY[rule.severity])})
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
