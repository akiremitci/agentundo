/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AiProvidersPage.tsx
 * Author: Ahmet Kiremitci
 * Description: AI provider configuration screen with keychain-backed API keys
 */

import { useEffect, useMemo, useState } from 'react';

import { useI18n } from '../i18n';
import { ipc } from '../ipc/client';
import type {
    AiProviderDto,
    AiProviderModelDto,
    AiProviderSaveRequestDto,
} from '../ipc/types';

function messageOf(cause: unknown): string {
    return cause instanceof Error ? cause.message : String(cause);
}

/** Provider kinds offered by the form. */
const PROVIDER_KINDS: readonly {
    readonly kind: AiProviderDto['kind'];
    readonly labelKey: 'providers.kindOllama' | 'providers.kindOpenAiCompatible' | 'providers.kindOpenRouter';
    readonly baseUrl: string;
    readonly isLocal: boolean;
    readonly requiresKey: boolean;
}[] = [
    {
        kind: 'ollama',
        labelKey: 'providers.kindOllama',
        baseUrl: 'http://127.0.0.1:11434',
        isLocal: true,
        requiresKey: false,
    },
    {
        kind: 'openai-compatible',
        labelKey: 'providers.kindOpenAiCompatible',
        baseUrl: 'https://api.example.com/v1',
        isLocal: false,
        requiresKey: true,
    },
    {
        kind: 'openrouter',
        labelKey: 'providers.kindOpenRouter',
        baseUrl: 'https://openrouter.ai/api/v1',
        isLocal: false,
        requiresKey: true,
    },
];

/** Mutable form state of one provider. */
interface ProviderForm {
    id: number | null;
    kind: AiProviderDto['kind'];
    label: string;
    baseUrl: string;
    defaultModel: string;
    enabled: boolean;
    isLocal: boolean;
    requiresKey: boolean;
    apiKey: string;
    clearApiKey: boolean;
}

function emptyForm(): ProviderForm {
    return {
        id: null,
        kind: 'ollama',
        label: '',
        baseUrl: 'http://127.0.0.1:11434',
        defaultModel: '',
        enabled: true,
        isLocal: true,
        requiresKey: false,
        apiKey: '',
        clearApiKey: false,
    };
}

function formOf(provider: AiProviderDto): ProviderForm {
    return {
        id: provider.id,
        kind: provider.kind,
        label: provider.label,
        baseUrl: provider.baseUrl,
        defaultModel: provider.defaultModel ?? '',
        enabled: provider.enabled,
        isLocal: provider.isLocal,
        requiresKey: provider.requiresKey,
        apiKey: '',
        clearApiKey: false,
    };
}

