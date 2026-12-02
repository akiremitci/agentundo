/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: index.ts
 * Author: Ahmet Kiremitci
 * Description: Public surface of the shared status and observation components
 */

export { StatusPill } from './StatusPill';
export type { StatusPillProps, StatusPillSize, StatusPillVariant } from './StatusPill';

export { ConnectionState } from './ConnectionState';
export type { ConnectionStateProps, ConnectionStateValue } from './ConnectionState';

export { LastObserved } from './LastObserved';
export type { LastObservedProps } from './LastObserved';

export { StaleIndicator } from './StaleIndicator';
export type { FreshRendering, StaleIndicatorProps } from './StaleIndicator';

export { HealthBar } from './HealthBar';
export type { HealthBarProps, HealthTone } from './HealthBar';

export { formatRelative, parseTimestamp, relativePhrase, stalenessOf } from './relativeTime';
export type { ObservedAt, RelativePhrase, RelativeUnit, Staleness } from './relativeTime';
