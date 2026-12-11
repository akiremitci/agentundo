/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AgentCard.tsx
 * Author: Ahmet Kiremitci
 * Description: Read-only agent detail card driven by the shared status kit
 */

import { Link } from 'react-router-dom';

import { useI18n } from '../../i18n';
import type { LiveAgentDto } from '../../ipc/types';
import { reviewTargetForAgent } from '../../pages/aiReviewModel';
import {
    agentDisplayName,
    compactNumber,
    eventRecoveryTarget,
    formatDuration,
    liveRecoveryRoute,
} from '../../pages/liveModel';
import { LastObserved, StatusPill } from '../status';
import { agentStateLabel, agentStateVariant } from './liveFormat';

/** Props of {@link AgentCard}. */
export interface AgentCardProps {
    /** Recorded agent card; every field is rendered as observed. */
    agent: LiveAgentDto;
    /** Number of recorded events that reached this agent in the window. */
    activity?: number;
}

/**
 * One observed agent.
 *
 * Everything on the card is a recorded fact. Missing identity renders as
 * "No model reported" style strings or the status kit's `unknown` pill, never
 * as a guessed value. The card offers only hand-overs to other screens; there
 * is no agent-control action, because AgentUndo observes, it does not steer
 * agents.
 */
export function AgentCard({ agent, activity = 0 }: AgentCardProps) {
    const { t } = useI18n();

    const target = eventRecoveryTarget({
        id: 0,
        key: `agent:${agent.segmentId}`,
        kind: 'agent',
        projectId: agent.projectId,
        tool: agent.tool,
        agent: agent.agentName,
        provider: agent.provider,
        model: agent.model,
        router: agent.router,
        sessionId: agent.sessionId,
        changeSetId: null,
        agentId: agent.agentId,
        segmentId: agent.segmentId,
        at: agent.startedAt,
        observedAt: agent.startedAt,
        severity: 'info',
        message: null,
        source: 'recorded',
    });
    const recoveryRoute = liveRecoveryRoute(agent.projectId, target);

    const totalTokens = agent.tokensInput + agent.tokensOutput;

    return (
        <article
            className={agent.active ? 'live-agent-card live-agent-card--active' : 'live-agent-card'}
            aria-label={agentDisplayName(agent)}
            data-active={agent.active ? 'true' : 'false'}
            data-activity={activity}
        >
            <header className="live-agent-card__header">
                <span className="live-agent-card__tool">{agent.toolDisplay ?? agent.tool ?? '—'}</span>
                <StatusPill
                    size="sm"
                    variant={agentStateVariant(agent.state)}
                    label={t(agentStateLabel(agent.state))}
                />
            </header>
            <h3 className="live-agent-card__name">{agentDisplayName(agent)}</h3>

            <dl className="live-agent-card__facts">
                <div>
                    <dt>{t('live.currentModel')}</dt>
                    <dd>{agent.model ?? t('live.noModel')}</dd>
                </div>
                <div>
                    <dt>{t('live.requestedModel')}</dt>
                    <dd>{agent.requestedModel ?? t('live.notSupported')}</dd>
                </div>
                <div>
                    <dt>{t('live.provider')}</dt>
                    <dd>{agent.provider ?? t('live.noProvider')}</dd>
                </div>
                <div>
                    <dt>{t('live.router')}</dt>
                    <dd>{agent.router ?? t('live.noRouter')}</dd>
                </div>
                <div>
                    <dt>{t('live.parentAgent')}</dt>
                    <dd>{agent.parentAgentId === null ? '—' : `#${agent.parentAgentId}`}</dd>
                </div>
                <div>
                    <dt>{t('live.currentTask')}</dt>
                    <dd>{agent.taskRef ?? t('live.noTask')}</dd>
                </div>
                <div>
                    <dt>{t('live.currentSession')}</dt>
                    <dd>#{agent.sessionId}</dd>
                </div>
                <div>
                    <dt>{t('live.segment')}</dt>
                    <dd>#{agent.segmentId}</dd>
                </div>
                <div>
                    <dt>{t('live.runtime')}</dt>
                    <dd>{formatDuration(agent.durationMs)}</dd>
                </div>
                <div>
                    <dt>{t('live.changedFilesCard')}</dt>
                    <dd>{compactNumber(agent.changedFiles)}</dd>
                </div>
                <div>
                    <dt>{t('live.lineStats')}</dt>
                    <dd>
                        +{compactNumber(agent.insertions)} / −{compactNumber(agent.deletions)}
                    </dd>
                </div>
                <div>
                    <dt>{t('live.tokens')}</dt>
                    <dd>{totalTokens > 0 ? compactNumber(totalTokens) : t('live.tokensNotReported')}</dd>
                </div>
            </dl>

            <p className="live-agent-card__observed">
                <LastObserved
                    label={t('live.lastObserved')}
                    observedAt={
                        agent.lastObservedAt !== null && agent.lastObservedAt > 0
                            ? agent.lastObservedAt
                            : null
                    }
                />
            </p>

            <div className="live-agent-card__links">
                {recoveryRoute !== null && (
                    <Link className="live-agent-card__link" to={recoveryRoute}>
                        {t('live.viewRecovery')}
                    </Link>
                )}
                {agent.agentId !== null && (
                    <Link
                        className="live-agent-card__link"
                        to={reviewTargetForAgent(agent.projectId, agent.agentId)}
                    >
                        {t('live.viewReview')}
                    </Link>
                )}
            </div>
        </article>
    );
}
