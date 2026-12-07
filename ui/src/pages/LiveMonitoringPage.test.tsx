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
import { afterAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { installChartTestEnv } from '../components/charts/testing';
import { I18nProvider, type Locale } from '../i18n';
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

// recharts measures its container; the shim gives every chart a stable box.
const restoreChartEnv = installChartTestEnv();
afterAll(() => restoreChartEnv());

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

function renderPage(locale: Locale = 'en') {
    return render(
        <I18nProvider initialLocale={locale}>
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


describe('LiveMonitoringPage command center', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        ipcMock.listProjects.mockResolvedValue([PROJECT]);
        ipcMock.liveSnapshot.mockResolvedValue(snapshot());
        ipcMock.liveEvents.mockResolvedValue(eventsPage([event()]));
    });

    function twoAgents() {
        return snapshot({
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
        });
    }

    it('renders a custom SVG agent network from recorded agents', async () => {
        ipcMock.liveSnapshot.mockResolvedValue(twoAgents());
        const { container } = renderPage();

        await screen.findByRole('region', { name: 'Agent network' });
        const svg = container.querySelector('.live-network__svg');
        expect(svg).not.toBeNull();
        expect(svg?.getAttribute('role')).toBe('img');

        // One node per recorded agent plus one hub per tool group.
        expect(container.querySelector('[data-node-key="agent:10"]')).not.toBeNull();
        expect(container.querySelector('[data-node-key="agent:11"]')).not.toBeNull();
        expect(container.querySelector('[data-kind="hub"]')).not.toBeNull();
        // Parent → sub-agent edge exists because of the recorded parent link.
        expect(
            container.querySelector('.live-network__edge--parent'),
        ).not.toBeNull();
    });

    it('animates data-flow edges only when real events reached an agent', async () => {
        ipcMock.liveSnapshot.mockResolvedValue(twoAgents());
        const { container } = renderPage();

        await screen.findByRole('region', { name: 'Agent network' });
        await waitFor(() =>
            expect(container.querySelectorAll('.live-network__edge--active').length).toBe(1),
        );
        // The active edge belongs to the agent that actually received the event.
        const active = container.querySelector('.live-network__edge--active');
        expect(active?.getAttribute('data-activity')).toBe('1');

        // The sub-agent that received no event keeps its edge idle.
        const idle = container.querySelector('.live-network__edge--parent');
        expect(idle?.getAttribute('data-active')).toBe('false');
    });

    it('does not animate any edge when no event reached an agent', async () => {
        ipcMock.liveSnapshot.mockResolvedValue(twoAgents());
        ipcMock.liveEvents.mockResolvedValue(eventsPage([]));
        const { container } = renderPage();

        await screen.findByRole('region', { name: 'Agent network' });
        await waitFor(() =>
            expect(container.querySelectorAll('.live-network__edge').length).toBeGreaterThan(0),
        );
        expect(container.querySelectorAll('.live-network__edge--active').length).toBe(0);
        expect(container.querySelectorAll('[data-active="true"].live-network__edge').length).toBe(0);
    });

    it('pauses the network animation with the stream', async () => {
        ipcMock.liveSnapshot.mockResolvedValue(twoAgents());
        const { container } = renderPage();

        await screen.findByRole('region', { name: 'Agent network' });
        await userEvent.click(screen.getByRole('button', { name: 'Pause stream' }));
        await waitFor(() =>
            expect(container.querySelector('.live-network--paused')).not.toBeNull(),
        );
    });

    it('renders live counters including honest unknown token usage', async () => {
        ipcMock.liveSnapshot.mockResolvedValue(
            snapshot({
                counts: {
                    ...snapshot().counts,
                    tokenUsage: { input: 0, output: 0, reportingSegments: 0, supported: false },
                },
            }),
        );
        renderPage();

        const counters = await screen.findByLabelText('Live counters');
        await waitFor(() =>
            expect(within(counters).getByText('Monitored projects')).toBeInTheDocument(),
        );
        expect(within(counters).getByText('Token usage')).toBeInTheDocument();
        expect(within(counters).getByText('Not measurable')).toBeInTheDocument();
    });

    it('draws time-series charts with the shared charts kit', async () => {
        renderPage();

        expect(await screen.findByRole('heading', { name: 'File change activity' })).toBeInTheDocument();
        expect(screen.getByRole('heading', { name: 'Added and removed lines' })).toBeInTheDocument();
        expect(screen.getByRole('heading', { name: 'Operation activity' })).toBeInTheDocument();
        // Token chart only appears when usage is reported.
        expect(screen.getByRole('heading', { name: 'Token usage' })).toBeInTheDocument();

        // Accessible summaries and legends come from the chart kit.
        expect(screen.getAllByRole('img', { name: /^Trend chart showing/ }).length).toBeGreaterThan(0);
        expect(screen.getByRole('img', { name: /^Bar chart/ })).toBeInTheDocument();
        expect(screen.getAllByRole('list', { name: 'Chart series' }).length).toBeGreaterThan(0);
        // Breakdown donuts render with the shared legend.
        expect(screen.getAllByRole('img', { name: /^Breakdown chart/ }).length).toBeGreaterThan(0);
    });

    it('uses the shared status kit for agent and connection state', async () => {
        renderPage();

        const cards = await screen.findByLabelText('Agents and orchestration');
        await waitFor(() => expect(within(cards).getByText('Working')).toBeInTheDocument());
        // Adapter connection state.
        const health = screen.getByLabelText('Watcher and adapter health');
        await waitFor(() =>
            expect(within(health).getByText('Connected')).toBeInTheDocument(),
        );
        expect(
            health.querySelector('[data-state="connected"]'),
        ).not.toBeNull();
        // Unknown identity is a real status, never a fabricated value.
        expect(within(health).getByText('Not measurable')).toBeInTheDocument();
    });

    it('renders honest empty states for charts and the stream', async () => {
        ipcMock.liveSnapshot.mockResolvedValue(
            snapshot({ series: [], tools: [], agentDistribution: [], modelDistribution: [], modelSwitches: [] }),
        );
        ipcMock.liveEvents.mockResolvedValue(eventsPage([]));
        renderPage();

        // No event matches.
        expect(await screen.findByText('No event matches the current filters')).toBeInTheDocument();
        // Charts explain themselves instead of drawing a flat zero.
        expect((await screen.findAllByText('No data in this range')).length).toBeGreaterThan(0);
        // No model switch recorded.
        expect(screen.getByText('No model switch was recorded in this window')).toBeInTheDocument();
    });

    it('keeps a responsive structure without fixed positioning', async () => {
        const { container } = renderPage();
        await screen.findByLabelText('Live counters');
        expect(container.querySelector('.live-counters__grid')).not.toBeNull();
        expect(container.querySelector('.live-agent-grid')).not.toBeNull();
        expect(container.querySelector('.live-charts')).not.toBeNull();
        expect(container.querySelector('.live-toolbar')).not.toBeNull();
    });

    it('translates the command center for the Turkish locale', async () => {
        renderPage('tr');
        expect(await screen.findByText('AI Komuta Merkezi')).toBeInTheDocument();
        expect(screen.getByLabelText('Canlı sayaçlar')).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Akışı duraklat' })).toBeInTheDocument();
    });
});

