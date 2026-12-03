/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: AgentNetwork.tsx
 * Author: Ahmet Kiremitci
 * Description: SVG node-link view of recorded agents whose data-flow edges animate only on real activity
 */

import { useI18n, type TranslationKey } from '../../i18n';
import { cn } from '../../lib/cn';
import {
    agentDisplayName,
    type LiveAgentNode,
    type LiveToolGroup,
} from '../../pages/liveModel';
import { agentStateLabel } from './liveFormat';
import { networkAgentKey } from './liveSeries';

/** Props of {@link AgentNetwork}. */
export interface AgentNetworkProps {
    /** Tool groups built from the recorded agent cards. */
    groups: readonly LiveToolGroup[];
    /**
     * Number of recorded events that reached each agent in the window, keyed by
     * {@link networkAgentKey}. An edge animates only for a count above zero;
     * nothing is driven by a timer.
     */
    activity: ReadonlyMap<string, number>;
    /** Stops every data-flow animation while the stream is paused. */
    paused?: boolean;
    className?: string;
}

/** One drawn node of the network. */
interface NetworkNode {
    readonly key: string;
    readonly kind: 'hub' | 'agent';
    readonly label: string;
    readonly sublabel: string;
    readonly title: string;
    readonly x: number;
    readonly y: number;
    readonly width: number;
    readonly height: number;
    readonly active: boolean;
    readonly activity: number;
}

/** One drawn edge of the network. */
interface NetworkEdge {
    readonly id: string;
    readonly x1: number;
    readonly y1: number;
    readonly x2: number;
    readonly y2: number;
    readonly active: boolean;
    readonly activity: number;
    readonly kind: 'hub' | 'parent';
}

/** Complete computed layout of the network. */
interface NetworkLayout {
    readonly nodes: readonly NetworkNode[];
    readonly edges: readonly NetworkEdge[];
    readonly height: number;
}

/* Coordinate space. Geometry only; every colour comes from CSS tokens. */
const VIEW_WIDTH = 760;
const NODE_WIDTH = 150;
const NODE_HEIGHT = 52;
const HUB_WIDTH = 200;
const HUB_HEIGHT = 44;
const GAP_X = 16;
const GAP_Y = 30;
const TOP_PADDING = 10;
const GROUP_GAP = 24;

/** Shortens a label for the node box while keeping the full text in `<title>`. */
function clip(text: string, max: number): string {
    if (text.length <= max) {
        return text;
    }
    return `${text.slice(0, max - 1)}…`;
}

/** Computes a deterministic layered layout from the recorded agent graph. */
function layoutNetwork(
    groups: readonly LiveToolGroup[],
    activity: ReadonlyMap<string, number>,
    t: (key: TranslationKey) => string,
): NetworkLayout {
    const nodes: NetworkNode[] = [];
    const edges: NetworkEdge[] = [];
    let cursorY = TOP_PADDING;

    groups.forEach((group) => {
        const groupTop = cursorY;
        const hubKey = `hub:${group.tool}`;
        const hubX = VIEW_WIDTH / 2;
        const hubY = groupTop + HUB_HEIGHT / 2;

        nodes.push({
            key: hubKey,
            kind: 'hub',
            label: clip(group.label, 26),
            sublabel: `${group.activeCount}/${group.agentCount}`,
            title: `${group.label} · ${group.activeCount}/${group.agentCount}`,
            x: hubX,
            y: hubY,
            width: HUB_WIDTH,
            height: HUB_HEIGHT,
            active: group.activeCount > 0,
            activity: group.activeCount,
        });

        /* Flatten the tree into depth rows; parent edges keep real links. */
        const levels: LiveAgentNode[][] = [];
        const walk = (items: readonly LiveAgentNode[], depth: number): void => {
            if (items.length === 0) {
                return;
            }
            levels[depth] = [...(levels[depth] ?? []), ...items];
            for (const item of items) {
                walk(item.children, depth + 1);
            }
        };
        walk(group.roots, 0);

        const positions = new Map<string, { x: number; y: number }>();
        let rowY = groupTop + HUB_HEIGHT + GAP_Y;

        levels.forEach((level, depth) => {
            const count = level.length;
            const rowWidth = count * NODE_WIDTH + Math.max(0, count - 1) * GAP_X;
            const startX = (VIEW_WIDTH - rowWidth) / 2;

            level.forEach((node, index) => {
                const agent = node.agent;
                const key = networkAgentKey(agent);
                const x = startX + index * (NODE_WIDTH + GAP_X) + NODE_WIDTH / 2;
                const y = rowY + NODE_HEIGHT / 2;
                const seen = activity.get(key) ?? 0;
                const stateText = t(agentStateLabel(agent.state));
                const modelText = agent.model ?? t('live.noModel');

                positions.set(key, { x, y });
                nodes.push({
                    key,
                    kind: 'agent',
                    label: clip(agentDisplayName(agent), 20),
                    sublabel: clip(`${stateText} · ${modelText}`, 24),
                    title: `${agentDisplayName(agent)} · ${stateText} · ${modelText}`,
                    x,
                    y,
                    width: NODE_WIDTH,
                    height: NODE_HEIGHT,
                    active: agent.active,
                    activity: seen,
                });

                /* Hub edge for roots, parent edge for children. */
                if (depth === 0) {
                    edges.push({
                        id: `${hubKey}->${key}`,
                        kind: 'hub',
                        x1: hubX,
                        y1: groupTop + HUB_HEIGHT,
                        x2: x,
                        y2: y - NODE_HEIGHT / 2,
                        active: seen > 0,
                        activity: seen,
                    });
                }
            });

            rowY += NODE_HEIGHT + GAP_Y;
        });

        /* Parent → child edges from the recorded parent links. */
        const connect = (items: readonly LiveAgentNode[]): void => {
            for (const node of items) {
                const parentPos = positions.get(networkAgentKey(node.agent));
                if (parentPos === undefined) {
                    continue;
                }
                for (const child of node.children) {
                    const key = networkAgentKey(child.agent);
                    const childPos = positions.get(key);
                    if (childPos === undefined) {
                        continue;
                    }
                    const seen = activity.get(key) ?? 0;
                    edges.push({
                        id: `${networkAgentKey(node.agent)}->${key}`,
                        kind: 'parent',
                        x1: parentPos.x,
                        y1: parentPos.y + NODE_HEIGHT / 2,
                        x2: childPos.x,
                        y2: childPos.y - NODE_HEIGHT / 2,
                        active: seen > 0,
                        activity: seen,
                    });
                }
                connect(node.children);
            }
        };
        connect(group.roots);

        cursorY = rowY + GROUP_GAP;
    });

    return { nodes, edges, height: Math.max(TOP_PADDING * 2, cursorY) };
}