export function AiProvidersPage() {
    const { t } = useI18n();
    const [providers, setProviders] = useState<readonly AiProviderDto[]>([]);
    const [form, setForm] = useState<ProviderForm>(emptyForm);
    const [draftModels, setDraftModels] = useState<AiProviderModelDto[]>([]);
    const [busy, setBusy] = useState<string | null>(null);
    const [error, setError] = useState<string | null>(null);
    const [notice, setNotice] = useState<string | null>(null);

    const selected = useMemo(
        () => providers.find((provider) => provider.id === form.id) ?? null,
        [providers, form.id],
    );

    const load = async (keepSelection = true) => {
        try {
            const loaded = await ipc.providerList();
            setProviders(loaded);
            if (!keepSelection) {
                setForm(emptyForm());
                setDraftModels([]);
                return;
            }
            const current = loaded.find((provider) => provider.id === form.id) ?? loaded[0];
            if (current !== undefined) {
                setForm(formOf(current));
                setDraftModels([...current.models]);
            }
        } catch (cause) {
            setError(messageOf(cause));
        }
    };

    useEffect(() => {
        void load(false);
        // Load once; later refreshes keep the selection.
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);

    const updateKind = (kind: AiProviderDto['kind']) => {
        const preset = PROVIDER_KINDS.find((entry) => entry.kind === kind);
        setForm((current) => ({
            ...current,
            kind,
            baseUrl: preset?.baseUrl ?? current.baseUrl,
            isLocal: preset?.isLocal ?? current.isLocal,
            requiresKey: preset?.requiresKey ?? current.requiresKey,
        }));
    };

    const handleSave = async () => {
        setBusy('save');
        setError(null);
        setNotice(null);
        try {
            const request: AiProviderSaveRequestDto = {
                id: form.id,
                kind: form.kind,
                label: form.label.trim(),
                baseUrl: form.baseUrl.trim(),
                defaultModel: form.defaultModel.trim() === '' ? null : form.defaultModel.trim(),
                enabled: form.enabled,
                isLocal: form.isLocal,
                requiresKey: form.requiresKey,
                clearApiKey: form.clearApiKey,
            };
            if (form.apiKey.trim() !== '') {
                request.apiKey = form.apiKey.trim();
            }
            const saved = await ipc.providerSave(request);
            setForm(formOf(saved));
            setDraftModels([...saved.models]);
            await load();
            setNotice(t('providers.modelsSaved'));
        } catch (cause) {
            setError(messageOf(cause));
        } finally {
            setBusy(null);
        }
    };

    const handleDelete = async () => {
        if (form.id === null || !window.confirm(t('providers.deleteConfirm'))) {
            return;
        }
        setBusy('delete');
        setError(null);
        try {
            await ipc.providerDelete(form.id);
            setForm(emptyForm());
            setDraftModels([]);
            await load(false);
        } catch (cause) {
            setError(messageOf(cause));
        } finally {
            setBusy(null);
        }
    };

    const handleModelsSave = async () => {
        if (form.id === null) {
            return;
        }
        setBusy('models');
        setError(null);
        setNotice(null);
        try {
            const models = await ipc.providerModelsSave({
                providerId: form.id,
                models: draftModels
                    .map((entry) => ({
                        model: entry.model.trim(),
                        verifiedFree: entry.verifiedFree,
                        contextWindow: entry.contextWindow,
                    }))
                    .filter((entry) => entry.model !== ''),
            });
            setDraftModels([...models]);
            await load();
            setNotice(t('providers.modelsSaved'));
        } catch (cause) {
            setError(messageOf(cause));
        } finally {
            setBusy(null);
        }
    };

    const handleRefreshModels = async () => {
        if (form.id === null) {
            return;
        }
        setBusy('refresh');
        setError(null);
        setNotice(null);
        try {
            const models = await ipc.providerRefreshModels(form.id);
            setDraftModels([...models]);
            await load();
        } catch (cause) {
            setError(messageOf(cause));
        } finally {
            setBusy(null);
        }
    };

    const updateModel = (index: number, patch: Partial<AiProviderModelDto>) => {
        setDraftModels((current) =>
            current.map((entry, position) =>
                position === index ? { ...entry, ...patch } : entry,
            ),
        );
    };

    return (
        <section className="providers" aria-labelledby="providers-title">
            <header className="review-hero">
                <div>
                    <p className="review-eyebrow">{t('nav.providers')}</p>
                    <h1 id="providers-title">{t('sections.providers.title')}</h1>
                    <p>{t('sections.providers.description')}</p>
                </div>
            </header>

            {error !== null && (
                <div className="review-error-banner" role="alert">
                    <span>{t('providers.errorTitle')}: {error}</span>
                    <button type="button" className="review-button review-button--ghost" onClick={() => setError(null)}>
                        {t('providers.retry')}
                    </button>
                </div>
            )}
            {notice !== null && <p className="review-note" role="status">{notice}</p>}

            <div className="review-controls">
                <section className="review-panel" aria-label={t('providers.listTitle')}>
                    <div className="review-panel__head">
                        <h2 className="review-panel__title">{t('providers.listTitle')}</h2>
                        <span className="review-panel__hint">{t('providers.listHint')}</span>
                    </div>
                    {providers.length === 0 ? (
                        <div className="review-empty">
                            <p>{t('providers.empty')}</p>
                            <p>{t('providers.browserPreviewNote')}</p>
                        </div>
                    ) : (
                        <ul className="providers__list">
                            {providers.map((provider) => (
                                <li key={provider.id}>
                                    <button
                                        type="button"
                                        className={
                                            provider.id === form.id
                                                ? 'providers__row providers__row--selected'
                                                : 'providers__row'
                                        }
                                        onClick={() => {
                                            setForm(formOf(provider));
                                            setDraftModels([...provider.models]);
                                            setNotice(null);
                                        }}
                                    >
                                        <span className="providers__label">{provider.label}</span>
                                        <span className="providers__meta">
                                            {t(
                                                provider.kind === 'ollama'
                                                    ? 'providers.kindOllama'
                                                    : provider.kind === 'openrouter'
                                                      ? 'providers.kindOpenRouter'
                                                      : 'providers.kindOpenAiCompatible',
                                            )}
                                        </span>
                                        <span className="providers__meta">
                                            {provider.isLocal
                                                ? t('review.localEndpoint')
                                                : t('review.externalEndpoint')}
                                        </span>
                                        <span className="providers__meta">
                                            {provider.models.length} {t('providers.modelsTitle')}
                                        </span>
                                        <span
                                            className={
                                                provider.enabled
                                                    ? 'review-badge review-badge--run-completed'
                                                    : 'review-badge review-badge--run-interrupted'
                                            }
                                        >
                                            {provider.enabled ? t('providers.enabled') : t('providers.disabled')}
                                        </span>
                                    </button>
                                </li>
                            ))}
                        </ul>
                    )}
                    <button
                        type="button"
                        className="review-button review-button--ghost"
                        onClick={() => {
                            setForm(emptyForm());
                            setDraftModels([]);
                            setNotice(null);
                        }}
                    >
                        {t('providers.create')}
                    </button>
                </section>

                <section className="review-panel" aria-label={t('providers.addTitle')}>
                    <div className="review-panel__head">
                        <h2 className="review-panel__title">{t('providers.addTitle')}</h2>
                        <span className="review-panel__hint">{t('providers.addHint')}</span>
                    </div>
                    <div className="review-form">
                        <label className="review-field">
                            <span>{t('providers.kind')}</span>
                            <select value={form.kind} onChange={(event) => updateKind(event.target.value as AiProviderDto['kind'])}>
                                {PROVIDER_KINDS.map((entry) => (
                                    <option key={entry.kind} value={entry.kind}>
                                        {t(entry.labelKey)}
                                    </option>
                                ))}
                            </select>
                        </label>
                        <label className="review-field">
                            <span>{t('providers.label')}</span>
                            <input
                                type="text"
                                value={form.label}
                                placeholder={t('providers.labelPlaceholder')}
                                onChange={(event) => setForm({ ...form, label: event.target.value })}
                            />
                        </label>
                        <label className="review-field">
                            <span>{t('providers.baseUrl')}</span>
                            <input
                                type="url"
                                value={form.baseUrl}
                                placeholder={t('providers.baseUrlPlaceholder')}
                                onChange={(event) => setForm({ ...form, baseUrl: event.target.value })}
                            />
                        </label>
                        <label className="review-field">
                            <span>{t('providers.defaultModel')}</span>
                            <input
                                type="text"
                                value={form.defaultModel}
                                onChange={(event) => setForm({ ...form, defaultModel: event.target.value })}
                            />
                        </label>
                        <label className="review-check">
                            <input
                                type="checkbox"
                                checked={form.enabled}
                                onChange={(event) => setForm({ ...form, enabled: event.target.checked })}
                            />
                            <span>{t('providers.enabled')}</span>
                        </label>
                        <label className="review-check">
                            <input
                                type="checkbox"
                                checked={form.isLocal}
                                onChange={(event) => setForm({ ...form, isLocal: event.target.checked })}
                            />
                            <span>{t('providers.isLocal')}</span>
                        </label>
                        <label className="review-check">
                            <input
                                type="checkbox"
                                checked={form.requiresKey}
                                onChange={(event) => setForm({ ...form, requiresKey: event.target.checked })}
                            />
                            <span>{t('providers.requiresKey')}</span>
                        </label>
                        {form.requiresKey && (
                            <>
                                <label className="review-field">
                                    <span>{t('providers.apiKey')}</span>
                                    <input
                                        type="password"
                                        value={form.apiKey}
                                        placeholder={t('providers.apiKeyPlaceholder')}
                                        autoComplete="off"
                                        onChange={(event) => setForm({ ...form, apiKey: event.target.value })}
                                    />
                                    <small>
                                        {selected?.hasApiKey
                                            ? t('providers.apiKeyStored')
                                            : t('providers.apiKeyMissing')}
                                    </small>
                                </label>
                                <label className="review-check">
                                    <input
                                        type="checkbox"
                                        checked={form.clearApiKey}
                                        onChange={(event) => setForm({ ...form, clearApiKey: event.target.checked })}
                                    />
                                    <span>{t('providers.clearKey')}</span>
                                </label>
                            </>
                        )}
                    </div>
                    <p className="review-note">{t('providers.freeNote')}</p>
                    <div className="review-actions">
                        <button
                            type="button"
                            className="review-button review-button--primary"
                            disabled={busy !== null || form.label.trim() === '' || form.baseUrl.trim() === ''}
                            onClick={() => void handleSave()}
                        >
                            {busy === 'save' ? t('providers.saving') : form.id === null ? t('providers.create') : t('providers.save')}
                        </button>
                        {form.id !== null && (
                            <button
                                type="button"
                                className="review-button review-button--ghost"
                                disabled={busy !== null}
                                onClick={() => void handleDelete()}
                            >
                                {busy === 'delete' ? t('providers.deleting') : t('providers.delete')}
                            </button>
                        )}
                    </div>
                </section>
            </div>

            <section className="review-panel" aria-label={t('providers.modelsTitle')}>
                <div className="review-panel__head">
                    <h2 className="review-panel__title">{t('providers.modelsTitle')}</h2>
                    <span className="review-panel__hint">{t('providers.modelsHint')}</span>
                </div>
                {form.id === null ? (
                    <p className="review-note">{t('providers.noModels')}</p>
                ) : (
                    <>
                        {draftModels.length === 0 ? (
                            <p className="review-note">{t('providers.noModels')}</p>
                        ) : (
                            <ul className="providers__models">
                                {draftModels.map((entry, index) => (
                                    <li key={index} className="providers__model">
                                        <label className="review-field">
                                            <span>{t('providers.modelName')}</span>
                                            <input
                                                type="text"
                                                value={entry.model}
                                                onChange={(event) => updateModel(index, { model: event.target.value })}
                                            />
                                        </label>
                                        <label className="review-check">
                                            <input
                                                type="checkbox"
                                                checked={entry.verifiedFree}
                                                onChange={(event) =>
                                                    updateModel(index, { verifiedFree: event.target.checked })
                                                }
                                            />
                                            <span>{t('providers.verifiedFree')}</span>
                                        </label>
                                        <label className="review-field">
                                            <span>{t('providers.contextWindow')}</span>
                                            <input
                                                type="number"
                                                min={0}
                                                value={entry.contextWindow ?? ''}
                                                onChange={(event) =>
                                                    updateModel(index, {
                                                        contextWindow:
                                                            event.target.value === ''
                                                                ? null
                                                                : Number(event.target.value),
                                                    })
                                                }
                                            />
                                        </label>
                                        <button
                                            type="button"
                                            className="review-button review-button--ghost"
                                            onClick={() =>
                                                setDraftModels((current) =>
                                                    current.filter((_entry, position) => position !== index),
                                                )
                                            }
                                        >
                                            {t('providers.removeModel')}
                                        </button>
                                    </li>
                                ))}
                            </ul>
                        )}
                        <div className="review-actions">
                            <button
                                type="button"
                                className="review-button review-button--ghost"
                                onClick={() =>
                                    setDraftModels((current) => [
                                        ...current,
                                        { model: '', verifiedFree: false, contextWindow: null },
                                    ])
                                }
                            >
                                {t('providers.addModel')}
                            </button>
                            <button
                                type="button"
                                className="review-button"
                                disabled={busy !== null}
                                onClick={() => void handleRefreshModels()}
                            >
                                {busy === 'refresh' ? t('providers.refreshing') : t('providers.refreshModels')}
                            </button>
                            <button
                                type="button"
                                className="review-button review-button--primary"
                                disabled={busy !== null}
                                onClick={() => void handleModelsSave()}
                            >
                                {t('providers.saveModels')}
                            </button>
                        </div>
                    </>
                )}
            </section>
        </section>
    );
}
