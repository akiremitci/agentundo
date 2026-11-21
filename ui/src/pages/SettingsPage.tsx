/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: SettingsPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Settings screen for theme, language, application and data directory details
 */

import { useCallback, useEffect, useRef, useState } from 'react';

import { LOCALE_LABELS, useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type { AppVersionInfo, StorageInfoDto } from '../ipc/types';
import { useTheme, type Theme } from '../theme/ThemeProvider';

/** Themes offered by the segmented control, in display order. */
const THEMES: readonly Theme[] = ['light', 'dark'];

function messageOf(cause: unknown): string {
    return cause instanceof Error ? cause.message : String(cause);
}

/**
 * Reported Tauri version, or `null` when the shell did not provide one.
 *
 * The desktop command always reports a version, but the browser preview
 * serves a placeholder whose value is deliberately absent; rendering that
 * honestly is better than printing "null".
 */
function reportedTauriVersion(info: AppVersionInfo | null): string | null {
    if (info === null || typeof info.tauriVersion !== 'string' || info.tauriVersion === '') {
        return null;
    }
    return info.tauriVersion;
}

/** Settings screen: preferences, runtime information and the safety safeguards. */
export function SettingsPage() {
    const { t, locale, setLocale, localeOptions } = useI18n();
    const { theme, setTheme } = useTheme();

    const [versionInfo, setVersionInfo] = useState<AppVersionInfo | null>(null);
    const [versionError, setVersionError] = useState<string | null>(null);
    const [versionLoading, setVersionLoading] = useState(true);

    const [storageInfo, setStorageInfo] = useState<StorageInfoDto | null>(null);
    const [storageError, setStorageError] = useState<string | null>(null);
    const [storageLoading, setStorageLoading] = useState(true);

    /** Set while a user-triggered refresh runs, so the button can report it. */
    const [refreshing, setRefreshing] = useState(false);

    /**
     * Monotonic token of the newest version read.
     *
     * A refresh must discard the response of an older, slower read, otherwise
     * that read could overwrite details that were already re-read.
     */
    const versionRequestRef = useRef(0);
    /** Monotonic token of the newest data directory read. */
    const storageRequestRef = useRef(0);

    const loadVersion = useCallback(async () => {
        const request = versionRequestRef.current + 1;
        versionRequestRef.current = request;
        setVersionLoading(true);
        setVersionError(null);
        try {
            const info = await ipc.appVersion();
            if (versionRequestRef.current !== request) {
                return;
            }
            setVersionInfo(info);
        } catch (cause) {
            if (versionRequestRef.current !== request) {
                return;
            }
            // A failed read must not keep a previously read payload on screen.
            setVersionInfo(null);
            setVersionError(messageOf(cause));
        } finally {
            // The newest read owns the busy flag; an invalidated one returns
            // above and leaves the flag to the read that replaced it.
            if (versionRequestRef.current === request) {
                setVersionLoading(false);
            }
        }
    }, []);

    const loadStorage = useCallback(async () => {
        const request = storageRequestRef.current + 1;
        storageRequestRef.current = request;
        setStorageLoading(true);
        setStorageError(null);
        try {
            const info = await ipc.storageInfo();
            if (storageRequestRef.current !== request) {
                return;
            }
            setStorageInfo(info);
        } catch (cause) {
            if (storageRequestRef.current !== request) {
                return;
            }
            // A failed read must not masquerade as a missing directory.
            setStorageInfo(null);
            setStorageError(messageOf(cause));
        } finally {
            if (storageRequestRef.current === request) {
                setStorageLoading(false);
            }
        }
    }, []);

    useEffect(() => {
        void Promise.all([loadVersion(), loadStorage()]);
    }, [loadStorage, loadVersion]);

    const handleRefresh = async () => {
        setRefreshing(true);
        try {
            await Promise.all([loadVersion(), loadStorage()]);
        } finally {
            setRefreshing(false);
        }
    };

    const tauriVersion = reportedTauriVersion(versionInfo);

    return (
        <section className="settings" aria-labelledby="settings-title">
            <div className="settings__header">
                <div className="settings__identity">
                    <span className="section__eyebrow">{t('settings.eyebrow')}</span>
                    <h1 className="section__title" id="settings-title">
                        {t('sections.settings.title')}
                    </h1>
                </div>
                <button
                    type="button"
                    className="recovery-button"
                    disabled={refreshing}
                    aria-busy={refreshing}
                    onClick={() => void handleRefresh()}
                >
                    {refreshing ? t('settings.refreshing') : t('settings.refresh')}
                </button>
            </div>
            <p className="section__description">{t('sections.settings.description')}</p>

            {!isTauriRuntime() && (
                <p className="recovery-note" role="note">
                    {t('settings.browserPreviewNote')}
                </p>
            )}

            <div className="settings__grid">
                <section
                    className="recovery-panel settings-card"
                    aria-labelledby="settings-theme-title"
                >
                    <h2 className="recovery-panel__title" id="settings-theme-title">
                        {t('settings.themeTitle')}
                    </h2>
                    {/* The segmented control edits the same theme context the
                        header toggle reads, so both stay in sync by design. */}
                    <fieldset className="settings-choice">
                        <legend>{t('settings.themeLegend')}</legend>
                        <div className="settings-segmented">
                            {THEMES.map((value) => (
                                <label
                                    key={value}
                                    className={`settings-segmented__option${
                                        theme === value
                                            ? ' settings-segmented__option--active'
                                            : ''
                                    }`}
                                >
                                    <input
                                        type="radio"
                                        name="settings-theme"
                                        value={value}
                                        checked={theme === value}
                                        onChange={() => setTheme(value)}
                                    />
                                    <span>
                                        {value === 'light'
                                            ? t('common.themeLight')
                                            : t('common.themeDark')}
                                    </span>
                                </label>
                            ))}
                        </div>
                    </fieldset>
                    <p className="recovery-panel__hint">{t('settings.themeHint')}</p>
                </section>

                <section
                    className="recovery-panel settings-card"
                    aria-labelledby="settings-language-title"
                >
                    <h2 className="recovery-panel__title" id="settings-language-title">
                        {t('settings.languageTitle')}
                    </h2>
                    {/* Besides the header switcher, the locale is the one the
                        i18n provider persists; no extra storage key is added. */}
                    <fieldset className="settings-choice">
                        <legend>{t('settings.languageLegend')}</legend>
                        <div className="settings-segmented">
                            {localeOptions.map((option) => (
                                <label
                                    key={option}
                                    className={`settings-segmented__option${
                                        locale === option
                                            ? ' settings-segmented__option--active'
                                            : ''
                                    }`}
                                >
                                    <input
                                        type="radio"
                                        name="settings-language"
                                        value={option}
                                        checked={locale === option}
                                        onChange={() => setLocale(option)}
                                    />
                                    <span>{LOCALE_LABELS[option]}</span>
                                </label>
                            ))}
                        </div>
                    </fieldset>
                    <p className="recovery-panel__hint">{t('settings.languageHint')}</p>
                </section>

                <section
                    className="recovery-panel settings-card"
                    aria-labelledby="settings-app-title"
                >
                    <h2 className="recovery-panel__title" id="settings-app-title">
                        {t('settings.appInfoTitle')}
                    </h2>

                    {versionLoading ? (
                        <p className="recovery-empty" role="status">
                            {t('settings.appInfoLoading')}
                        </p>
                    ) : versionError !== null ? (
                        <div className="recovery-alert" role="alert">
                            <div>
                                <strong>{t('settings.appInfoErrorTitle')}</strong>
                                <p>{versionError}</p>
                            </div>
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={() => void loadVersion()}
                            >
                                {t('settings.retry')}
                            </button>
                        </div>
                    ) : versionInfo !== null ? (
                        <dl className="recovery-meta">
                            <div>
                                <dt>{t('settings.productName')}</dt>
                                <dd>{versionInfo.name}</dd>
                            </div>
                            <div>
                                <dt>{t('settings.version')}</dt>
                                <dd className="recovery-mono">{versionInfo.version}</dd>
                            </div>
                            <div>
                                <dt>{t('settings.tauriVersion')}</dt>
                                <dd className="recovery-mono">
                                    {tauriVersion ?? t('settings.tauriUnavailable')}
                                </dd>
                            </div>
                        </dl>
                    ) : null}
                </section>

                <section
                    className="recovery-panel settings-card"
                    aria-labelledby="settings-data-title"
                >
                    <h2 className="recovery-panel__title" id="settings-data-title">
                        {t('settings.dataTitle')}
                    </h2>
                    <p className="recovery-panel__hint">{t('settings.dataHint')}</p>

                    {storageLoading ? (
                        <p className="recovery-empty" role="status">
                            {t('settings.dataLoading')}
                        </p>
                    ) : storageError !== null ? (
                        <div className="recovery-alert" role="alert">
                            <div>
                                <strong>{t('settings.dataErrorTitle')}</strong>
                                <p>{storageError}</p>
                            </div>
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={() => void loadStorage()}
                            >
                                {t('settings.retry')}
                            </button>
                        </div>
                    ) : storageInfo !== null ? (
                        <>
                            <dl className="recovery-meta">
                                <div>
                                    <dt>{t('settings.dataPath')}</dt>
                                    <dd className="recovery-mono" title={storageInfo.dataDir}>
                                        {storageInfo.dataDir}
                                    </dd>
                                </div>
                                <div>
                                    <dt>{t('settings.dataState')}</dt>
                                    <dd>
                                        <span
                                            className={`recovery-badge ${
                                                storageInfo.exists
                                                    ? 'recovery-badge--applied'
                                                    : 'recovery-badge--keep-current'
                                            }`}
                                            role="status"
                                        >
                                            {storageInfo.exists
                                                ? t('settings.dataPresent')
                                                : t('settings.dataMissing')}
                                        </span>
                                    </dd>
                                </div>
                            </dl>
                            {!storageInfo.exists && (
                                <p className="recovery-panel__hint">
                                    {t('settings.dataMissingHint')}
                                </p>
                            )}
                        </>
                    ) : null}
                </section>

                <section
                    className="recovery-panel settings-card settings-card--wide"
                    aria-labelledby="settings-policy-title"
                >
                    <h2 className="recovery-panel__title" id="settings-policy-title">
                        {t('settings.policyTitle')}
                    </h2>
                    {/* Informational only: these safeguards live in the backend
                        and deliberately have no toggle anywhere in the UI. */}
                    <p className="recovery-panel__hint">{t('settings.policyIntro')}</p>
                    <ul className="settings-policy">
                        <li>{t('settings.policyConfirm')}</li>
                        <li>{t('settings.policyFingerprint')}</li>
                        <li>{t('settings.policyResolutions')}</li>
                    </ul>
                    <p className="recovery-panel__hint">{t('settings.policyFooter')}</p>
                </section>
            </div>
        </section>
    );
}