/**
 * Observed agent network.
 *
 * A custom SVG layered graph renders every agent recorded in the window as a
 * node inside its tool group, with a hub per tool, hub→root edges and
 * parent→sub-agent edges taken from real recorded parent links. A data-flow
 * animation runs on an edge only while the target agent actually received
 * events in the window — it is never started by a timer, a pulse scheduler or
 * an invented state. Pausing the stream pauses the animation; nothing here
 * offers any agent-control action, because AgentUndo only observes.
 */
export function AgentNetwork({ groups, activity, paused = false, className }: AgentNetworkProps) {
    const { t } = useI18n();

    if (groups.length === 0) {
        return null;
    }

    const layout = layoutNetwork(groups, activity, t);

    return (
        <figure className={cn('live-network', paused && 'live-network--paused', className)}>
            <svg
                className="live-network__svg"
                viewBox={`0 0 ${VIEW_WIDTH} ${layout.height}`}
                preserveAspectRatio="xMidYMid meet"
                role="img"
                aria-label={t('live.networkLabel')}
                data-paused={paused ? 'true' : undefined}
            >
                <g className="live-network__edges">
                    {layout.edges.map((edge) => (
                        <line
                            key={edge.id}
                            className={cn(
                                'live-network__edge',
                                `live-network__edge--${edge.kind}`,
                                edge.active && 'live-network__edge--active',
                            )}
                            x1={edge.x1}
                            y1={edge.y1}
                            x2={edge.x2}
                            y2={edge.y2}
                            data-active={edge.active ? 'true' : 'false'}
                            data-activity={edge.activity}
                        />
                    ))}
                </g>
                <g className="live-network__nodes">
                    {layout.nodes.map((node) => (
                        <g
                            key={node.key}
                            className={cn(
                                'live-network__node',
                                `live-network__node--${node.kind}`,
                                node.active && 'live-network__node--active',
                            )}
                            transform={`translate(${node.x - node.width / 2} ${node.y - node.height / 2})`}
                            data-node-key={node.key}
                            data-kind={node.kind}
                            data-active={node.active ? 'true' : 'false'}
                            data-activity={node.activity}
                        >
                            <title>{node.title}</title>
                            <rect
                                className="live-network__node-box"
                                width={node.width}
                                height={node.height}
                                rx={8}
                                ry={8}
                            />
                            {node.kind === 'agent' ? (
                                <circle
                                    className="live-network__node-dot"
                                    cx={node.width - 11}
                                    cy={11}
                                    r={4}
                                />
                            ) : null}
                            <text
                                className="live-network__node-label"
                                x={node.width / 2}
                                y={node.kind === 'hub' ? 17 : 21}
                                textAnchor="middle"
                            >
                                {node.label}
                            </text>
                            <text
                                className="live-network__node-sublabel"
                                x={node.width / 2}
                                y={node.kind === 'hub' ? 33 : 36}
                                textAnchor="middle"
                            >
                                {node.sublabel}
                            </text>
                        </g>
                    ))}
                </g>
            </svg>
            <figcaption className="sr-only">{t('live.networkHint')}</figcaption>
        </figure>
    );
}
