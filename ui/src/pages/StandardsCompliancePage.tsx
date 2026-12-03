/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StandardsCompliancePage.tsx
 * Author: Ahmet Kiremitci
 * Description: Standards compliance screen — scan a project against its assigned standards profile
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';

import { FindingsList } from '../components/standards/FindingsList';
import { ScanStatus, type ScanState } from '../components/standards/ScanStatus';
import { BreakdownChart } from '../components/charts';
import { HealthBar, StatusPill } from '../components/status';
import { Skeleton } from '../components/ui';
import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import {
    NEUTRAL_PROFILE_ID,
    ProfileManager,
    ProfileSelector,
    type ProfileChangeOrigin,
} from '../components/StandardsProfiles';
import type { ProjectSummary, StandardsScanReportDto } from '../ipc/types';

function messageOf(cause: unknown): string {
    return cause instanceof Error ? cause.message : String(cause);
}

/** Standards compliance screen: scan a project against its assigned standards profile. */
export function StandardsCompliancePage() {
    const { t } = useI18n();

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [registryError, setRegistryError] = useState<string | null>(null);

    const [selectedProjectId, setSelectedProjectId] = useState<number | null>(null);
    const [selectedProfileId, setSelectedProfileId] = useState<string | null>(null);
    /** Whether the selector has reported the project's stored assignment. */
    const [profileResolved, setProfileResolved] = useState(false);
    /** Load error of the selector; a failed load must never look like a clean scan. */
    const [profileError, setProfileError] = useState<string | null>(null);
    const [report, setReport] = useState<StandardsScanReportDto | null>(null);
    const [scanError, setScanError] = useState<string | null>(null);
    const [managerOpen, setManagerOpen] = useState(false);
    /** Bumped after profile changes so the selector reloads its list. */
    const [selectorRefreshToken, setSelectorRefreshToken] = useState(0);

    const [scanLoading, setScanLoading] = useState(false);
    const [refreshing, setRefreshing] = useState(false);

    /** Monotonic token of the newest scan request. */
    const scanRequestRef = useRef(0);

    const loadProjects = useCallback(async () => {
        try {
            const list = await ipc.listProjects();
            setProjects(list);
            setRegistryError(null);
            if (list.length > 0 && selectedProjectId === null) {
                const first = list[0];
                if (first) {
                    setSelectedProjectId(first.id);
                }
            }
        } catch (cause) {
            setRegistryError(messageOf(cause));
        }
    }, [selectedProjectId]);

    const runScan = useCallback(async () => {
        if (selectedProjectId === null) {
            return;
        }
        const request = scanRequestRef.current + 1;
        scanRequestRef.current = request;
        setScanLoading(true);
        setScanError(null);
        try {
            const result = await ipc.standardsScan(selectedProjectId);
            if (scanRequestRef.current !== request) {
                return;
            }
            setReport(result);
        } catch (cause) {
            if (scanRequestRef.current !== request) {
                return;
            }
            // A failed scan must not keep a previous report on screen.
            setReport(null);
            setScanError(messageOf(cause));
        } finally {
            if (scanRequestRef.current === request) {
                setScanLoading(false);
            }
        }
    }, [selectedProjectId]);

    /**
     * Tracks the assignment reported by the selector. `null` (unassigned) and the
     * explicitly neutral profile both mean the project has no standards rules
     * configured, which must never look like a clean scan.
     */
    const handleProfileChange = useCallback(
        (profileId: string | null, origin: ProfileChangeOrigin) => {
            setSelectedProfileId(profileId);
            setProfileResolved(true);
            // Only a user selection needs a new scan; the initial report must not
            // double the automatic scan that already runs per project load.
            if (origin === 'user') {
                void runScan();
            }
        },
        [runScan],
    );

    /** A selector load failure replaces any result with an explicit error state. */
    const handleProfileError = useCallback((message: string | null) => {
        setProfileError(message);
        // A successful load always makes the assignment known, even when the
        // reported value itself did not change after a retry.
        setProfileResolved(message === null);
    }, []);

    const handleProjectChange = (projectId: number | null) => {
        setSelectedProjectId(projectId);
        // The assignment belongs to the previous project until the selector reloads.
        setSelectedProfileId(null);
        setProfileResolved(false);
        setProfileError(null);
        setReport(null);
    };

    const handleRefresh = async () => {
        setRefreshing(true);
        try {
            await runScan();
        } finally {
            setRefreshing(false);
        }
    };

    /** Reloads the selector list and re-runs the scan after a profile changed. */
    const handleProfilesChanged = () => {
        setSelectorRefreshToken((token) => token + 1);
        void handleRefresh();
    };

    useEffect(() => {
        void loadProjects();
    }, [loadProjects]);

    useEffect(() => {
        if (selectedProjectId !== null) {
            void runScan();
        }
    }, [selectedProjectId, runScan]);

    const notConfigured =
        profileResolved && (selectedProfileId === null || selectedProfileId === NEUTRAL_PROFILE_ID);
    /** Whether a report may be presented as a successful scan. */
    const resultsAllowed = profileResolved && !notConfigured;
    /** A loaded report without rules means the project has no active checks. */
    const reportHasNoActiveRules = report !== null && report.rules.length === 0;

    /**
     * One honest state for the whole screen. Assignment and scan failures are
     * reported before a report can be read as a clean result.
     */
    const scanState: ScanState =
        selectedProjectId === null
            ? 'pending'
            : profileError !== null
              ? 'unavailable'
              : !profileResolved
                ? 'pending'
                : notConfigured
                  ? 'notConfigured'
                  : scanLoading
                    ? 'scanning'
                    : scanError !== null
                      ? 'failed'
                      : report === null
                        ? 'pending'
                        : reportHasNoActiveRules
                          ? 'notConfigured'
                          : report.findings.length > 0
                            ? 'findings'
                            : 'clean';
    /** Coverage measures what the scan inspected, never how compliant the code is. */
    const coverage =
        report !== null && report.scannedFiles + report.skippedFiles > 0
            ? report.scannedFiles / (report.scannedFiles + report.skippedFiles)
            : null;

    return (
        <section className="standards" aria-labelledby="standards-title">
            <div className="standards__header">
                <div className="standards__identity">
                    <span className="section__eyebrow">{t('standards.eyebrow')}</span>
                    <h1 className="section__title" id="standards-title">
                        {t('sections.standards.title')}
                    </h1>
                </div>
                <div className="standards__actions">
                    {selectedProjectId !== null && (
                        <button
                            type="button"
                            className="recovery-button"
                            disabled={refreshing || scanLoading}
                            aria-busy={refreshing || scanLoading}
                            onClick={() => void handleRefresh()}
                        >
                            {refreshing || scanLoading
                                ? t('standards.refreshing')
                                : t('standards.refresh')}
                        </button>
                    )}
                </div>
            </div>
            <p className="section__description">{t('sections.standards.description')}</p>
            <Link
                className="review-button review-button--ghost"
                to="/improvement"
                state={
                    selectedProjectId !== null
                        ? {
                              projectId: selectedProjectId,
                              mode: 'direct',
                              scope: { kind: 'project', value: '' },
                          }
                        : undefined
                }
            >
                {t('improvement.openLink')}
            </Link>

            {!isTauriRuntime() && (
                <p className="recovery-note" role="note">
                    {t('standards.browserPreviewNote')}
                </p>
            )}

            <div className="standards__grid">
                <section
                    className="recovery-panel standards-card"
                    aria-labelledby="standards-project-title"
                >
                    <h2 className="recovery-panel__title" id="standards-project-title">
                        {t('standards.projectTitle')}
                    </h2>
                    <p className="recovery-panel__hint">{t('standards.projectHint')}</p>

                    {registryError !== null ? (
                        <div className="recovery-alert" role="alert">
                            <div>
                                <strong>{t('projects.errorTitle')}</strong>
                                <p>{registryError}</p>
                            </div>
                            <button
                                type="button"
                                className="recovery-button recovery-button--ghost"
                                onClick={() => void loadProjects()}
                            >
                                {t('settings.retry')}
                            </button>
                        </div>
                    ) : projects.length === 0 ? (
                        <p className="recovery-empty" role="status">
                            {t('projects.noProjects')}
                        </p>
                    ) : (
                        <>
                            <label className="recovery-field">
                                <span>{t('standards.projectTitle')}</span>
                                <select
                                    value={selectedProjectId ?? ''}
                                    onChange={(event) =>
                                        handleProjectChange(
                                            event.target.value ? Number(event.target.value) : null,
                                        )
                                    }
                                    disabled={scanLoading}
                                >
                                    {projects.map((project) => (
                                        <option key={project.id} value={project.id}>
                                            {project.name}
                                        </option>
                                    ))}
                                </select>
                            </label>
                            <ProfileSelector
                                projectId={selectedProjectId!}
                                onProfileChange={handleProfileChange}
                                onProfileError={handleProfileError}
                                refreshToken={selectorRefreshToken}
                                disabled={scanLoading}
                            />
                            <button
                                type="button"
                                className="recovery-button recovery-button--secondary"
                                onClick={() => setManagerOpen(true)}
                            >
                                {t('standards.manager.openButton')}
                            </button>
                            <ProfileManager
                                projectId={selectedProjectId!}
                                isOpen={managerOpen}
                                onClose={() => setManagerOpen(false)}
                                onRefresh={handleProfilesChanged}
                            />
                        </>
                    )}
                </section>

                {selectedProjectId !== null &&
                    (profileError !== null ? (
                        <section
                            className="recovery-panel standards-card standards-card--wide"
                            aria-labelledby="standards-profile-error-title"
                        >
                            <div className="recovery-panel__header">
                                <h2
                                    className="recovery-panel__title"
                                    id="standards-profile-error-title"
                                >
                                    {t('standards.summaryTitle')}
                                </h2>
                                <ScanStatus state={scanState} />
                            </div>
                            <div className="recovery-alert" role="alert">
                                <div>
                                    <strong>{t('standards.selector.errorTitle')}</strong>
                                    <p>{profileError}</p>
                                </div>
                            </div>
                        </section>
                    ) : resultsAllowed ? (
                        <>
                            <section
                                className="recovery-panel standards-card standards-card--wide"
                                aria-labelledby="standards-summary-title"
                            >
                                <div className="recovery-panel__header">
                                    <h2 className="recovery-panel__title" id="standards-summary-title">
                                        {t('standards.summaryTitle')}
                                    </h2>
                                    <ScanStatus state={scanState} />
                                </div>

                                {scanLoading ? (
                                    <div className="standards-summary-skeleton" role="status">
                                        <Skeleton variant="text" lines={3} />
                                        <p className="recovery-empty">{t('standards.scanning')}</p>
                                    </div>
                                ) : scanError !== null ? (
                                    <div className="recovery-alert" role="alert">
                                        <div>
                                            <strong>{t('standards.scanErrorTitle')}</strong>
                                            <p>{scanError}</p>
                                        </div>
                                        <button
                                            type="button"
                                            className="recovery-button recovery-button--ghost"
                                            onClick={() => void runScan()}
                                        >
                                            {t('settings.retry')}
                                        </button>
                                    </div>
                                ) : report !== null ? (
                                    <>
                                        <dl className="recovery-meta standards-summary">
                                            <div>
                                                <dt>{t('standards.scannedFiles')}</dt>
                                                <dd className="recovery-mono">
                                                    {report.scannedFiles}
                                                </dd>
                                            </div>
                                            <div>
                                                <dt>{t('standards.skippedFiles')}</dt>
                                                <dd className="recovery-mono">
                                                    {report.skippedFiles}
                                                </dd>
                                            </div>
                                            <div>
                                                <dt>{t('standards.errors')}</dt>
                                                <dd className="recovery-mono standards-badge--error">
                                                    {report.counts.errors}
                                                </dd>
                                            </div>
                                            <div>
                                                <dt>{t('standards.warnings')}</dt>
                                                <dd className="recovery-mono standards-badge--warning">
                                                    {report.counts.warnings}
                                                </dd>
                                            </div>
                                        </dl>
                                        <div className="standards-coverage">
                                            <HealthBar value={coverage} label={t('standards.coverageTitle')} />
                                            <p className="recovery-panel__hint">
                                                {t('standards.coverageHint')}
                                            </p>
                                        </div>
                                        {report.truncated && (
                                            <p className="recovery-panel__hint">
                                                {t('standards.truncated')}
                                            </p>
                                        )}
                                    </>
                                ) : null}
                            </section>

                            <section
                                className="recovery-panel standards-card standards-card--wide"
                                aria-labelledby="standards-findings-title"
                            >
                                <h2 className="recovery-panel__title" id="standards-findings-title">
                                    {t('standards.findingsTitle')}
                                </h2>

                                {scanLoading ? (
                                    <p className="recovery-empty" role="status">
                                        {t('standards.scanning')}
                                    </p>
                                ) : scanError !== null ? (
                                    <p className="recovery-panel__hint">
                                        {t('standards.scanErrorTitle')}
                                    </p>
                                ) : report !== null ? (
                                    reportHasNoActiveRules ? (
                                        <p className="recovery-note" role="note">
                                            {t('standards.notConfiguredNotice')}
                                        </p>
                                    ) : report.findings.length === 0 ? (
                                        <p className="recovery-empty standards-empty">
                                            {t('standards.noFindings')}
                                        </p>
                                    ) : (
                                        <FindingsList findings={report.findings} rules={report.rules} />
                                    )
                                ) : (
                                    <div className="standards-findings-unavailable">
                                        <StatusPill
                                            variant="unknown"
                                            label={t('standards.stateNoScan')}
                                        />
                                        <p className="recovery-panel__hint">
                                            {t('standards.scanNotRun')}
                                        </p>
                                    </div>
                                )}
                            </section>

                            <section
                                className="recovery-panel standards-card standards-card--wide"
                                aria-labelledby="standards-breakdown-title"
                            >
                                <h2 className="recovery-panel__title" id="standards-breakdown-title">
                                    {t('standards.breakdownTitle')}
                                </h2>
                                <p className="recovery-panel__hint">{t('standards.breakdownHint')}</p>
                                {report !== null && !scanLoading && scanError === null ? (
                                    <BreakdownChart
                                        slices={[
                                            {
                                                id: 'errors',
                                                label: t('standards.errors'),
                                                value: report.counts.errors,
                                            },
                                            {
                                                id: 'warnings',
                                                label: t('standards.warnings'),
                                                value: report.counts.warnings,
                                            },
                                        ]}
                                        height={200}
                                    />
                                ) : (
                                    <div className="standards-findings-unavailable">
                                        <StatusPill variant="unknown" label={t('status.unknown')} />
                                        <p className="recovery-panel__hint">
                                            {t('standards.scanNotRun')}
                                        </p>
                                    </div>
                                )}
                            </section>

                            <section
                                className="recovery-panel standards-card standards-card--wide"
                                aria-labelledby="standards-rules-title"
                            >
                                <h2 className="recovery-panel__title" id="standards-rules-title">
                                    {t('standards.ruleCatalogTitle')}
                                </h2>
                                <p className="recovery-panel__hint">{t('standards.ruleCatalogHint')}</p>
                                {report !== null && (
                                    <ul className="standards-rules" role="list">
                                        {report.rules.map((rule) => (
                                            <li key={rule.id} className="standards-rule">
                                                <div className="standards-rule__header">
                                                    <span
                                                        className={`standards-badge ${
                                                            rule.severity === 'error'
                                                                ? 'standards-badge--error'
                                                                : 'standards-badge--warning'
                                                        }`}
                                                    >
                                                        {rule.severity === 'error'
                                                            ? t('standards.errors')
                                                            : t('standards.warnings')}
                                                    </span>
                                                    <span className="standards-rule__id">{rule.id}</span>
                                                    <span className="standards-rule__title">
                                                        {rule.title}
                                                    </span>
                                                </div>
                                                <p className="standards-rule__description">
                                                    {rule.description}
                                                </p>
                                            </li>
                                        ))}
                                    </ul>
                                )}
                                <details className="standards-unchecked">
                                    <summary>{t('standards.rulesNotChecked')}</summary>
                                </details>
                            </section>
                        </>
                    ) : notConfigured ? (
                        <section
                            className="recovery-panel standards-card standards-card--wide"
                            aria-labelledby="standards-not-configured-title"
                        >
                            <div className="recovery-panel__header">
                                <h2
                                    className="recovery-panel__title"
                                    id="standards-not-configured-title"
                                >
                                    {t('standards.summaryTitle')}
                                </h2>
                                <ScanStatus state={scanState} />
                            </div>
                            <p className="recovery-note" role="note">
                                {t('standards.notConfiguredNotice')}
                            </p>
                        </section>
                    ) : (
                        <section
                            className="recovery-panel standards-card standards-card--wide"
                            aria-labelledby="standards-profile-pending-title"
                        >
                            <div className="recovery-panel__header">
                                <h2
                                    className="recovery-panel__title"
                                    id="standards-profile-pending-title"
                                >
                                    {t('standards.summaryTitle')}
                                </h2>
                                <ScanStatus state={scanState} />
                            </div>
                            <p className="recovery-empty" role="status">
                                {t('standards.selector.loading')}
                            </p>
                        </section>
                    ))}
            </div>
        </section>
    );
}
