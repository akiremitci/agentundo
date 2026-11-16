/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ProjectsPage.tsx
 * Author: Ahmet Kiremitci
 * Description: Project registry screen: list, register and safe removal
 */

import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';

import { useI18n } from '../i18n';
import { ipc, isTauriRuntime } from '../ipc/client';
import type { ProjectSummary } from '../ipc/types';
import { formatRegisteredAt, projectRootProblem } from './projectsModel';

/** Field-level validation key of the project folder input. */
type RootErrorKey = 'projects.rootRequired' | 'projects.rootNotAbsolute';

function messageOf(cause: unknown): string {
    if (cause instanceof Error) {
        return cause.message;
    }
    return String(cause);
}

/** Projects registry screen. */
export function ProjectsPage() {
    const { t, locale } = useI18n();

    const [projects, setProjects] = useState<readonly ProjectSummary[]>([]);
    const [loading, setLoading] = useState(true);
    const [loadError, setLoadError] = useState<string | null>(null);

    const [root, setRoot] = useState('');
    const [name, setName] = useState('');
    const [rootError, setRootError] = useState<RootErrorKey | null>(null);
    const [registering, setRegistering] = useState(false);
    const [formError, setFormError] = useState<string | null>(null);
    const [notice, setNotice] = useState<string | null>(null);

    const [removing, setRemoving] = useState<ProjectSummary | null>(null);
    const [removePending, setRemovePending] = useState(false);
    const [removeError, setRemoveError] = useState<string | null>(null);
    const [requestError, setRequestError] = useState<string | null>(null);

    /**
     * Identifiers the user removed in this session.
     *
     * The backend reactivates a removed root under its original identifier, so a
     * registration that returns one of these ids is a restoration rather than a
     * new entry. Nothing extra is read from the backend for this hint.
     */
    const [removedIds, setRemovedIds] = useState<readonly number[]>([]);

    const dialogRef = useRef<HTMLDivElement>(null);
    const cancelButtonRef = useRef<HTMLButtonElement>(null);

    const loadProjects = useCallback(async () => {
        setLoading(true);
        setLoadError(null);
        try {
            setProjects(await ipc.listProjects());
        } catch (cause) {
            setLoadError(messageOf(cause));
        } finally {
            setLoading(false);
        }
    }, []);

    useEffect(() => {
        void loadProjects();
    }, [loadProjects]);

    // The confirmation dialog is modal: it takes focus when it opens and moves
    // it back to the trigger when it closes, so the keyboard cannot end up
    // behind an open dialog.
    useEffect(() => {
        if (removing === null) {
            return;
        }
        const previousFocus = document.activeElement;
        cancelButtonRef.current?.focus();

        const handleKeyDown = (event: KeyboardEvent) => {
            if (event.key === 'Escape') {
                event.preventDefault();
                setRemoving(null);
                return;
            }
            if (event.key !== 'Tab') {
                return;
            }
            const focusable = dialogRef.current?.querySelectorAll<HTMLElement>(
                'button:not(:disabled)',
            );
            if (!focusable || focusable.length === 0) {
                return;
            }
            const first = focusable[0];
            const last = focusable[focusable.length - 1];
            if (!first || !last) {
                return;
            }
            if (event.shiftKey && document.activeElement === first) {
                event.preventDefault();
                last.focus();
            } else if (!event.shiftKey && document.activeElement === last) {
                event.preventDefault();
                first.focus();
            }
        };

        document.addEventListener('keydown', handleKeyDown);
        return () => {
            document.removeEventListener('keydown', handleKeyDown);
            if (previousFocus instanceof HTMLElement) {
                previousFocus.focus();
            }
        };
    }, [removing]);

    const handleRegister = async (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        const problem = projectRootProblem(root);
        if (problem !== null) {
            setRootError(problem === 'empty' ? 'projects.rootRequired' : 'projects.rootNotAbsolute');
            return;
        }

        setRootError(null);
        setFormError(null);
        setNotice(null);
        setRequestError(null);
        setRegistering(true);
        try {
            const trimmedName = name.trim();
            const registered = await ipc.registerProject(
                root.trim(),
                trimmedName === '' ? undefined : trimmedName,
            );
            setRoot('');
            setName('');
            setNotice(
                removedIds.includes(registered.id)
                    ? t('projects.noticeRestored')
                    : t('projects.noticeRegistered'),
            );
            await loadProjects();
        } catch (cause) {
            setFormError(messageOf(cause));
        } finally {
            setRegistering(false);
        }
    };

    const handleRemove = async () => {
        if (removing === null) {
            return;
        }
        setRemovePending(true);
        setRemoveError(null);
        try {
            const result = await ipc.removeProject(removing.id);
            if (result.removed) {
                setRemovedIds((current) =>
                    current.includes(result.id) ? current : [...current, result.id],
                );
                setNotice(t('projects.noticeRemoved'));
            } else {
                // The project was already gone from the registry; nothing
                // changed, and saying so is more honest than a silent refresh.
                setNotice(t('projects.noticeAlreadyRemoved'));
            }
            setRemoving(null);
            await loadProjects();
        } catch (cause) {
            setRemoveError(messageOf(cause));
        } finally {
            setRemovePending(false);
        }
    };

    const bannerError = requestError ?? loadError;

    return (
        <section className="section projects" aria-labelledby="projects-title">
            <span className="section__eyebrow">{t('projects.eyebrow')}</span>
            <h1 className="section__title" id="projects-title">
                {t('sections.projects.title')}
            </h1>
            <p className="section__description">{t('sections.projects.description')}</p>

            {!isTauriRuntime() && (
                <p className="recovery-note" role="note">
                    {t('projects.browserPreviewNote')}
                </p>
            )}

            {bannerError !== null && (
                <div className="recovery-alert" role="alert">
                    <div>
                        <strong>{t('projects.errorTitle')}</strong>
                        <p>{bannerError}</p>
                    </div>
                    <button
                        type="button"
                        className="recovery-button recovery-button--ghost"
                        onClick={() => {
                            setLoadError(null);
                            setRequestError(null);
                        }}
                    >
                        {t('projects.dismissError')}
                    </button>
                </div>
            )}

            {notice !== null && (
                <p className="recovery-notice" role="status">
                    {notice}
                </p>
            )}

            <form
                className="recovery-controls"
                onSubmit={(event) => void handleRegister(event)}
                aria-labelledby="projects-register-title"
                noValidate
            >
                <h2 className="recovery-panel__title" id="projects-register-title">
                    {t('projects.registerTitle')}
                </h2>
                <p className="recovery-panel__hint">{t('projects.registerHint')}</p>

                <div className="recovery-controls__grid">
                    <label className="recovery-field">
                        <span>{t('projects.rootLabel')}</span>
                        <input
                            type="text"
                            value={root}
                            placeholder={t('projects.rootPlaceholder')}
                            aria-invalid={rootError !== null}
                            aria-describedby={rootError !== null ? 'projects-root-error' : undefined}
                            onChange={(event) => {
                                setRoot(event.target.value);
                                setRootError(null);
                                setFormError(null);
                            }}
                        />
                    </label>

                    <label className="recovery-field">
                        <span>{t('projects.nameLabel')}</span>
                        <input
                            type="text"
                            value={name}
                            placeholder={t('projects.namePlaceholder')}
                            onChange={(event) => setName(event.target.value)}
                        />
                    </label>
                </div>

                {rootError !== null && (
                    <p className="recovery-field__error" id="projects-root-error" role="alert">
                        {t(rootError)}
                    </p>
                )}

                {formError !== null && (
                    <p className="recovery-field__error" role="alert">
                        {formError}
                    </p>
                )}

                <div className="recovery-actions">
                    <button
                        type="submit"
                        className="recovery-button recovery-button--primary"
                        disabled={registering}
                        aria-busy={registering}
                    >
                        {registering ? t('projects.registering') : t('projects.register')}
                    </button>
                    <button
                        type="button"
                        className="recovery-button"
                        disabled={loading}
                        onClick={() => void loadProjects()}
                    >
                        {t('projects.refresh')}
                    </button>
                </div>
            </form>

            <section className="recovery-panel" aria-labelledby="projects-list-title">
                <div className="recovery-panel__header">
                    <h2 className="recovery-panel__title" id="projects-list-title">
                        {t('projects.listTitle')}
                    </h2>
                    {projects.length > 0 && (
                        <span className="recovery-badge">
                            {projects.length} {t('projects.listCount')}
                        </span>
                    )}
                </div>

                {loading ? (
                    <p className="recovery-empty" role="status">
                        {t('projects.loading')}
                    </p>
                ) : loadError !== null && projects.length === 0 ? (
                    // A failed read must not masquerade as an empty registry.
                    <p className="recovery-empty">{t('projects.loadFailedHint')}</p>
                ) : projects.length === 0 ? (
                    <div className="recovery-empty-card">
                        <p>{t('projects.emptyTitle')}</p>
                        <p className="recovery-panel__hint">{t('projects.emptyHint')}</p>
                    </div>
                ) : (
                    <ul className="projects-list">
                        {projects.map((project) => (
                            <li key={project.id} className="projects-list__item">
                                <div className="projects-list__identity">
                                    <span className="projects-list__name">{project.name}</span>
                                    <span
                                        className="projects-list__root recovery-mono"
                                        title={project.root}
                                    >
                                        {project.root}
                                    </span>
                                </div>
                                <div className="projects-list__meta">
                                    <span className="recovery-badge">
                                        {t('projects.registeredAt')}:{' '}
                                        {formatRegisteredAt(project.createdAt, locale)}
                                    </span>
                                    <button
                                        type="button"
                                        className="recovery-button recovery-button--ghost"
                                        onClick={() => {
                                            setRemoveError(null);
                                            setRemoving(project);
                                        }}
                                        aria-label={`${t('projects.remove')}: ${project.name}`}
                                    >
                                        {t('projects.remove')}
                                    </button>
                                </div>
                            </li>
                        ))}
                    </ul>
                )}
            </section>

            {removing !== null && (
                <div className="projects-dialog-backdrop">
                    <div
                        className="projects-dialog"
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="projects-dialog-title"
                        aria-describedby="projects-dialog-description"
                        ref={dialogRef}
                    >
                        <h2 className="recovery-panel__title" id="projects-dialog-title">
                            {t('projects.removeDialogTitle')}
                        </h2>
                        <div id="projects-dialog-description">
                            <p className="projects-dialog__lead">
                                {t('projects.removeDialogLead')}
                            </p>
                            <p className="recovery-panel__hint">
                                {t('projects.removeDialogDetail')}
                            </p>
                            <p className="recovery-mono projects-dialog__root">
                                {removing.root}
                            </p>
                        </div>

                        {removeError !== null && (
                            <p className="recovery-field__error" role="alert">
                                {removeError}
                            </p>
                        )}

                        <div className="recovery-actions projects-dialog__actions">
                            <button
                                type="button"
                                className="recovery-button recovery-button--primary"
                                disabled={removePending}
                                aria-busy={removePending}
                                onClick={() => void handleRemove()}
                            >
                                {removePending
                                    ? t('projects.removing')
                                    : t('projects.removeConfirm')}
                            </button>
                            <button
                                type="button"
                                className="recovery-button"
                                ref={cancelButtonRef}
                                disabled={removePending}
                                onClick={() => setRemoving(null)}
                            >
                                {t('projects.removeCancel')}
                            </button>
                        </div>
                    </div>
                </div>
            )}
        </section>
    );
}
