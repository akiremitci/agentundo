/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ConnectionState.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Behaviour tests proving connection states are never colour-only
 */

import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { translate } from '../../i18n';
import { ConnectionState, type ConnectionStateValue } from './ConnectionState';
import { renderWithI18n, withI18n } from './testUtils';

describe('ConnectionState', () => {
    const states: ConnectionStateValue[] = [
        'connected',
        'connecting',
        'disconnected',
        'degraded',
        'unknown',
    ];

    it.each(states)('renders the %s state as icon plus translated text', (state) => {
        const { container } = renderWithI18n(<ConnectionState state={state} />);

        const root = container.querySelector('.au-connection');
        expect(root).toHaveClass(`au-connection--${state}`);
        expect(root).toHaveAttribute('data-state', state);
        // The label carries the meaning; the glyph only re-states it.
        expect(container.querySelector('.au-connection__label')).toHaveTextContent(
            translate('en', `status.${state}`),
        );
        expect(container.querySelector('.au-connection__icon svg')).toBeInTheDocument();
    });

    it.each(states)('announces the %s state through a polite status role', (state) => {
        const { container } = renderWithI18n(<ConnectionState state={state} />);

        const root = container.querySelector('.au-connection');
        expect(root).toHaveAttribute('role', 'status');
        // The decorative icon must not be announced a second time.
        expect(container.querySelector('.au-connection__icon')).toHaveAttribute(
            'aria-hidden',
            'true',
        );
    });

    it('defaults to unknown instead of an optimistic connected state', () => {
        const { container } = renderWithI18n(<ConnectionState />);

        expect(container.querySelector('.au-connection')).toHaveClass('au-connection--unknown');
        expect(container.querySelector('.au-connection__label')).toHaveTextContent('Unknown');
    });

    it('renders the Turkish wording when the locale is Turkish', () => {
        const { container } = renderWithI18n(<ConnectionState state="connected" />, 'tr');

        expect(container.querySelector('.au-connection__label')).toHaveTextContent('Bağlı');
    });

    it('prefers a caller-supplied label over the translated default', () => {
        const { container } = renderWithI18n(
            <ConnectionState state="disconnected" label="Adapter offline" />,
        );

        expect(container.querySelector('.au-connection__label')).toHaveTextContent(
            'Adapter offline',
        );
    });

    it('spins the connector icon only while connecting', () => {
        const connecting = renderWithI18n(<ConnectionState state="connecting" />);
        expect(connecting.container.querySelector('.au-connection__icon')).toHaveClass(
            'au-connection__icon--spin',
        );
        connecting.unmount();

        const connected = renderWithI18n(<ConnectionState state="connected" />);
        expect(connected.container.querySelector('.au-connection__icon')).not.toHaveClass(
            'au-connection__icon--spin',
        );
    });

    it('keeps the text label when the icon is hidden, so colour never carries the state alone', () => {
        const { container } = renderWithI18n(
            <ConnectionState state="degraded" showIcon={false} />,
        );

        expect(container.querySelector('.au-connection__icon')).toBeNull();
        expect(container.querySelector('.au-connection__label')).toHaveTextContent('Degraded');
    });

    it('adds the live pulse only when asked', () => {
        const { container, rerender } = render(withI18n(<ConnectionState state="connected" />));

        expect(container.querySelector('.au-connection')).not.toHaveClass('au-connection--pulse');

        rerender(withI18n(<ConnectionState state="connected" pulse />));
        expect(container.querySelector('.au-connection')).toHaveClass('au-connection--pulse');
    });
});
