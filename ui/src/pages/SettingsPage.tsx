/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: SettingsPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Settings screen for theme, language, application and data directory details
 */

import { useCallback, useEffect, useRef, useState } from 'react';

import { StatusPill } from '../components/status';
import { Button, Card, PageHeader } from '../components/ui';
import { LOCALE_LABELS, useI18n } from '../i18n';
import type { Locale, TranslationKey } from '../i18n/types';
import { ipc, isTauriRuntime } from '../ipc/client';
import type {
    AppVersionInfo,
    IntegrationAdapterDto,
    IntegrationLiveEventDto,
    MonitorStatusDto,
    StartupStatusDto,
    StorageInfoDto,
} from '../ipc/types';
import { useTheme, type Theme } from '../theme/ThemeProvider';
import '../styles/screens/settings.css';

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


/** Formats a Unix millisecond timestamp in the active locale. */
function formatEventTime(millis: number, locale: string): string {
    const date = new Date(millis);
    if (Number.isNaN(date.getTime())) {
        return String(millis);
    }
    return date.toLocaleString(locale);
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

    const [monitor, setMonitor] = useState<MonitorStatusDto | null>(null);
    const [monitorError, setMonitorError] = useState<string | null>(null);
    const [monitorBusy, setMonitorBusy] = useState(false);

    const [startup, setStartup] = useState<StartupStatusDto | null>(null);
    const [startupError, setStartupError] = useState<string | null>(null);
    const [startupBusy, setStartupBusy] = useState(false);

    const [integrations, setIntegrations] = useState<
        readonly IntegrationAdapterDto[] | null
    >(null);
    const [integrationError, setIntegrationError] = useState<string | null>(null);
    const [integrationBusy, setIntegrationBusy] = useState<string | null>(null);
    /** Newest live events, capped so the screen never grows without bound. */
    const [liveEvents, setLiveEvents] = useState<readonly IntegrationLiveEventDto[]>([]);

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

    const loadMonitor = useCallback(async () => {
        setMonitorError(null);
        try {
            setMonitor(await ipc.monitorStatus());
        } catch (cause) {
            setMonitor(null);
            setMonitorError(messageOf(cause));
        }
    }, []);

    const loadStartup = useCallback(async () => {
        setStartupError(null);
        try {
            setStartup(await ipc.startupStatus());
        } catch (cause) {
            setStartup(null);
            setStartupError(messageOf(cause));
        }
    }, []);

    const loadIntegrations = useCallback(async () => {
        setIntegrationError(null);
        try {
            setIntegrations(await ipc.integrationStatus());
        } catch (cause) {
            setIntegrations(null);
            setIntegrationError(messageOf(cause));
        }
    }, []);

    useEffect(() => {
        void Promise.all([
            loadVersion(),
            loadStorage(),
            loadMonitor(),
            loadStartup(),
            loadIntegrations(),
        ]);
    }, [loadIntegrations, loadStorage, loadMonitor, loadStartup, loadVersion]);

    // Adapter events arrive from the backend while this screen is open. Only
    // the newest handful are kept; the full history lives in Activity.
    useEffect(() => {
        if (!isTauriRuntime()) {
            return;
        }
        let stop: (() => void) | undefined;
        let cancelled = false;
        void import('@tauri-apps/api/event')
            .then(({ listen }) =>
                listen<IntegrationLiveEventDto>('agentundo://integration-event', (event) => {
                    setLiveEvents((current) => [event.payload, ...current].slice(0, 12));
                }),
            )
            .then((unlisten) => {
                if (cancelled) {
                    unlisten();
                } else {
                    stop = unlisten;
                }
            })
            .catch(() => {
                // A missing event bridge must not break the settings screen.
            });
        return () => {
            cancelled = true;
            stop?.();
        };
    }, []);

    // A tray action can change the state while this screen is open, so the
    // backend event is followed instead of leaving a stale badge on screen.
    useEffect(() => {
        if (!isTauriRuntime()) {
            return;
        }
        let stop: (() => void) | undefined;
        let cancelled = false;
        void import('@tauri-apps/api/event')
            .then(({ listen }) =>
                listen<MonitorStatusDto>('agentundo://monitor', (event) => {
                    setMonitor(event.payload);
                    setMonitorError(null);
                }),
            )
            .then((unlisten) => {
                if (cancelled) {
                    unlisten();
                } else {
                    stop = unlisten;
                }
            })
            .catch(() => {
                // A missing event bridge must not break the settings screen.
            });
        return () => {
            cancelled = true;
            stop?.();
        };
    }, []);

    const handleRefresh = async () => {
        setRefreshing(true);
        try {
            await Promise.all([
                loadVersion(),
                loadStorage(),
                loadMonitor(),
                loadStartup(),
                loadIntegrations(),
            ]);
        } finally {
            setRefreshing(false);
        }
    };

    const handleIntegrationToggle = async (tool: string, enabled: boolean) => {
        setIntegrationBusy(tool);
        setIntegrationError(null);
        try {
            setIntegrations(await ipc.integrationSetEnabled(tool, enabled));
        } catch (cause) {
            setIntegrationError(`${t('settings.integrationsToggleFailed')}: ${messageOf(cause)}`);
        } finally {
            setIntegrationBusy(null);
        }
    };

    const handlePause = async (paused: boolean) => {
        setMonitorBusy(true);
        setMonitorError(null);
        try {
            setMonitor(await ipc.monitorSetPaused(paused));
        } catch (cause) {
            setMonitorError(messageOf(cause));
        } finally {
            setMonitorBusy(false);
        }
    };

    const handleWatcher = async (enabled: boolean) => {
        setMonitorBusy(true);
        setMonitorError(null);
        try {
            setMonitor(await ipc.monitorSetWatcher(enabled));
        } catch (cause) {
            setMonitorError(messageOf(cause));
        } finally {
            setMonitorBusy(false);
        }
    };

    const handleAutostart = async (enabled: boolean) => {
        setStartupBusy(true);
        setStartupError(null);
        try {
            setStartup(await ipc.startupSetAutostart(enabled));
        } catch (cause) {
            setStartupError(messageOf(cause));
        } finally {
            setStartupBusy(false);
        }
    };

    const handleLocale = (next: Locale) => {
        // The shell mirrors the locale to the native tray menu in one place
        // (`AppLayout`), so this screen only switches the interface language.
        setLocale(next);
    };

    const tauriVersion = reportedTauriVersion(versionInfo);

    return (
        <section className="settings-page" aria-labelledby="settings-title">
            <PageHeader
                eyebrow={t('settings.eyebrow')}
                title={t('sections.settings.title')}
                description={t('sections.settings.description')}
                id="settings-title"
                actions={
                    <Button
                        variant="secondary"
                        disabled={refreshing}
                        loading={refreshing}
                        onClick={() => void handleRefresh()}
                    >
                        {refreshing ? t('settings.refreshing') : t('settings.refresh')}
                    </Button>
                }
            />

            {!isTauriRuntime() && (
                <p className="settings-note" role="note">
                    {t('settings.browserPreviewNote')}
                </p>
            )}

            <div className="settings-page__grid">
                <section aria-label={t('settings.themeTitle')}>
                    <Card as="div" title={t('settings.themeTitle')}>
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
                        <p className="settings-note" style={{ marginTop: 'var(--au-space-3)' }}>
                            {t('settings.themeHint')}
                        </p>
                    </Card>
                </section>

                <section aria-label={t('settings.languageTitle')}>
                    <Card as="div" title={t('settings.languageTitle')}>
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
                                            onChange={() => handleLocale(option)}
                                        />
                                        <span>{LOCALE_LABELS[option]}</span>
                                    </label>
                                ))}
                            </div>
                        </fieldset>
                        <p className="settings-note" style={{ marginTop: 'var(--au-space-3)' }}>
                            {t('settings.languageHint')}
                        </p>
                    </Card>
                </section>

                <section aria-label={t('settings.monitorTitle')}>
                    <Card as="div" title={t('settings.monitorTitle')}>
                        <p className="settings-note">{t('settings.monitorHint')}</p>

                        {monitorError !== null ? (
                            <div className="settings-alert" role="alert">
                                <div className="settings-alert__body">
                                    <p className="settings-alert__title">{t('settings.monitorErrorTitle')}</p>
                                    <p className="settings-alert__message">{monitorError}</p>
                                </div>
                                <Button variant="ghost" size="sm" onClick={() => void loadMonitor()}>
                                    {t('settings.retry')}
                                </Button>
                            </div>
                        ) : monitor === null ? (
                            <p className="settings-note" role="status">
                                {t('settings.monitorLoading')}
                            </p>
                        ) : (
                            <>
                                <dl className="settings-meta">
                                    <div>
                                        <dt>{t('settings.monitorState')}</dt>
                                        <dd>
                                            <StatusPill
                                                variant={monitor.state === 'active' ? 'success' : 'neutral'}
                                                role="status"
                                                label={monitor.state === 'active'
                                                    ? t('settings.monitorActive')
                                                    : t('settings.monitorPaused')}
                                            />
                                        </dd>
                                    </div>
                                    <div>
                                        <dt>{t('settings.monitorWatcher')}</dt>
                                        <dd>
                                            {monitor.watcherEnabled
                                                ? t('settings.monitorOn')
                                                : t('settings.monitorOff')}
                                        </dd>
                                    </div>
                                    {monitor.watcherRunning && (
                                        <div>
                                            <dt>{t('settings.monitorWatchedProjects')}</dt>
                                            <dd>{monitor.watchedProjects}</dd>
                                        </div>
                                    )}
                                    {monitor.lastRecordedAt !== null && (
                                        <div>
                                            <dt>{t('settings.monitorLastRecorded')}</dt>
                                            <dd className="settings-meta__mono">
                                                {monitor.lastRecordedAt}
                                            </dd>
                                        </div>
                                    )}
                                </dl>

                                {monitor.lastError !== null && (
                                    <div className="settings-alert" role="alert">
                                        <div className="settings-alert__body">
                                            <p className="settings-alert__title">{t('settings.monitorWatcherErrorTitle')}</p>
                                            <p className="settings-alert__message">{monitor.lastError}</p>
                                        </div>
                                    </div>
                                )}

                                <div className="settings-actions">
                                    <Button
                                        variant="secondary"
                                        loading={monitorBusy}
                                        disabled={monitorBusy}
                                        onClick={() => void handlePause(monitor.state === 'active')}
                                    >
                                        {monitor.state === 'active'
                                            ? t('settings.monitorPause')
                                            : t('settings.monitorResume')}
                                    </Button>
                                </div>

                                <label className="settings-toggle">
                                    <input
                                        type="checkbox"
                                        checked={monitor.watcherEnabled}
                                        disabled={monitorBusy}
                                        onChange={(event) =>
                                            void handleWatcher(event.target.checked)
                                        }
                                    />
                                    <span>{t('settings.watcherLabel')}</span>
                                </label>
                                <p className="settings-note">{t('settings.watcherHint')}</p>
                                <p className="settings-note">{t('settings.pauseHint')}</p>
                            </>
                        )}
                    </Card>
                </section>

                <section
                    className="settings-card--wide"
                    aria-label={t('settings.integrationsTitle')}
                >
                    <Card as="div" title={t('settings.integrationsTitle')}>
                        <p className="settings-note">{t('settings.integrationsHint')}</p>

                        {integrationError !== null && (
                            <div className="settings-alert" role="alert">
                                <div className="settings-alert__body">
                                    <p className="settings-alert__title">{t('settings.integrationsErrorTitle')}</p>
                                    <p className="settings-alert__message">{integrationError}</p>
                                </div>
                                <Button variant="ghost" size="sm" onClick={() => void loadIntegrations()}>
                                    {t('settings.retry')}
                                </Button>
                            </div>
                        )}

                        {integrations === null ? (
                            integrationError === null && (
                                <p className="settings-note" role="status">
                                    {t('settings.integrationsLoading')}
                                </p>
                            )
                        ) : integrations.length === 0 ? (
                            <p className="settings-note" role="status">
                                {t('settings.integrationsEmpty')}
                            </p>
                        ) : (
                            <ul className="integration-list">
                                {integrations.map((adapter) => (
                                    <li className="integration-card" key={adapter.tool}>
                                        <div className="integration-card__head">
                                            <div>
                                                <h3 className="integration-card__title">
                                                    {adapter.displayName}
                                                </h3>
                                                <div className="integration-card__meta">
                                                    <StatusPill
                                                        variant={adapter.installed ? 'success' : 'neutral'}
                                                        label={adapter.installed
                                                            ? t('settings.integrationsInstalled')
                                                            : t('settings.integrationsNotInstalled')}
                                                    />
                                                    {adapter.version !== null && (
                                                        <span className="integration-card__detail">
                                                            {t('settings.integrationsVersion')}:{' '}
                                                            {adapter.version}
                                                        </span>
                                                    )}
                                                    <span className="integration-card__detail">
                                                        {t('settings.integrationsLastEvent')}:{' '}
                                                        {adapter.lastEventAt === null
                                                            ? t('settings.integrationsNoEvent')
                                                            : formatEventTime(
                                                                  adapter.lastEventAt,
                                                                  locale,
                                                              )}
                                                    </span>
                                                </div>
                                            </div>
                                            <label className="settings-toggle">
                                                <input
                                                    type="checkbox"
                                                    checked={adapter.enabled}
                                                    disabled={integrationBusy === adapter.tool}
                                                    onChange={(event) =>
                                                        void handleIntegrationToggle(
                                                            adapter.tool,
                                                            event.target.checked,
                                                        )
                                                    }
                                                />
                                                <span>
                                                    {adapter.enabled
                                                        ? t('settings.integrationsEnabled')
                                                        : t('settings.integrationsDisabled')}
                                                </span>
                                            </label>
                                        </div>

                                        {adapter.note !== null && (
                                            <p className="settings-note">
                                                <strong>{t('settings.integrationsNote')}:</strong>{' '}
                                                {adapter.note}
                                            </p>
                                        )}
                                        {adapter.lastError !== null && (
                                            <div className="settings-alert" role="alert">
                                                <div className="settings-alert__body">
                                                    <p className="settings-alert__title">{t('settings.integrationsError')}</p>
                                                    <p className="settings-alert__message">{adapter.lastError}</p>
                                                </div>
                                            </div>
                                        )}

                                        <details className="integration-card__details">
                                            <summary>{t('settings.integrationsCapabilities')}</summary>
                                            <ul className="integration-capabilities">
                                                {adapter.capabilities.map((row) => (
                                                    <li key={row.capability}>
                                                        <StatusPill
                                                            variant={
                                                                row.status === 'supported'
                                                                    ? 'success'
                                                                    : row.status === 'partial'
                                                                      ? 'warning'
                                                                      : 'neutral'
                                                            }
                                                            label={t(
                                                                `settings.integrationStatus.${row.status}` as TranslationKey,
                                                            )}
                                                        />
                                                        <span>
                                                            {t(
                                                                `settings.capability.${row.capability}` as TranslationKey,
                                                            )}
                                                        </span>
                                                        {row.mechanism !== null && (
                                                            <span className="integration-card__detail">
                                                                {row.mechanism}
                                                            </span>
                                                        )}
                                                    </li>
                                                ))}
                                            </ul>
                                        </details>

                                        <details className="integration-card__details">
                                            <summary>{t('settings.integrationsSetup')}</summary>
                                            {adapter.setupSteps.length === 0 ? (
                                                <p className="settings-note">
                                                    {t('settings.integrationsNoSetup')}
                                                </p>
                                            ) : (
                                                <ol className="settings-policy">
                                                    {adapter.setupSteps.map((step) => (
                                                        <li key={step}>{step}</li>
                                                    ))}
                                                </ol>
                                            )}
                                        </details>
                                    </li>
                                ))}
                            </ul>
                        )}

                        <h3 className="integration-card__title" style={{ marginTop: 'var(--au-space-4)' }}>
                            {t('settings.integrationsLiveEvents')}
                        </h3>
                        {liveEvents.length === 0 ? (
                            <p className="settings-note">
                                {t('settings.integrationsAwaitingEvents')}
                            </p>
                        ) : (
                            <>
                                <ul className="integration-events">
                                    {liveEvents.map((event, index) => (
                                        <li key={`${event.tool}-${event.at}-${index}`}>
                                            <span className="integration-events__time">
                                                {formatEventTime(event.at, locale)}
                                            </span>{' '}
                                            <strong>{event.tool}</strong> {event.kind}
                                            {event.message !== null && ` — ${event.message}`}
                                        </li>
                                    ))}
                                </ul>
                                <div className="settings-actions">
                                    <Button
                                        variant="ghost"
                                        size="sm"
                                        onClick={() => setLiveEvents([])}
                                    >
                                        {t('settings.integrationsClearEvents')}
                                    </Button>
                                </div>
                            </>
                        )}
                    </Card>
                </section>

                <section aria-label={t('settings.startupTitle')}>
                    <Card as="div" title={t('settings.startupTitle')}>
                        <p className="settings-note">{t('settings.startupHint')}</p>

                        {startupError !== null ? (
                            <div className="settings-alert" role="alert">
                                <div className="settings-alert__body">
                                    <p className="settings-alert__title">{t('settings.startupErrorTitle')}</p>
                                    <p className="settings-alert__message">{startupError}</p>
                                </div>
                                <Button variant="ghost" size="sm" onClick={() => void loadStartup()}>
                                    {t('settings.retry')}
                                </Button>
                            </div>
                        ) : startup === null ? (
                            <p className="settings-note" role="status">
                                {t('settings.startupLoading')}
                            </p>
                        ) : startup.autostartSupported ? (
                            <>
                                <label className="settings-toggle">
                                    <input
                                        type="checkbox"
                                        checked={startup.autostartEnabled}
                                        disabled={startupBusy}
                                        onChange={(event) =>
                                            void handleAutostart(event.target.checked)
                                        }
                                    />
                                    <span>{t('settings.autostartLabel')}</span>
                                </label>
                                {startup.message !== null && (
                                    <p className="settings-note">{startup.message}</p>
                                )}
                            </>
                        ) : (
                            <p className="settings-note">
                                {t('settings.autostartUnsupported')}
                            </p>
                        )}
                    </Card>
                </section>

                <section aria-label={t('settings.appInfoTitle')}>
                    <Card as="div" title={t('settings.appInfoTitle')}>
                        {versionLoading ? (
                            <p className="settings-note" role="status">
                                {t('settings.appInfoLoading')}
                            </p>
                        ) : versionError !== null ? (
                            <div className="settings-alert" role="alert">
                                <div className="settings-alert__body">
                                    <p className="settings-alert__title">{t('settings.appInfoErrorTitle')}</p>
                                    <p className="settings-alert__message">{versionError}</p>
                                </div>
                                <Button variant="ghost" size="sm" onClick={() => void loadVersion()}>
                                    {t('settings.retry')}
                                </Button>
                            </div>
                        ) : versionInfo !== null ? (
                            <dl className="settings-meta">
                                <div>
                                    <dt>{t('settings.productName')}</dt>
                                    <dd>{versionInfo.name}</dd>
                                </div>
                                <div>
                                    <dt>{t('settings.version')}</dt>
                                    <dd className="settings-meta__mono">{versionInfo.version}</dd>
                                </div>
                                <div>
                                    <dt>{t('settings.tauriVersion')}</dt>
                                    <dd className="settings-meta__mono">
                                        {tauriVersion ?? t('settings.tauriUnavailable')}
                                    </dd>
                                </div>
                            </dl>
                        ) : null}
                    </Card>
                </section>

                <section aria-label={t('settings.dataTitle')}>
                    <Card as="div" title={t('settings.dataTitle')}>
                        <p className="settings-note">{t('settings.dataHint')}</p>

                        {storageLoading ? (
                            <p className="settings-note" role="status">
                                {t('settings.dataLoading')}
                            </p>
                        ) : storageError !== null ? (
                            <div className="settings-alert" role="alert">
                                <div className="settings-alert__body">
                                    <p className="settings-alert__title">{t('settings.dataErrorTitle')}</p>
                                    <p className="settings-alert__message">{storageError}</p>
                                </div>
                                <Button variant="ghost" size="sm" onClick={() => void loadStorage()}>
                                    {t('settings.retry')}
                                </Button>
                            </div>
                        ) : storageInfo !== null ? (
                            <>
                                <dl className="settings-meta">
                                    <div>
                                        <dt>{t('settings.dataPath')}</dt>
                                        <dd className="settings-meta__mono" title={storageInfo.dataDir}>
                                            {storageInfo.dataDir}
                                        </dd>
                                    </div>
                                    <div>
                                        <dt>{t('settings.dataState')}</dt>
                                        <dd>
                                            <StatusPill
                                                variant={storageInfo.exists ? 'success' : 'neutral'}
                                                role="status"
                                                label={storageInfo.exists
                                                    ? t('settings.dataPresent')
                                                    : t('settings.dataMissing')}
                                            />
                                        </dd>
                                    </div>
                                </dl>
                                {!storageInfo.exists && (
                                    <p className="settings-note">
                                        {t('settings.dataMissingHint')}
                                    </p>
                                )}
                            </>
                        ) : null}
                    </Card>
                </section>

                <section
                    className="settings-card--wide"
                    aria-label={t('settings.policyTitle')}
                >
                    <Card as="div" title={t('settings.policyTitle')}>
                        <p className="settings-note">{t('settings.policyIntro')}</p>
                        <ul className="settings-policy">
                            <li>{t('settings.policyConfirm')}</li>
                            <li>{t('settings.policyFingerprint')}</li>
                            <li>{t('settings.policyResolutions')}</li>
                        </ul>
                        <p className="settings-note">{t('settings.policyFooter')}</p>
                    </Card>
                </section>
            </div>
        </section>
    );
}
