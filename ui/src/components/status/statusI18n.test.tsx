/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: statusI18n.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Dictionary parity and key coverage for the status components
 */

import { describe, expect, it } from 'vitest';

import { translate } from '../../i18n';
import { status as enStatus } from '../../i18n/locales/en/status';
import { status as trStatus } from '../../i18n/locales/tr/status';
import { ConnectionState } from './ConnectionState';
import { HealthBar } from './HealthBar';
import { LastObserved } from './LastObserved';
import { StaleIndicator } from './StaleIndicator';
import { renderWithI18n } from './testUtils';

/** Keys the components look up, in sorted order. Guards both directions:
 *  a typo in a key used by a component, and an unused dictionary entry. */
const COMPONENT_KEYS = [
    'status.connected',
    'status.connecting',
    'status.degraded',
    'status.disconnected',
    'status.fresh',
    'status.health',
    'status.lastObserved',
    'status.relativeDayPlural',
    'status.relativeDaySingular',
    'status.relativeHourPlural',
    'status.relativeHourSingular',
    'status.relativeJustNow',
    'status.relativeMinutePlural',
    'status.relativeMinuteSingular',
    'status.relativeSecondPlural',
    'status.stale',
    'status.unknown',
].sort();

const COUNT_KEYS = COMPONENT_KEYS.filter(
    (key) => key !== 'status.relativeJustNow' && key.startsWith('status.relative'),
);

describe('status i18n', () => {
    it('ships the same key set in both locales', () => {
        expect(Object.keys(trStatus).sort()).toEqual(Object.keys(enStatus).sort());
    });

    it('contains exactly the keys the components use', () => {
        const actual = Object.keys(enStatus)
            .map((key) => `status.${key}`)
            .sort();
        expect(actual).toEqual(COMPONENT_KEYS);
    });

    it('has a non-empty translation for every key in both locales', () => {
        for (const key of Object.keys(enStatus)) {
            const enValue = translate('en', `status.${key}`);
            const trValue = translate('tr', `status.${key}`);

            expect(enValue.trim().length).toBeGreaterThan(0);
            expect(trValue.trim().length).toBeGreaterThan(0);
            // A missing key would fall back to the raw dotted key.
            expect(enValue).not.toBe(`status.${key}`);
            expect(trValue).not.toBe(`status.${key}`);
        }
    });

    it('keeps the {count} placeholder in every relative phrase of both locales', () => {
        for (const key of COUNT_KEYS) {
            expect(translate('en', key)).toContain('{count}');
            expect(translate('tr', key)).toContain('{count}');
        }
        expect(translate('en', 'status.relativeJustNow')).not.toContain('{count}');
        expect(translate('tr', 'status.relativeJustNow')).not.toContain('{count}');
    });

    it('translates the connection states, not just English', () => {
        expect(translate('en', 'status.connected')).toBe('Connected');
        expect(translate('tr', 'status.connected')).toBe('Bağlı');
        expect(translate('tr', 'status.unknown')).toBe('Bilinmiyor');
        expect(translate('tr', 'status.lastObserved')).toBe('Son gözlem');
    });

    it('renders component defaults straight from the dictionary', () => {
        const connected = renderWithI18n(<ConnectionState state="connected" />);
        expect(connected.container.querySelector('.au-connection__label')).toHaveTextContent(
            translate('en', 'status.connected'),
        );
        connected.unmount();

        const unknownConnection = renderWithI18n(<ConnectionState />);
        expect(unknownConnection.container.querySelector('.au-connection__label')).toHaveTextContent(
            translate('en', 'status.unknown'),
        );
        unknownConnection.unmount();

        const observed = renderWithI18n(<LastObserved observedAt={undefined} now={0} />);
        expect(observed.container).toHaveTextContent(translate('en', 'status.lastObserved'));
        expect(observed.container).toHaveTextContent(translate('en', 'status.unknown'));
        observed.unmount();

        const stale = renderWithI18n(<StaleIndicator observedAt={undefined} thresholdMs={1} now={0} />);
        expect(stale.container).toHaveTextContent(translate('en', 'status.unknown'));
        stale.unmount();

        const health = renderWithI18n(<HealthBar value={null} />);
        expect(health.container).toHaveTextContent(translate('en', 'status.health'));
        expect(health.container).toHaveTextContent(translate('en', 'status.unknown'));
    });
});
