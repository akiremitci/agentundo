/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: FindingsList.tsx
 * Author: Ahmet Kiremitci
 * Description: Severity and rule grouped findings with expandable rule context
 */

import { useI18n } from '../../i18n';
import type { StandardsFindingDto, StandardsRuleDto } from '../../ipc/types';
import { StatusPill } from '../status';

/** Props of {@link FindingsList}. */
export interface FindingsListProps {
    /** Findings reported by the scan, in backend order. */
    readonly findings: readonly StandardsFindingDto[];
    /** Active rules of the assigned profile, used for finding context. */
    readonly rules: readonly StandardsRuleDto[];
}

/** One severity/rule bucket, keeping the order in which rules first appear. */
interface FindingGroup {
    readonly key: string;
    readonly severity: StandardsFindingDto['severity'];
    readonly ruleId: string;
    readonly findings: readonly StandardsFindingDto[];
}

/** Groups findings by severity and rule id without reordering their contents. */
export function groupFindings(
    findings: readonly StandardsFindingDto[],
): FindingGroup[] {
    const groups = new Map<string, FindingGroup>();
    for (const finding of findings) {
        const key = `${finding.severity}:${finding.ruleId}`;
        const existing = groups.get(key);
        if (existing === undefined) {
            groups.set(key, {
                key,
                severity: finding.severity,
                ruleId: finding.ruleId,
                findings: [finding],
            });
        } else {
            groups.set(key, { ...existing, findings: [...existing.findings, finding] });
        }
    }
    return [...groups.values()];
}

/**
 * Findings grouped by severity and rule.
 *
 * Each row keeps its path, line and message visible in the summary; the
 * expanding body adds the rule context from the profile catalogue. No group is
 * drawn unless the scan actually reported findings for it.
 */
export function FindingsList({ findings, rules }: FindingsListProps) {
    const { t } = useI18n();
    const groups = groupFindings(findings);

    return (
        <ul className="standards-findings" role="list">
            {groups.map((group) => (
                <li key={group.key} className="standards-findings__group">
                    <div className="standards-findings__group-head">
                        <StatusPill
                            variant={group.severity === 'error' ? 'danger' : 'warning'}
                            label={t(group.severity === 'error' ? 'standards.errors' : 'standards.warnings')}
                        />
                        <span className="standards-findings__rule">{group.ruleId}</span>
                        <span className="standards-findings__count">
                            {`${group.findings.length} ${t('standards.findingCount')}`}
                        </span>
                    </div>
                    <ul className="standards-findings__items" role="list">
                        {group.findings.map((finding, index) => {
                            const rule = rules.find((entry) => entry.id === finding.ruleId);
                            return (
                                <li
                                    key={`${finding.path}:${finding.line ?? 'none'}:${index}`}
                                    className="standards-finding"
                                >
                                    <details className="standards-finding__details">
                                        <summary className="standards-finding__header">
                                            <span className="standards-finding__path">
                                                <code>{finding.path}</code>
                                                {finding.line !== null ? (
                                                    <>
                                                        {' : '}
                                                        <span className="standards-finding__line">
                                                            {t('common.line').replace(
                                                                '{line}',
                                                                String(finding.line),
                                                            )}
                                                        </span>
                                                    </>
                                                ) : null}
                                            </span>
                                            <span className="standards-finding__message">
                                                {finding.message}
                                            </span>
                                        </summary>
                                        <dl className="standards-finding__context">
                                            <dt>{t('standards.findingContext')}</dt>
                                            <dd>
                                                {rule !== undefined
                                                    ? `${rule.title} — ${rule.description}`
                                                    : finding.ruleId}
                                            </dd>
                                        </dl>
                                    </details>
                                </li>
                            );
                        })}
                    </ul>
                </li>
            ))}
        </ul>
    );
}
