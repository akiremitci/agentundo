/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AiProvidersPage.tsx
 * Author: Ahmet Kiremitci
 * Description: AI provider configuration screen with keychain-backed API keys
 */

import { useEffect, useMemo, useState } from 'react';

import { ConnectionState, LastObserved, StatusPill } from '../components/status';
import { Button, Card, EmptyState, Field, Input, PageHeader, Select, Skeleton } from '../components/ui';
import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    AiProviderDto,
    AiProviderModelDto,
    AiProviderSaveRequestDto,
} from '../ipc/types';
import '../styles/screens/providers.css';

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

function kindLabelKey(
    kind: AiProviderDto['kind'],
): 'providers.kindOllama' | 'providers.kindOpenAiCompatible' | 'providers.kindOpenRouter' {
    if (kind === 'ollama') return 'providers.kindOllama';
    if (kind === 'openrouter') return 'providers.kindOpenRouter';
    return 'providers.kindOpenAiCompatible';
}

export function AiProvidersPage() {
    const { t } = useI18n();
    const [providers, setProviders] = useState<readonly AiProviderDto[]>([]);
    const [form, setForm] = useState<ProviderForm>(emptyForm);
    const [draftModels, setDraftModels] = useState<AiProviderModelDto[]>([]);
    const [loading, setLoading] = useState(true);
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
        } finally {
            setLoading(false);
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
        <section className="providers-page" aria-labelledby="providers-title">
            <PageHeader
                eyebrow={t('nav.providers')}
                title={t('sections.providers.title')}
                description={t('sections.providers.description')}
                id="providers-title"
            />

            {!isTauriRuntime() && (
                <p className="settings-note providers-page__notice" role="note">
                    {t('providers.browserPreviewNote')}
                </p>
            )}

            {error !== null && (
                <div className="settings-alert" role="alert">
                    <div className="settings-alert__body">
                        <p className="settings-alert__title">{t('providers.errorTitle')}</p>
                        <p className="settings-alert__message">{error}</p>
                    </div>
                    <Button variant="ghost" size="sm" onClick={() => setError(null)}>
                        {t('providers.retry')}
                    </Button>
                </div>
            )}
            {notice !== null && (
                <p className="settings-note providers-page__notice" role="status">
                    {notice}
                </p>
            )}

            <div className="providers-page__grid">
                <section aria-label={t('providers.listTitle')}>
                    <Card
                        title={t('providers.listTitle')}
                        actions={
                            <StatusPill
                                variant="neutral"
                                label={String(providers.length)}
                            />
                        }
                    >
                        <p className="settings-note">{t('providers.listHint')}</p>
                        {loading ? (
                            <div role="status" aria-label={t('providers.listTitle')}>
                                <Skeleton height="3.5rem" />
                                <Skeleton height="3.5rem" />
                            </div>
                        ) : providers.length === 0 ? (
                            <EmptyState
                                compact
                                title={t('providers.emptyTitle')}
                                description={t('providers.empty')}
                            />
                        ) : (
                            <ul className="providers-list">
                                {providers.map((provider) => {
                                    const selectedRow = provider.id === form.id;
                                    return (
                                        <li key={provider.id} className="providers-list__item">
                                            <button
                                                type="button"
                                                className={
                                                    selectedRow
                                                        ? 'providers-list__button providers-list__button--selected'
                                                        : 'providers-list__button'
                                                }
                                                onClick={() => {
                                                    setForm(formOf(provider));
                                                    setDraftModels([...provider.models]);
                                                    setNotice(null);
                                                }}
                                            >
                                                <div className="providers-list__top">
                                                    <span className="providers-list__name">{provider.label}</span>
                                                    <StatusPill
                                                        variant={provider.enabled ? 'info' : 'neutral'}
                                                        label={provider.enabled ? t('providers.enabled') : t('providers.disabled')}
                                                    />
                                                </div>
                                                <div className="providers-list__meta">
                                                    <span>{t(kindLabelKey(provider.kind))}</span>
                                                    <span>
                                                        {provider.isLocal
                                                            ? t('providers.localBadge')
                                                            : t('providers.externalBadge')}
                                                    </span>
                                                    <span>
                                                        {provider.models.length} {t('providers.modelsTitle').toLowerCase()}
                                                    </span>
                                                </div>
                                                <div className="providers-list__status">
                                                    <ConnectionState
                                                        state="unknown"
                                                        label={t('providers.availabilityUnknown')}
                                                    />
                                                </div>
                                            </button>
                                        </li>
                                    );
                                })}
                            </ul>
                        )}
                        <div className="providers-form__actions" style={{ marginTop: 'var(--au-space-3)' }}>
                            <Button
                                variant="ghost"
                                onClick={() => {
                                    setForm(emptyForm());
                                    setDraftModels([]);
                                    setNotice(null);
                                }}
                            >
                                {t('providers.create')}
                            </Button>
                        </div>
                    </Card>
                </section>

                <section aria-label={t('providers.addTitle')}>
                    <Card title={t('providers.addTitle')}>
                        <div className="providers-form">
                            <div className="providers-availability">
                                <div className="providers-availability__row">
                                    <ConnectionState
                                        state="unknown"
                                        label={t('providers.availabilityUnknown')}
                                    />
                                    <LastObserved />
                                </div>
                                <p className="providers-availability__hint">
                                    {t('providers.availabilityHint')}
                                </p>
                            </div>

                            <div className="providers-form__section">
                                <div>
                                    <p className="providers-form__section-title">{t('providers.configurationTitle')}</p>
                                    <p className="providers-form__section-hint">{t('providers.configurationHint')}</p>
                                </div>
                                <div className="providers-form__grid">
                                    <Field label={t('providers.kind')}>
                                        <Select
                                            value={form.kind}
                                            onChange={(event) => updateKind(event.target.value as AiProviderDto['kind'])}
                                        >
                                            {PROVIDER_KINDS.map((entry) => (
                                                <option key={entry.kind} value={entry.kind}>
                                                    {t(entry.labelKey)}
                                                </option>
                                            ))}
                                        </Select>
                                    </Field>
                                    <Field label={t('providers.label')}>
                                        <Input
                                            type="text"
                                            value={form.label}
                                            placeholder={t('providers.labelPlaceholder')}
                                            onChange={(event) => setForm({ ...form, label: event.target.value })}
                                        />
                                    </Field>
                                </div>
                                <Field label={t('providers.baseUrl')}>
                                    <Input
                                        type="url"
                                        value={form.baseUrl}
                                        placeholder={t('providers.baseUrlPlaceholder')}
                                        onChange={(event) => setForm({ ...form, baseUrl: event.target.value })}
                                    />
                                </Field>
                                <Field label={t('providers.defaultModel')}>
                                    <Input
                                        type="text"
                                        value={form.defaultModel}
                                        onChange={(event) => setForm({ ...form, defaultModel: event.target.value })}
                                    />
                                </Field>
                                <div className="providers-form__checks">
                                    <label className="providers-check">
                                        <input
                                            type="checkbox"
                                            checked={form.enabled}
                                            onChange={(event) => setForm({ ...form, enabled: event.target.checked })}
                                        />
                                        <span>{t('providers.enabled')}</span>
                                    </label>
                                    <label className="providers-check">
                                        <input
                                            type="checkbox"
                                            checked={form.isLocal}
                                            onChange={(event) => setForm({ ...form, isLocal: event.target.checked })}
                                        />
                                        <span>{t('providers.isLocal')}</span>
                                    </label>
                                </div>
                            </div>

                            <div className="providers-form__section">
                                <div>
                                    <p className="providers-form__section-title">{t('providers.securityTitle')}</p>
                                    <p className="providers-form__section-hint">{t('providers.securityHint')}</p>
                                </div>
                                <label className="providers-check">
                                    <input
                                        type="checkbox"
                                        checked={form.requiresKey}
                                        onChange={(event) => setForm({ ...form, requiresKey: event.target.checked })}
                                    />
                                    <span>{t('providers.requiresKey')}</span>
                                </label>
                                {form.requiresKey && (
                                    <>
                                        <Field
                                            label={t('providers.apiKey')}
                                            hint={selected?.hasApiKey ? t('providers.apiKeyStored') : t('providers.apiKeyMissing')}
                                        >
                                            <Input
                                                type="password"
                                                value={form.apiKey}
                                                placeholder={t('providers.apiKeyPlaceholder')}
                                                autoComplete="off"
                                                onChange={(event) => setForm({ ...form, apiKey: event.target.value })}
                                            />
                                        </Field>
                                        <label className="providers-check">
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

                            <p className="providers-form__note">{t('providers.freeNote')}</p>

                            <div className="providers-form__actions">
                                <Button
                                    variant="primary"
                                    loading={busy === 'save'}
                                    disabled={busy !== null || form.label.trim() === '' || form.baseUrl.trim() === ''}
                                    onClick={() => void handleSave()}
                                >
                                    {form.id === null ? t('providers.create') : t('providers.save')}
                                </Button>
                                {form.id !== null && (
                                    <Button
                                        variant="ghost"
                                        loading={busy === 'delete'}
                                        disabled={busy !== null}
                                        onClick={() => void handleDelete()}
                                    >
                                        {t('providers.delete')}
                                    </Button>
                                )}
                            </div>
                        </div>
                    </Card>
                </section>
            </div>

            <section aria-label={t('providers.modelsTitle')}>
                <Card title={t('providers.modelsTitle')}>
                    <div className="providers-models">
                        <p className="settings-note">{t('providers.modelsHint')}</p>
                        {form.id === null ? (
                            <p className="settings-note">{t('providers.noModels')}</p>
                        ) : (
                            <>
                                {draftModels.length === 0 ? (
                                    <p className="settings-note">{t('providers.noModels')}</p>
                                ) : (
                                    <ul className="providers-models__list">
                                        {draftModels.map((entry, index) => (
                                            <li key={index} className="providers-model">
                                                <Field label={t('providers.modelName')}>
                                                    <Input
                                                        type="text"
                                                        value={entry.model}
                                                        onChange={(event) => updateModel(index, { model: event.target.value })}
                                                    />
                                                </Field>
                                                <label className="providers-check providers-model__free">
                                                    <input
                                                        type="checkbox"
                                                        checked={entry.verifiedFree}
                                                        onChange={(event) =>
                                                            updateModel(index, { verifiedFree: event.target.checked })
                                                        }
                                                    />
                                                    <span>{t('providers.verifiedFree')}</span>
                                                </label>
                                                <Field label={t('providers.contextWindow')}>
                                                    <Input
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
                                                </Field>
                                                <Button
                                                    variant="ghost"
                                                    size="sm"
                                                    onClick={() =>
                                                        setDraftModels((current) =>
                                                            current.filter((_entry, position) => position !== index),
                                                        )
                                                    }
                                                >
                                                    {t('providers.removeModel')}
                                                </Button>
                                            </li>
                                        ))}
                                    </ul>
                                )}
                                <div className="providers-form__actions">
                                    <Button
                                        variant="ghost"
                                        onClick={() =>
                                            setDraftModels((current) => [
                                                ...current,
                                                { model: '', verifiedFree: false, contextWindow: null },
                                            ])
                                        }
                                    >
                                        {t('providers.addModel')}
                                    </Button>
                                    <Button
                                        variant="secondary"
                                        loading={busy === 'refresh'}
                                        disabled={busy !== null}
                                        onClick={() => void handleRefreshModels()}
                                    >
                                        {t('providers.refreshModels')}
                                    </Button>
                                    <Button
                                        variant="primary"
                                        loading={busy === 'models'}
                                        disabled={busy !== null}
                                        onClick={() => void handleModelsSave()}
                                    >
                                        {t('providers.saveModels')}
                                    </Button>
                                </div>
                            </>
                        )}
                    </div>
                </Card>
            </section>
        </section>
    );
}
