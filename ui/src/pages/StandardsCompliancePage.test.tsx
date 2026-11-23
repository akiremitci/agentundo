/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StandardsCompliancePage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the standards compliance screen against a mocked IPC layer
 */

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { NEUTRAL_PROFILE_ID } from '../components/StandardsProfiles/ProfileSelector';
import { I18nProvider } from '../i18n';
import type {
    ListProfilesResponseDto,
    ProjectSummary,
    StandardsProfileDto,
    StandardsScanReportDto,
} from '../ipc/types';
import { StandardsCompliancePage } from './StandardsCompliancePage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        standardsScan: vi.fn(),
        listProfiles: vi.fn(),
        setProjectProfile: vi.fn(),
        createProfile: vi.fn(),
        updateProfile: vi.fn(),
        deleteProfile: vi.fn(),
    },
}));

vi.mock('../ipc/client', () => ({
    ipc: ipcMock,
    isTauriRuntime: () => true,
}));

const PROJECT: ProjectSummary = {
    id: 1,
    name: 'demo',
    root: '/work/demo',
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
};

const OTHER_PROJECT: ProjectSummary = {
    id: 2,
    name: 'other',
    root: '/work/other',
    createdAt: '2026-02-01T00:00:00.000Z',
    updatedAt: '2026-02-01T00:00:00.000Z',
};

const DEFAULT_PROFILE: StandardsProfileDto = {
    id: 'agentundo-default',
    name: 'AgentUndo Default',
    description: 'Default AgentUndo standards.',
    version: 1,
    baseProfile: null,
    isBuiltin: true,
    createdAt: 0,
    updatedAt: 0,
    rules: [],
};

const NEUTRAL_PROFILE: StandardsProfileDto = {
    id: NEUTRAL_PROFILE_ID,
    name: 'Neutral',
    description: 'No rules.',
    version: 1,
    baseProfile: null,
    isBuiltin: true,
    createdAt: 0,
    updatedAt: 0,
    rules: [],
};

const RULE = {
    id: 'AU-HDR-001',
    title: 'File header',
    description: 'Every source file starts with the project header.',
    severity: 'error' as const,
};

/** A report for a configured project without deviations. */
const CLEAN_REPORT: StandardsScanReportDto = {
    projectId: PROJECT.id,
    root: PROJECT.root,
    scannedFiles: 4,
    skippedFiles: 0,
    findings: [],
    rules: [RULE],
    counts: { errors: 0, warnings: 0 },
    truncated: false,
};

/** A report without any active rule: the project has no checks. */
const NO_RULES_REPORT: StandardsScanReportDto = {
    ...CLEAN_REPORT,
    rules: [],
};

const FINDINGS_REPORT: StandardsScanReportDto = {
    ...CLEAN_REPORT,
    findings: [
        {
            ruleId: 'AU-HDR-001',
            severity: 'error',
            path: 'src/main.rs',
            line: 3,
            message: 'The file does not start with the project header.',
        },
    ],
    counts: { errors: 1, warnings: 0 },
};

const NOT_CONFIGURED =
    'Standards checks are not configured for this project. Select a profile to run them.';

function profileResponse(selectedProfileId: string | null): ListProfilesResponseDto {
    return {
        profiles: [DEFAULT_PROFILE, NEUTRAL_PROFILE],
        selectedProfileId,
    };
}

/** A promise whose settlement the test controls. */
function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((settle, fail) => {
        resolve = settle;
        reject = fail;
    });
    return { promise, resolve, reject };
}

function renderPage() {
    return render(
        <I18nProvider initialLocale="en">
            <StandardsCompliancePage />
        </I18nProvider>,
    );
}

beforeEach(() => {
    ipcMock.listProjects.mockResolvedValue([PROJECT]);
    ipcMock.standardsScan.mockResolvedValue(CLEAN_REPORT);
    ipcMock.listProfiles.mockResolvedValue(profileResponse('agentundo-default'));
    ipcMock.setProjectProfile.mockResolvedValue({ projectId: PROJECT.id, profileId: null });
});

