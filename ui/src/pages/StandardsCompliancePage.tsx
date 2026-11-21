/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StandardsCompliancePage.tsx
 * Author: Ahmet Kiremitci
 * Description: Standards compliance screen — scan a project against the default profile
 */

import { useCallback, useEffect, useRef, useState } from 'react';

import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import { ProfileSelector } from '../components/StandardsProfiles';
import type { ProjectSummary, StandardsScanReportDto } from '../ipc/types';

function messageOf(cause: unknown): string {
    return cause instanceof Error ? cause.message : String(cause);
}

/** Standards compliance screen: scan a project against the default profile. */
export function StandardsCompliancePage() {
    const { t } = useI18n();

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [registryError, setRegistryError] = useState<string | null>(null);

    const [selectedProjectId, setSelectedProjectId] = useState<number | null>(null);
    const [selectedProfileId, setSelectedProfileId] = useState<string | null>(null);
    const [report, setReport] = useState<StandardsScanReportDto | null>(null);
    const [scanError, setScanError] = useState<string | null>(null);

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
            // TODO: When backend supports profile-specific scan, pass selectedProfileId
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
    }, [selectedProjectId, selectedProfileId]);

    const handleRefresh = async () => {
        setRefreshing(true);
        try {
            await runScan();
        } finally {
            setRefreshing(false);
        }
    };

    useEffect(() => {
        void loadProjects();
    }, [loadProjects]);

    useEffect(() => {
        if (selectedProjectId !== null) {
            void runScan();
        }
    }, [selectedProjectId, runScan]);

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
                                        setSelectedProjectId(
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
                                onProfileChange={setSelectedProfileId}
                                disabled={scanLoading}
                            />
                        </>
                    )}
                </section>

                {selectedProjectId !== null && (
                    <>
                        <section
                            className="recovery-panel standards-card standards-card--wide"
                            aria-labelledby="standards-summary-title"
                        >
                            <h2 className="recovery-panel__title" id="standards-summary-title">
                                {t('standards.summaryTitle')}
                            </h2>

                            {scanLoading ? (
                                <p className="recovery-empty" role="status">
                                    {t('standards.scanning')}
                                </p>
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
                                report.findings.length === 0 ? (
                                    <p className="recovery-empty standards-empty">
                                        {t('standards.noFindings')}
                                    </p>
                                ) : (
                                    <ul className="standards-findings" role="list">
                                        {report.findings.map((finding, index) => (
                                            <li key={index} className="standards-finding">
                                                <div className="standards-finding__header">
                                                    <span
                                                        className={`standards-badge ${
                                                            finding.severity === 'error'
                                                                ? 'standards-badge--error'
                                                                : 'standards-badge--warning'
                                                        }`}
                                                    >
                                                        {finding.severity === 'error'
                                                            ? t('standards.errors')
                                                            : t('standards.warnings')}
                                                    </span>
                                                    <span className="standards-finding__rule">
                                                        {finding.ruleId}
                                                    </span>
                                                </div>
                                                <p className="standards-finding__path">
                                                    <code>{finding.path}</code>
                                                    {finding.line !== null && (
                                                        <>
                                                            {' '}:{' '}
                                                            <span className="standards-finding__line">
                                                                {t('common.line').replace('{line}', String(finding.line))}
                                                            </span>
                                                        </>
                                                    )}
                                                </p>
                                                <p className="standards-finding__message">
                                                    {finding.message}
                                                </p>
                                            </li>
                                        ))}
                                    </ul>
                                )
                            ) : (
                                <p className="recovery-empty standards-empty">
                                    {t('standards.findingsEmpty')}
                                </p>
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
                )}
            </div>
        </section>
    );
}
