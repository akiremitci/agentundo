/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: LastObserved.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for observation timestamps and the unknown state
 */

import { describe, expect, it } from 'vitest';

import { LastObserved } from './LastObserved';
import { renderWithI18n } from './testUtils';

/** Fixed clock so every relative phrase is deterministic. */
const NOW = new Date('2026-06-01T12:00:00.000Z').getTime();

describe('LastObserved', () => {
    it('renders the relative age with an absolute timestamp in the title', () => {
        const observedAt = NOW - 2 * 60_000;
        const { container } = renderWithI18n(<LastObserved observedAt={observedAt} now={NOW} />);

        const root = container.querySelector('.au-last-observed');
        expect(root).toHaveAttribute('data-state', 'observed');

        const time = container.querySelector('time');
        expect(time).toHaveTextContent('2 minutes ago');
        expect(time).toHaveAttribute('datetime', new Date(observedAt).toISOString());
        expect(time).toHaveAttribute('title', new Date(observedAt).toLocaleString('en'));
        expect(container.querySelector('.au-last-observed__label')).toHaveTextContent(
            'Last observed',
        );
    });

    it('describes a brand new observation as just now', () => {
        const { container } = renderWithI18n(
            <LastObserved observedAt={NOW - 3_000} now={NOW} />,
        );

        expect(container.querySelector('time')).toHaveTextContent('just now');
    });

    it('uses the singular phrase for a single unit', () => {
        const { container } = renderWithI18n(
            <LastObserved observedAt={NOW - 61_000} now={NOW} />,
        );

        expect(container.querySelector('time')).toHaveTextContent('1 minute ago');
    });

    it('rolls over from hours to days', () => {
        const { container } = renderWithI18n(
            <LastObserved observedAt={NOW - 25 * 3_600_000} now={NOW} />,
        );

        expect(container.querySelector('time')).toHaveTextContent('1 day ago');
    });

    it('renders an explicit unknown state without inventing a time', () => {
        const { container } = renderWithI18n(<LastObserved observedAt={undefined} now={NOW} />);

        const root = container.querySelector('.au-last-observed');
        expect(root).toHaveAttribute('data-state', 'unknown');
        expect(root).toHaveClass('au-last-observed--unknown');
        // No <time> element and no relative phrase can exist without evidence.
        expect(container.querySelector('time')).toBeNull();
        expect(container).toHaveTextContent('Unknown');
        expect(container).not.toHaveTextContent('ago');
    });

    it.each([null, '', 'not-a-date', Number.NaN])(
        'treats the unusable timestamp %s as unknown',
        (observedAt) => {
            const { container } = renderWithI18n(
                <LastObserved observedAt={observedAt as string} now={NOW} />,
            );

            expect(container.querySelector('.au-last-observed')).toHaveAttribute(
                'data-state',
                'unknown',
            );
            expect(container.querySelector('time')).toBeNull();
        },
    );

    it('renders the absolute timestamp when asked', () => {
        const observedAt = NOW - 90_000;
        const { container } = renderWithI18n(
            <LastObserved observedAt={observedAt} now={NOW} showAbsolute />,
        );

        expect(container.querySelector('.au-last-observed__absolute')).toHaveTextContent(
            new Date(observedAt).toLocaleString('en'),
        );
        expect(container.querySelector('time')).toHaveTextContent('1 minute ago');
    });

    it('falls back to the absolute time for a future timestamp', () => {
        const observedAt = NOW + 5 * 60_000;
        const { container } = renderWithI18n(<LastObserved observedAt={observedAt} now={NOW} />);

        const root = container.querySelector('.au-last-observed');
        expect(root).toHaveAttribute('data-future', 'true');
        // A future observation must never be phrased as "ago".
        expect(container.querySelector('time')).toHaveTextContent(
            new Date(observedAt).toLocaleString('en'),
        );
        expect(container).not.toHaveTextContent(/ago/);
    });

    it('renders Turkish wording for both the label and the relative phrase', () => {
        const { container } = renderWithI18n(
            <LastObserved observedAt={NOW - 2 * 60_000} now={NOW} />,
            'tr',
        );

        expect(container.querySelector('.au-last-observed__label')).toHaveTextContent('Son gözlem');
        expect(container.querySelector('time')).toHaveTextContent('2 dakika önce');
    });

    it('accepts a caller-supplied label and a Date instance', () => {
        const observedAt = new Date(NOW - 5_000);
        const { container } = renderWithI18n(
            <LastObserved observedAt={observedAt} now={NOW} label="Checked" />,
        );

        expect(container.querySelector('.au-last-observed__label')).toHaveTextContent('Checked');
        expect(container.querySelector('time')).toHaveTextContent('just now');
    });
});
