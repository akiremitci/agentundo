/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: StaleIndicator.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests for freshness markers, staleness and unknown data
 */

import { describe, expect, it } from 'vitest';

import { StaleIndicator } from './StaleIndicator';
import { renderWithI18n } from './testUtils';

/** Fixed clock so every freshness verdict is deterministic. */
const NOW = new Date('2026-06-01T12:00:00.000Z').getTime();

const FIVE_MINUTES = 5 * 60_000;

describe('StaleIndicator', () => {
    it('renders nothing while the data is inside the threshold', () => {
        const { container } = renderWithI18n(
            <StaleIndicator observedAt={NOW - 60_000} thresholdMs={FIVE_MINUTES} now={NOW} />,
        );

        expect(container.firstElementChild).toBeNull();
    });

    it('renders a subtle marker for fresh data when the caller asks for one', () => {
        const { container } = renderWithI18n(
            <StaleIndicator
                observedAt={NOW - 60_000}
                thresholdMs={FIVE_MINUTES}
                fresh="marker"
                now={NOW}
            />,
        );

        const pill = container.querySelector('.au-status-pill');
        expect(pill).toHaveAttribute('data-state', 'fresh');
        expect(pill).toHaveClass('au-stale--fresh');
        expect(container).toHaveTextContent('Fresh');
    });

    it('marks data older than the threshold as stale', () => {
        const { container } = renderWithI18n(
            <StaleIndicator
                observedAt={NOW - FIVE_MINUTES - 1}
                thresholdMs={FIVE_MINUTES}
                now={NOW}
            />,
        );

        const pill = container.querySelector('.au-status-pill');
        expect(pill).toHaveAttribute('data-state', 'stale');
        expect(pill).toHaveClass('au-status-pill--warning');
        expect(pill).toHaveClass('au-stale--stale');
        expect(container).toHaveTextContent('Stale');
        // The stale marker carries a warning glyph, not colour alone.
        expect(pill?.querySelector('svg')).toBeInTheDocument();
    });

    it.each([undefined, null, '', 'garbage'])(
        'answers unknown for the unusable timestamp %s instead of implying freshness',
        (observedAt) => {
            const { container } = renderWithI18n(
                <StaleIndicator
                    observedAt={observedAt as string}
                    thresholdMs={FIVE_MINUTES}
                    fresh="marker"
                    now={NOW}
                />,
            );

            const pill = container.querySelector('.au-status-pill');
            expect(pill).toHaveAttribute('data-state', 'unknown');
            expect(pill).toHaveClass('au-status-pill--unknown');
            expect(container).toHaveTextContent('Unknown');
            expect(container).not.toHaveTextContent('Fresh');
        },
    );

    it.each([Number.NaN, 0, -1])(
        'answers unknown for the unusable threshold %s',
        (thresholdMs) => {
            const { container } = renderWithI18n(
                <StaleIndicator observedAt={NOW - 60_000} thresholdMs={thresholdMs} now={NOW} />,
            );

            expect(container.querySelector('.au-status-pill')).toHaveAttribute(
                'data-state',
                'unknown',
            );
        },
    );

    it('keeps the unknown marker visible even when fresh markers are hidden', () => {
        const { container } = renderWithI18n(
            <StaleIndicator thresholdMs={FIVE_MINUTES} now={NOW} />,
        );

        expect(container.querySelector('.au-status-pill')).toHaveAttribute(
            'data-state',
            'unknown',
        );
    });

    it('prefers a caller-supplied stale label over the translated default', () => {
        const { container } = renderWithI18n(
            <StaleIndicator
                observedAt={NOW - FIVE_MINUTES - 1}
                thresholdMs={FIVE_MINUTES}
                label="Older than 5 minutes"
                now={NOW}
            />,
        );

        expect(container).toHaveTextContent('Older than 5 minutes');
    });

    it('renders Turkish wording', () => {
        const { container } = renderWithI18n(
            <StaleIndicator
                observedAt={NOW - FIVE_MINUTES - 1}
                thresholdMs={FIVE_MINUTES}
                now={NOW}
            />,
            'tr',
        );

        expect(container).toHaveTextContent('Güncel değil');
    });
});
