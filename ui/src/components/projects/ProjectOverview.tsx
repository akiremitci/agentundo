/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProjectOverview.tsx
 * Author: Ahmet Kiremitci
 * Description: Compact registry and recovery overview of the projects screen
 */

import type { ProjectSummary, RecoveryStatusDto } from '../../ipc/types';
import { useI18n, type TranslationKey } from '../../i18n';
import { IconProjects, IconRecovery } from '../icons';
import { Skeleton, Stat } from '../ui';
import { StatusPill, type StatusPillVariant } from '../status';
import { formatRegisteredAt } from '../../pages/projectsModel';

/** Props of {@link ProjectOverview}. */
export interface ProjectOverviewProps {
    /** Registry rows currently shown by the screen. */
    readonly projects: readonly ProjectSummary[];
    /** Readiness of the selected project, or `null` when it was not read. */
    readonly status: RecoveryStatusDto | null;
    /** Whether the registry read is still in flight. */
    readonly loading: boolean;
    /** Whether a project is currently selected. */
    readonly hasSelection: boolean;
}

/** Chooses the pill shown for the selected project's readiness. */
function readinessPill(
    status: RecoveryStatusDto | null,
    loading: boolean,
    hasSelection: boolean,
): { variant: StatusPillVariant; labelKey: TranslationKey } {
    if (loading) {
        return { variant: 'info', labelKey: 'projects.statePending' };
    }
    if (!hasSelection || status === null) {
        return { variant: 'unknown', labelKey: 'projects.stateUnknown' };
    }
    if (status.lockHeld) {
        return { variant: 'warning', labelKey: 'projects.stateLocked' };
    }
    if (status.failed > 0) {
        return { variant: 'danger', labelKey: 'recovery.statusFailed' };
    }
    return { variant: 'success', labelKey: 'projects.stateClear' };
}

/**
 * Registry facts the screen already knows, plus the readiness of the selected
 * project. Every figure comes from props; an unread journal stays `Unknown`
 * instead of being rendered as an empty, healthy journal.
 */
export function ProjectOverview({
    projects,
    status,
    loading,
    hasSelection,
}: ProjectOverviewProps) {
    const { t, locale } = useI18n();
    const pill = readinessPill(status, loading, hasSelection);
    const newest = projects.reduce<ProjectSummary | null>((latest, project) => {
        if (latest === null || project.createdAt > latest.createdAt) {
            return project;
        }
        return latest;
    }, null);

    return (
        <section className="projects-overview" aria-labelledby="projects-overview-title">
            <div className="projects-overview__head">
                <h2 className="recovery-panel__title" id="projects-overview-title">
                    {t('projects.overviewTitle')}
                </h2>
                <StatusPill variant={pill.variant} label={t(pill.labelKey)} />
            </div>
            <div className="projects-overview__stats">
                <Stat
                    label={t('projects.overviewCount')}
                    value={loading ? <Skeleton width={32} /> : projects.length}
                    icon={<IconProjects size={16} />}
                />
                <Stat
                    label={t('projects.overviewNewest')}
                    value={
                        loading ? (
                            <Skeleton width={96} />
                        ) : newest === null ? (
                            t('projects.overviewNone')
                        ) : (
                            formatRegisteredAt(newest.createdAt, locale)
                        )
                    }
                />
                <Stat
                    label={t('projects.overviewReadiness')}
                    value={
                        loading ? (
                            <Skeleton width={56} />
                        ) : status === null ? (
                            t('projects.overviewNoJournal')
                        ) : (
                            `${status.applied}/${status.total}`
                        )
                    }
                    icon={<IconRecovery size={16} />}
                />
            </div>
        </section>
    );
}