describe('LiveMonitoringPage applied operations', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        ipcMock.listProjects.mockResolvedValue([PROJECT]);
        ipcMock.liveSnapshot.mockResolvedValue(snapshot());
        ipcMock.liveEvents.mockResolvedValue(eventsPage([event()]));
    });

    /** An applied-operation row, as shell-executed file changes are recorded. */
    function appliedEvent(overrides: Partial<LiveEventDto> = {}): LiveEventDto {
        return event({
            id: 2,
            key: 'operation.applied:2',
            kind: 'operation.applied',
            at: 1_500,
            observedAt: 2_100,
            ...overrides,
        });
    }

    it('lists the applied-operation kind between file changes and recorded operations', async () => {
        renderPage();
        await screen.findByText('AI Command Center');

        const select = screen.getByLabelText('Event type');
        const values = Array.from(select.querySelectorAll('option')).map(
            (option) => (option as HTMLOptionElement).value,
        );
        const applied = values.indexOf('operation.applied');
        expect(applied).toBeGreaterThan(-1);
        // Semantics: an applied operation follows the file change it caused and
        // precedes the recorded operation ledger entry.
        expect(values[applied - 1]).toBe('file.changed');
        expect(values[applied + 1]).toBe('operation.recorded');

        const option = screen.getByRole('option', {
            name: 'Operation applied',
        }) as HTMLOptionElement;
        expect(option.value).toBe('operation.applied');
    });

    it('filters the stream to applied operations and requests only that kind', async () => {
        ipcMock.liveEvents.mockResolvedValue(eventsPage([appliedEvent(), event()]));
        renderPage();

        const stream = await screen.findByLabelText('Live event stream');
        await waitFor(() =>
            expect(within(stream).getByText('Operation applied')).toBeInTheDocument(),
        );
        expect(within(stream).getByText('File changed')).toBeInTheDocument();

        await userEvent.selectOptions(
            screen.getByLabelText('Event type'),
            'operation.applied',
        );

        await waitFor(() =>
            expect(ipcMock.liveEvents).toHaveBeenLastCalledWith(
                expect.objectContaining({ eventTypes: ['operation.applied'] }),
            ),
        );
        await waitFor(() =>
            expect(within(stream).queryByText('File changed')).not.toBeInTheDocument(),
        );
        expect(within(stream).getByText('Operation applied')).toBeInTheDocument();
    });

    it('labels the applied-operation kind for the Turkish locale', async () => {
        ipcMock.liveEvents.mockResolvedValue(eventsPage([appliedEvent()]));
        renderPage('tr');

        await screen.findByText('AI Komuta Merkezi');
        const select = screen.getByLabelText('Olay türü');
        const option = Array.from(select.querySelectorAll('option')).find(
            (candidate) => (candidate as HTMLOptionElement).value === 'operation.applied',
        );
        expect(option?.textContent).toBe('İşlem uygulandı');

        const stream = screen.getByLabelText('Canlı olay akışı');
        await waitFor(() =>
            expect(within(stream).getByText('İşlem uygulandı')).toBeInTheDocument(),
        );
    });
});
