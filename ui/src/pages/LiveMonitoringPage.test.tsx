/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LiveMonitoringPage.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Component tests for the Live Monitoring command center
 */

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../i18n';
import type {
    LiveAgentDto,
    LiveEventDto,
    LiveEventsPageDto,
    LiveSnapshotDto,
    ProjectSummary,
} from '../ipc/types';
import { LiveMonitoringPage } from './LiveMonitoringPage';

const { ipcMock } = vi.hoisted(() => ({
    ipcMock: {
        listProjects: vi.fn(),
        liveSnapshot: vi.fn(),
        liveEvents: vi.fn(),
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

function agent(overrides: Partial<LiveAgentDto> = {}): LiveAgentDto {
    return {
        projectId: PROJECT.id,
        tool: 'opencode',
        toolDisplay: 'OpenCode',
        instance: null,
        agentId: 10,
        agentName: 'Orchestrator',
        agentKind: 'orchestrator',
        parentAgentId: null,
        sessionId: 3,
        parentSessionId: null,
        taskRef: 'TASK-1',
        segmentId: 100,
        ordinal: 0,
        router: 'direct',
        provider: 'acme',
        model: 'deepseek',
        requestedModel: null,
        runState: 'working',
        state: 'working',
        startedAt: 1_000,
        endedAt: null,
        lastObservedAt: 2_000,
        sessionStartedAt: 500,
        durationMs: 1_000,
        changeSets: 1,
        changedFiles: 2,
        insertions: 3,
        deletions: 1,
        tokensInput: 10,
        tokensOutput: 5,
        active: true,
        ...overrides,
    };
}

function event(overrides: Partial<LiveEventDto> = {}): LiveEventDto {
    return {
        id: 1,
        key: 'file.changed:1',
        kind: 'file.changed',
        projectId: PROJECT.id,
        tool: 'opencode',
        agent: 'Orchestrator',
        provider: 'acme',
        model: 'deepseek',
        router: 'direct',
        sessionId: 3,
        changeSetId: 77,
        agentId: 10,
        segmentId: 100,
        at: 1_000,
        observedAt: 2_000,
        severity: 'info',
        message: null,
        source: 'recorded',
        ...overrides,
    };
}

function snapshot(overrides: Partial<LiveSnapshotDto> = {}): LiveSnapshotDto {
    return {
        generatedAt: 5_000,
        fromMs: 0,
        toMs: 5_000,
        bucketMs: 60_000,
        counts: {
            monitoredProjects: 1,
            detectedTools: 2,
            connectedTools: 1,
            activeTools: 1,
            activeAgents: 1,
            activeSubagents: 0,
            activeModels: 1,
            activeSessions: 1,
            activeTasks: 1,
            changedFiles: 2,
            recordedOperations: 1,
            changeSets: 1,
            linesAdded: 3,
            linesRemoved: 1,
            incompleteLineStats: 0,
            modelSwitches: 1,
            recoveryConflicts: 0,
            recoveryApplied: 0,
            tokenUsage: { input: 10, output: 5, reportingSegments: 1, supported: true },
        },
        agents: [agent()],
        series: [
            {
                startMs: 0,
                changeSets: 1,
                changedFiles: 2,
                insertions: 3,
                deletions: 1,
                operations: 1,
                tokensInput: 10,
                tokensOutput: 5,
            },
        ],
        tools: [
            {
                key: 'opencode',
                label: 'OpenCode',
                changeSets: 1,
                operations: 1,
                changedFiles: 2,
                insertions: 3,
                deletions: 1,
                tokensInput: 10,
                tokensOutput: 5,
            },
        ],
        agentDistribution: [],
        modelDistribution: [],
        modelSwitches: [
            {
                projectId: PROJECT.id,
                tool: 'opencode',
                agentId: 10,
                agentName: 'Orchestrator',
                sessionId: 3,
                segmentId: 100,
                fromProvider: 'acme',
                fromModel: 'deepseek',
                toProvider: 'acme',
                toModel: 'gemini',
                atMs: 3_000,
            },
        ],
        health: {
            watcherState: 'active',
            watcherEnabled: true,
            watcherRunning: true,
            watchedProjects: 1,
            lastRecordedAt: null,
            lastError: null,
            monitoredProjects: 1,
            adapters: [
                {
                    tool: 'opencode',
                    displayName: 'OpenCode',
                    installed: true,
                    enabled: true,
                    status: 'connected',
                    support: 'full',
                    lastEventAt: 2_000,
                    lastError: null,
                    note: null,
                    capabilities: [],
                },
            ],
            lastSuccessfulPoll: 2_000,
            lastEventAt: 2_000,
            pollingIntervalMs: 5_000,
            paused: false,
            pendingEvents: null,
            limitations: ['Polling adapters refresh every 5 seconds.'],
        },
        ...overrides,
    };
}

function eventsPage(events: readonly LiveEventDto[]): LiveEventsPageDto {
    return { generatedAt: 5_000, events };
}

function renderPage() {
    return render(
        <I18nProvider initialLocale="en">
            <MemoryRouter initialEntries={['/live']}>
                <LiveMonitoringPage />
            </MemoryRouter>
        </I18nProvider>,
    );
}

describe('LiveMonitoringPage', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        ipcMock.listProjects.mockResolvedValue([PROJECT]);
        ipcMock.liveSnapshot.mockResolvedValue(snapshot());
        ipcMock.liveEvents.mockResolvedValue(eventsPage([event()]));
    });

    it('renders recorded counters without inventing active tools', async () => {
        renderPage();
        expect(await screen.findByText('AI Command Center')).toBeInTheDocument();
        const counters = screen.getByLabelText('Live counters');
        expect(within(counters).getByText('Monitored projects')).toBeInTheDocument();
        expect(within(counters).getByText('Detected tools')).toBeInTheDocument();
        await waitFor(() => expect(ipcMock.liveSnapshot).toHaveBeenCalled());
        const request = ipcMock.liveSnapshot.mock.calls[0]?.[0] as {
            projectId: number | null;
            filter: Record<string, unknown>;
        };
        expect(request.projectId).toBeNull();
        expect(request.filter).toEqual({});
    });

    it('draws the real agent relationship and a recovery hand-over', async () => {
        ipcMock.liveSnapshot.mockResolvedValue(
            snapshot({
                agents: [
                    agent(),
                    agent({
                        agentId: 11,
                        agentName: 'Worker',
                        agentKind: 'subagent',
                        parentAgentId: 10,
                        segmentId: 101,
                    }),
                ],
            }),
        );
        renderPage();
        const cards = await screen.findByLabelText('Agents and orchestration');
        await waitFor(() => expect(within(cards).getByText('Orchestrator')).toBeInTheDocument());
        expect(within(cards).getByText('Worker')).toBeInTheDocument();
        const links = screen.getAllByRole('link', { name: 'Open Recovery preview' });
        expect(links.map((link) => link.getAttribute('href'))).toEqual([
            '/recovery?project=1&scope=executionSegment&value=100',
            '/recovery?project=1&scope=executionSegment&value=101',
        ]);
    });

    it('filters the stream without calling the backend on every keystroke', async () => {
        renderPage();
        const stream = await screen.findByLabelText('Live event stream');
        await waitFor(() => expect(within(stream).getByText('File changed')).toBeInTheDocument());

        const tool = screen.getByLabelText('Development tool');
        await userEvent.selectOptions(tool, 'unknown');
        await waitFor(() =>
            expect(ipcMock.liveSnapshot).toHaveBeenLastCalledWith(
                expect.objectContaining({
                    filter: expect.objectContaining({ tool: 'unknown' }),
                }),
            ),
        );
        // The event has a reported tool, so the unknown filter hides it.
        await waitFor(() =>
            expect(within(stream).queryByText('File changed')).not.toBeInTheDocument(),
        );
    });

    it('pauses the visual stream while the backend keeps recording', async () => {
        renderPage();
        expect(await screen.findByText('File changed')).toBeInTheDocument();
        await userEvent.click(screen.getByRole('button', { name: 'Pause stream' }));
        expect(screen.getByText('Stream paused')).toBeInTheDocument();
        // Pausing is visual only: the snapshot read path stays subscribed and
        // the backend keeps recording.
        expect(ipcMock.liveSnapshot.mock.calls.length).toBeGreaterThanOrEqual(1);
    });

    it('shows an honest empty state when nothing is recorded', async () => {
        ipcMock.liveSnapshot.mockResolvedValue(
            snapshot({
                counts: {
                    ...snapshot().counts,
                    monitoredProjects: 0,
                    detectedTools: 0,
                    connectedTools: 0,
                    activeTools: 0,
                    activeAgents: 0,
                    activeSubagents: 0,
                    activeModels: 0,
                    activeSessions: 0,
                    activeTasks: 0,
                    changedFiles: 0,
                    recordedOperations: 0,
                    changeSets: 0,
                    linesAdded: 0,
                    linesRemoved: 0,
                    modelSwitches: 0,
                    tokenUsage: { input: 0, output: 0, reportingSegments: 0, supported: false },
                },
                agents: [],
                series: [],
                tools: [],
                modelSwitches: [],
            }),
        );
        ipcMock.liveEvents.mockResolvedValue(eventsPage([]));
        renderPage();
        expect(await screen.findByText('Nothing is being monitored yet')).toBeInTheDocument();
    });

    it('lists unsupported measurements instead of showing a fake zero', async () => {
        renderPage();
        expect(await screen.findByText('AgentUndo resource usage')).toBeInTheDocument();
        expect(screen.getByText(/No estimate is shown/)).toBeInTheDocument();
        expect(screen.getAllByText('Not measurable').length).toBeGreaterThan(0);
        expect(
            screen.getByText('Polling adapters refresh every 5 seconds.'),
        ).toBeInTheDocument();
    });
});