describe('StandardsCompliancePage', () => {
    it('opens the profile manager from the project panel', async () => {
        const user = userEvent.setup();
        renderPage();

        const button = await screen.findByRole('button', { name: 'Manage profiles' });

        await user.click(button);

        const dialog = await screen.findByRole('dialog');
        expect(
            within(dialog).getByRole('heading', { name: 'Manage Standards Profiles' }),
        ).toBeInTheDocument();
    });

    it('shows a not-configured notice instead of a clean scan for an unassigned project', async () => {
        ipcMock.listProfiles.mockResolvedValue(profileResponse(null));

        renderPage();

        expect(await screen.findByText(NOT_CONFIGURED)).toBeInTheDocument();
        expect(screen.queryByText('No deviations found.')).not.toBeInTheDocument();
    });

    it('shows the not-configured notice for an explicitly neutral profile', async () => {
        ipcMock.listProfiles.mockResolvedValue(profileResponse(NEUTRAL_PROFILE_ID));

        renderPage();

        expect(await screen.findByText(NOT_CONFIGURED)).toBeInTheDocument();
        expect(screen.queryByText('No deviations found.')).not.toBeInTheDocument();
    });

    it('treats an explicitly assigned profile as configured and scans once per project load', async () => {
        const user = userEvent.setup();
        ipcMock.listProjects.mockResolvedValue([PROJECT, OTHER_PROJECT]);
        ipcMock.listProfiles.mockImplementation((projectId: number) =>
            Promise.resolve(profileResponse(projectId === PROJECT.id ? null : 'agentundo-default')),
        );
        ipcMock.standardsScan.mockImplementation((projectId: number) =>
            Promise.resolve(projectId === PROJECT.id ? NO_RULES_REPORT : CLEAN_REPORT),
        );

        renderPage();

        expect(await screen.findByText(NOT_CONFIGURED)).toBeInTheDocument();
        // The initial assignment report must not trigger a second scan.
        await waitFor(() => expect(ipcMock.standardsScan).toHaveBeenCalledTimes(1));

        await user.selectOptions(
            screen.getByRole('combobox', { name: 'Project' }),
            String(OTHER_PROJECT.id),
        );

        expect(await screen.findByText('No deviations found.')).toBeInTheDocument();
        expect(screen.queryByText(NOT_CONFIGURED)).not.toBeInTheDocument();
        await waitFor(() => expect(ipcMock.standardsScan).toHaveBeenCalledTimes(2));
    });

    it('resets the previous project report while the new assignment loads', async () => {
        const user = userEvent.setup();
        const otherProfiles = deferred<ListProfilesResponseDto>();
        ipcMock.listProjects.mockResolvedValue([PROJECT, OTHER_PROJECT]);
        ipcMock.listProfiles.mockImplementation((projectId: number) =>
            projectId === PROJECT.id
                ? Promise.resolve(profileResponse(null))
                : otherProfiles.promise,
        );
        ipcMock.standardsScan.mockImplementation((projectId: number) =>
            Promise.resolve(projectId === PROJECT.id ? NO_RULES_REPORT : CLEAN_REPORT),
        );

        renderPage();

        expect(await screen.findByText(NOT_CONFIGURED)).toBeInTheDocument();

        await user.selectOptions(
            screen.getByRole('combobox', { name: 'Project' }),
            String(OTHER_PROJECT.id),
        );

        // The notice belongs to the previous project and must not linger, and the
        // unresolved assignment must not read as a clean scan.
        await waitFor(() => expect(screen.queryByText(NOT_CONFIGURED)).not.toBeInTheDocument());
        expect(screen.queryByText('No deviations found.')).not.toBeInTheDocument();

        await act(async () => {
            otherProfiles.resolve(profileResponse('agentundo-default'));
            await otherProfiles.promise;
        });

        expect(await screen.findByText('No deviations found.')).toBeInTheDocument();
    });

    it('lists deviations for a configured project', async () => {
        ipcMock.standardsScan.mockResolvedValue(FINDINGS_REPORT);

        renderPage();

        expect(await screen.findByText('src/main.rs')).toBeInTheDocument();
        expect(
            screen.getByText('The file does not start with the project header.'),
        ).toBeInTheDocument();
        // The rule id appears both in the finding and in the rule catalog list.
        expect(screen.getAllByText('AU-HDR-001').length).toBeGreaterThan(0);
        expect(screen.queryByText(NOT_CONFIGURED)).not.toBeInTheDocument();
        expect(screen.queryByText('No deviations found.')).not.toBeInTheDocument();
    });

    it('restores the normal results area after switching to a real profile', async () => {
        const user = userEvent.setup();
        ipcMock.listProfiles.mockResolvedValue(profileResponse(null));
        ipcMock.standardsScan
            .mockResolvedValueOnce(NO_RULES_REPORT)
            .mockResolvedValue(CLEAN_REPORT);

        renderPage();

        await screen.findByText(NOT_CONFIGURED);

        await user.selectOptions(
            screen.getByRole('combobox', { name: 'Standards Profile' }),
            'agentundo-default',
        );

        expect(await screen.findByText('No deviations found.')).toBeInTheDocument();
        expect(screen.queryByText(NOT_CONFIGURED)).not.toBeInTheDocument();
        expect(ipcMock.setProjectProfile).toHaveBeenCalledWith({
            projectId: PROJECT.id,
            profileId: 'agentundo-default',
        });
        // A user selection re-scans with the new assignment.
        await waitFor(() => expect(ipcMock.standardsScan).toHaveBeenCalledTimes(2));
    });

    it('never reports a clean scan when the assignment cannot be read', async () => {
        ipcMock.listProfiles.mockRejectedValue('permission denied');

        renderPage();

        expect((await screen.findAllByText('Failed to load profiles')).length).toBeGreaterThan(0);
        expect(screen.queryByText('No deviations found.')).not.toBeInTheDocument();
    });

    it('ignores a slow profile response from the previous project', async () => {
        const user = userEvent.setup();
        const staleProfiles = deferred<ListProfilesResponseDto>();
        ipcMock.listProjects.mockResolvedValue([PROJECT, OTHER_PROJECT]);
        ipcMock.listProfiles.mockImplementation((projectId: number) =>
            projectId === PROJECT.id
                ? staleProfiles.promise
                : Promise.resolve(profileResponse('agentundo-default')),
        );

        renderPage();

        await waitFor(() => expect(ipcMock.listProfiles).toHaveBeenCalledTimes(1));

        await user.selectOptions(
            screen.getByRole('combobox', { name: 'Project' }),
            String(OTHER_PROJECT.id),
        );

        // The current project resolves first and must not be overwritten by the
        // late response of the project the user already left.
        expect(await screen.findByText('No deviations found.')).toBeInTheDocument();

        await act(async () => {
            staleProfiles.resolve(profileResponse(null));
            await staleProfiles.promise;
        });

        expect(screen.queryByText(NOT_CONFIGURED)).not.toBeInTheDocument();
        expect(screen.getByText('No deviations found.')).toBeInTheDocument();
    });

    it('shows the not-configured notice when the assigned profile has no rules', async () => {
        ipcMock.standardsScan.mockResolvedValue(NO_RULES_REPORT);

        renderPage();

        expect(await screen.findByText(NOT_CONFIGURED)).toBeInTheDocument();
        expect(screen.queryByText('No deviations found.')).not.toBeInTheDocument();
    });
});
