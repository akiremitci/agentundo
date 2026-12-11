/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ScanStatus.tsx
 * Author: Ahmet Kiremitci
 * Description: Honest scan state pill for the standards compliance screen
 */

import { useI18n, type TranslationKey } from '../../i18n';
import { StatusPill, type StatusPillVariant } from '../status';

/** Every state the standards screen can honestly report. */
export type ScanState =
    | 'pending'
    | 'notConfigured'
    | 'unavailable'
    | 'scanning'
    | 'failed'
    | 'clean'
    | 'findings';

/** Props of {@link ScanStatus}. */
export interface ScanStatusProps {
    /** State to report. */
    readonly state: ScanState;
}

/** Semantic state and label of each scan state. */
const STATE: Readonly<Record<ScanState, { variant: StatusPillVariant; labelKey: TranslationKey }>> = {
    pending: { variant: 'unknown', labelKey: 'standards.statePending' },
    notConfigured: { variant: 'unknown', labelKey: 'standards.stateNotConfigured' },
    unavailable: { variant: 'danger', labelKey: 'standards.stateUnavailable' },
    scanning: { variant: 'info', labelKey: 'standards.stateScanning' },
    failed: { variant: 'danger', labelKey: 'standards.stateFailed' },
    clean: { variant: 'success', labelKey: 'standards.stateClean' },
    findings: { variant: 'warning', labelKey: 'standards.stateFindings' },
};

/**
 * Reports what the scan actually did.
 *
 * `pending` and `notConfigured` deliberately use the unknown variant: a scan
 * that never ran must never be presented as a clean one.
 */
export function ScanStatus({ state }: ScanStatusProps) {
    const { t } = useI18n();
    const { variant, labelKey } = STATE[state];
    return <StatusPill variant={variant} label={t(labelKey)} />;
}
