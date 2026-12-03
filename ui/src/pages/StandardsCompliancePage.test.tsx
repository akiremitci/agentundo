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
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { NEUTRAL_PROFILE_ID } from '../components/StandardsProfiles';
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
        duplicateProfile: vi.fn(),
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
    'Standards checks are not configured for this project. Select a profile or enable a rule to run them.';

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
        <MemoryRouter>
            <I18nProvider initialLocale="en">
                <StandardsCompliancePage />
            </I18nProvider>
        </MemoryRouter>,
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

    it('offers a duplicate action for built-in profiles without allowing edit or delete', async () => {
        const user = userEvent.setup();
        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Manage profiles' }));
        const dialog = await screen.findByRole('dialog');

        // Both listed profiles are built-in; both may be duplicated.
        const duplicateButtons = within(dialog).getAllByRole('button', { name: 'Duplicate' });
        expect(duplicateButtons).toHaveLength(2);
        expect(within(dialog).queryByRole('button', { name: 'Edit' })).not.toBeInTheDocument();
        expect(within(dialog).queryByRole('button', { name: 'Delete' })).not.toBeInTheDocument();

        await user.click(duplicateButtons[0]!);

        expect(await within(dialog).findByText('Duplicate Profile')).toBeInTheDocument();
        expect(within(dialog).getByText('Source profile')).toBeInTheDocument();
        expect(within(dialog).getByText('agentundo-default')).toBeInTheDocument();
        expect(within(dialog).getByLabelText('New profile ID')).toHaveValue(
            'agentundo-default-copy',
        );
        expect(within(dialog).getByLabelText('Profile Name')).toHaveValue(
            'AgentUndo Default (copy)',
        );
    });

    it('duplicates a profile with the typed name, re-fetches the list and shows the copy', async () => {
        const user = userEvent.setup();
        const copied: StandardsProfileDto = {
            id: 'agentundo-copy',
            name: 'AgentUndo Copy',
            description: 'Default AgentUndo standards.',
            version: 1,
            baseProfile: null,
            isBuiltin: false,
            createdAt: 1,
            updatedAt: 1,
            rules: [],
        };

        // The copied profile only appears once the backend accepted the request.
        let duplicated = false;
        ipcMock.listProfiles.mockImplementation(() =>
            Promise.resolve({
                profiles: duplicated
                    ? [DEFAULT_PROFILE, NEUTRAL_PROFILE, copied]
                    : [DEFAULT_PROFILE, NEUTRAL_PROFILE],
                selectedProfileId: 'agentundo-default',
            }),
        );
        ipcMock.duplicateProfile.mockImplementation(() => {
            duplicated = true;
            return Promise.resolve(copied);
        });

        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Manage profiles' }));
        const dialog = await screen.findByRole('dialog');
        await user.click(within(dialog).getAllByRole('button', { name: 'Duplicate' })[0]!);

        await user.clear(within(dialog).getByLabelText('New profile ID'));
        await user.type(within(dialog).getByLabelText('New profile ID'), 'agentundo-copy');
        await user.clear(within(dialog).getByLabelText('Profile Name'));
        await user.type(within(dialog).getByLabelText('Profile Name'), 'AgentUndo Copy');

        const callsBefore = ipcMock.listProfiles.mock.calls.length;
        await user.click(within(dialog).getByRole('button', { name: 'Create Copy' }));

        // A typed name travels in the request, so the copy takes that name.
        await waitFor(() =>
            expect(ipcMock.duplicateProfile).toHaveBeenCalledWith({
                profileId: 'agentundo-default',
                newId: 'agentundo-copy',
                name: 'AgentUndo Copy',
            }),
        );
        // The manager reloads its own list after a successful copy.
        await waitFor(() =>
            expect(ipcMock.listProfiles.mock.calls.length).toBeGreaterThan(callsBefore),
        );
        expect(await within(dialog).findByText('agentundo-copy')).toBeInTheDocument();
        expect(within(dialog).getByText('AgentUndo Copy')).toBeInTheDocument();
    });

    it('duplicates a profile with a cleared name and keeps the source name', async () => {
        const user = userEvent.setup();
        // The backend keeps the source name when the request omits it, which is
        // what the copy below reports back.
        const copied: StandardsProfileDto = {
            id: 'agentundo-copy',
            name: DEFAULT_PROFILE.name,
            description: DEFAULT_PROFILE.description,
            version: 1,
            baseProfile: null,
            isBuiltin: false,
            createdAt: 1,
            updatedAt: 1,
            rules: [],
        };

        let duplicated = false;
        ipcMock.listProfiles.mockImplementation(() =>
            Promise.resolve({
                profiles: duplicated
                    ? [DEFAULT_PROFILE, NEUTRAL_PROFILE, copied]
                    : [DEFAULT_PROFILE, NEUTRAL_PROFILE],
                selectedProfileId: 'agentundo-default',
            }),
        );
        ipcMock.duplicateProfile.mockImplementation(() => {
            duplicated = true;
            return Promise.resolve(copied);
        });

        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Manage profiles' }));
        const dialog = await screen.findByRole('dialog');
        await user.click(within(dialog).getAllByRole('button', { name: 'Duplicate' })[0]!);

        await user.clear(within(dialog).getByLabelText('New profile ID'));
        await user.type(within(dialog).getByLabelText('New profile ID'), 'agentundo-copy');
        // An emptied name must not be sent as an empty string: `null` is the
        // contract's "keep the source name" value.
        await user.clear(within(dialog).getByLabelText('Profile Name'));

        await user.click(within(dialog).getByRole('button', { name: 'Create Copy' }));

        await waitFor(() =>
            expect(ipcMock.duplicateProfile).toHaveBeenCalledWith({
                profileId: 'agentundo-default',
                newId: 'agentundo-copy',
                name: null,
            }),
        );
        // The copy exists and carries the source name, not an empty one.
        expect(await within(dialog).findByText('agentundo-copy')).toBeInTheDocument();
        const copyName = within(dialog)
            .getAllByText(DEFAULT_PROFILE.name)
            .filter(node => node.classList.contains('profile-item__name'));
        expect(copyName).toHaveLength(2);
    });

    it('clears the failure alert after a duplicate retry succeeds', async () => {
        const user = userEvent.setup();
        const copied: StandardsProfileDto = {
            id: 'agentundo-copy',
            name: 'AgentUndo Copy',
            description: 'Default AgentUndo standards.',
            version: 1,
            baseProfile: null,
            isBuiltin: false,
            createdAt: 1,
            updatedAt: 1,
            rules: [],
        };

        let duplicated = false;
        ipcMock.listProfiles.mockImplementation(() =>
            Promise.resolve({
                profiles: duplicated
                    ? [DEFAULT_PROFILE, NEUTRAL_PROFILE, copied]
                    : [DEFAULT_PROFILE, NEUTRAL_PROFILE],
                selectedProfileId: 'agentundo-default',
            }),
        );
        ipcMock.duplicateProfile
            .mockRejectedValueOnce(new Error("Profile 'agentundo-copy' already exists"))
            .mockImplementation(() => {
                duplicated = true;
                return Promise.resolve(copied);
            });

        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Manage profiles' }));
        const dialog = await screen.findByRole('dialog');
        await user.click(within(dialog).getAllByRole('button', { name: 'Duplicate' })[0]!);

        await user.clear(within(dialog).getByLabelText('New profile ID'));
        await user.type(within(dialog).getByLabelText('New profile ID'), 'agentundo-copy');

        await user.click(within(dialog).getByRole('button', { name: 'Create Copy' }));
        expect(await within(dialog).findByRole('alert')).toHaveTextContent(
            "Profile 'agentundo-copy' already exists",
        );

        // The form stays open on failure, so the retry can be submitted directly.
        await user.click(within(dialog).getByRole('button', { name: 'Create Copy' }));

        await waitFor(() =>
            expect(within(dialog).queryByRole('alert')).not.toBeInTheDocument(),
        );
        expect(await within(dialog).findByText('AgentUndo Copy')).toBeInTheDocument();
    });

    it('surfaces a rejected duplicate and does not claim success', async () => {
        const user = userEvent.setup();
        ipcMock.duplicateProfile.mockRejectedValue(
            new Error("Profile 'agentundo-default-copy' already exists"),
        );

        renderPage();

        await user.click(await screen.findByRole('button', { name: 'Manage profiles' }));
        const dialog = await screen.findByRole('dialog');
        await user.click(within(dialog).getAllByRole('button', { name: 'Duplicate' })[0]!);

        const callsBefore = ipcMock.listProfiles.mock.calls.length;
        await user.click(within(dialog).getByRole('button', { name: 'Create Copy' }));

        const alert = await within(dialog).findByRole('alert');
        expect(alert).toHaveTextContent("Profile 'agentundo-default-copy' already exists");
        // The form stays open and the list is not reloaded as if the copy existed.
        expect(within(dialog).getByRole('button', { name: 'Create Copy' })).toBeInTheDocument();
        expect(ipcMock.listProfiles.mock.calls.length).toBe(callsBefore);
    });

    it('refreshes the selector option list after a profile is created', async () => {
        const user = userEvent.setup();
        const created: StandardsProfileDto = {
            id: 'team-profile',
            name: 'Team Profile',
            description: 'Team standards.',
            version: 1,
            baseProfile: null,
            isBuiltin: false,
            createdAt: 1,
            updatedAt: 1,
            rules: [],
        };

        let createdOnce = false;
        ipcMock.listProfiles.mockImplementation(() =>
            Promise.resolve({
                profiles: createdOnce
                    ? [DEFAULT_PROFILE, NEUTRAL_PROFILE, created]
                    : [DEFAULT_PROFILE, NEUTRAL_PROFILE],
                selectedProfileId: 'agentundo-default',
            }),
        );
        ipcMock.createProfile.mockImplementation(() => {
            createdOnce = true;
            return Promise.resolve(created);
        });

        renderPage();

        // The selector starts without the profile that is about to be created.
        const selector = await screen.findByRole('combobox', { name: 'Standards Profile' });
        expect(
            within(selector).queryByRole('option', { name: 'Team Profile' }),
        ).not.toBeInTheDocument();

        await user.click(screen.getByRole('button', { name: 'Manage profiles' }));
        const dialog = await screen.findByRole('dialog');
        await user.click(within(dialog).getByRole('button', { name: '+ Create Custom Profile' }));

        await user.type(within(dialog).getByLabelText('Profile ID'), 'team-profile');
        await user.type(within(dialog).getByLabelText('Profile Name'), 'Team Profile');
        const descriptionFields = within(dialog).getAllByLabelText('Description');
        await user.type(descriptionFields[0]!, 'Team standards.');
        await user.type(within(dialog).getByLabelText('Rule ID'), 'TEAM-001');
        await user.type(within(dialog).getByLabelText('Title'), 'File header');
        await user.type(descriptionFields[1]!, 'Every file starts with the project header.');

        await user.click(within(dialog).getByRole('button', { name: 'Create Profile' }));

        await waitFor(() => expect(ipcMock.createProfile).toHaveBeenCalledTimes(1));
        // The refreshed selector lists the new profile without a full page reload.
        await waitFor(() =>
            expect(
                within(selector).getByRole('option', { name: 'Team Profile' }),
            ).toBeInTheDocument(),
        );
    });

    it('reports a clean scan with its summary metrics and no deviations', async () => {
        ipcMock.standardsScan.mockResolvedValue(CLEAN_REPORT);

        renderPage();

        expect(await screen.findByText('No deviations')).toBeInTheDocument();
        const summary = screen.getByRole('region', { name: 'Summary' });
        expect(within(summary).getByText('Files inspected')).toBeInTheDocument();
        expect(within(summary).getByText('Files skipped')).toBeInTheDocument();
        expect(within(summary).getByText('Errors')).toBeInTheDocument();
        expect(within(summary).getByText('Warnings')).toBeInTheDocument();
        expect(screen.getByText('No deviations found.')).toBeInTheDocument();
        expect(screen.queryByText('Deviations found')).not.toBeInTheDocument();
    });

    it('groups findings by severity and rule and charts the reported counts', async () => {
        ipcMock.standardsScan.mockResolvedValue(FINDINGS_REPORT);

        renderPage();

        expect(await screen.findByText('Deviations found')).toBeInTheDocument();
        // Findings are bucketed per severity and rule without losing the detail.
        expect(screen.getAllByText('AU-HDR-001').length).toBeGreaterThan(0);
        expect(
            screen.getByText('The file does not start with the project header.'),
        ).toBeInTheDocument();
        expect(screen.getByText('Rule context')).toBeInTheDocument();
        // The breakdown chart draws the reported error and warning counts.
        expect(screen.getByText('Findings by severity')).toBeInTheDocument();
        const legend = screen.getByRole('list', { name: 'Chart series' });
        expect(within(legend).getByText('Errors')).toBeInTheDocument();
        expect(within(legend).getByText('Warnings')).toBeInTheDocument();
    });

    it('reports a failed scan with an explicit retry action', async () => {
        ipcMock.standardsScan.mockRejectedValue(new Error('standards engine crashed'));

        renderPage();

        expect(await screen.findByText('Scan failed')).toBeInTheDocument();
        const summary = screen.getByRole('region', { name: 'Summary' });
        expect(within(summary).getByText('Standards scan could not be read')).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    });

    it('reports the scanning state while a scan is in flight', async () => {
        const pending = deferred<StandardsScanReportDto>();
        ipcMock.standardsScan.mockReturnValue(pending.promise);

        renderPage();

        expect(await screen.findByText('Scanning')).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Refreshing…' })).toBeDisabled();
        expect(screen.queryByText('No deviations')).not.toBeInTheDocument();

        await act(async () => {
            pending.resolve(CLEAN_REPORT);
            await pending.promise;
        });

        expect(await screen.findByText('No deviations')).toBeInTheDocument();
    });
});
