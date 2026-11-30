/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: App.test.tsx
 * Author: Ahmet Kiremitci
 * Description: Navigation, language, theme and sidebar tests for the application shell
 */

import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';

import { App } from './App';

/** Section labels in sidebar order. */
const SECTION_LABELS = [
    'Dashboard',
    'Live Monitoring',
    'Projects',
    'Activity History',
    'Recovery',
    'AI Review',
    'Code Improvement',
    'Standards Compliance',
    'AI Providers',
    'Settings',
];

/** Sidebar group captions in render order. */
const GROUP_CAPTIONS = ['Overview', 'Tracking', 'Intelligence', 'System'];

describe('application shell', () => {
    it('renders the ten section links and the dashboard overview', async () => {
        render(<App />);

        const nav = screen.getByRole('navigation', { name: 'Main navigation' });
        const links = within(nav).getAllByRole('link');

        expect(links).toHaveLength(10);
        expect(links.map((link) => link.textContent)).toEqual(SECTION_LABELS);
        expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
        // The dashboard reads the real registry; the browser preview is empty, so
        // it explains how to start instead of inventing numbers.
        expect(
            await screen.findByText('No projects are registered yet.'),
        ).toBeInTheDocument();
    });

    it('groups the sections under four captions', () => {
        render(<App />);

        const nav = screen.getByRole('navigation', { name: 'Main navigation' });
        const lists = within(nav).getAllByRole('list');

        expect(lists).toHaveLength(4);
        expect(lists.map((list) => list.getAttribute('aria-labelledby'))).toHaveLength(4);
        for (const caption of GROUP_CAPTIONS) {
            expect(within(nav).getByText(caption)).toBeInTheDocument();
        }
    });

    it('navigates to every section through the sidebar', async () => {
        const user = userEvent.setup();
        render(<App />);

        for (const label of SECTION_LABELS) {
            await user.click(screen.getByRole('link', { name: label }));
            const heading = label === 'Live Monitoring' ? 'AI Command Center' : label;
            expect(screen.getByRole('heading', { level: 1, name: heading })).toBeInTheDocument();
            if (label === 'Live Monitoring') {
                expect(
                    await screen.findByText('Nothing is being monitored yet'),
                ).toBeInTheDocument();
                continue;
            }
            if (label === 'Dashboard' || label === 'Recovery' || label === 'Projects') {
                // All three read the registry, which is empty in the browser
                // preview, so each shows its empty state.
                expect(
                    await screen.findByText(/No projects are registered yet/),
                ).toBeInTheDocument();
            } else if (label === 'Activity History') {
                // The activity screen is real too; the preview serves an empty
                // history, so its empty state is shown.
                expect(
                    await screen.findByText('No agent operation has been recorded yet.'),
                ).toBeInTheDocument();
            } else if (label === 'Settings') {
                // The settings screen is real; its read-only safeguards panel is
                // always rendered, in the browser preview as well.
                expect(
                    await screen.findByRole('region', { name: 'Safety safeguards' }),
                ).toBeInTheDocument();
            } else if (label === 'Standards Compliance') {
                // The standards screen shows the empty project state.
                expect(
                    await screen.findByText('No projects are registered yet. Register a project in the Projects screen, then refresh.'),
                ).toBeInTheDocument();
            } else if (label === 'AI Review') {
                // The review screen is real; without a project it explains the
                // required first step instead of inventing a preview.
                expect(
                    await screen.findByText('Register a project before reviewing agent changes.'),
                ).toBeInTheDocument();
            } else if (label === 'Code Improvement') {
                // The improvement screen is real; without a project it explains
                // the required first step instead of inventing a preview.
                expect(
                    await screen.findByText(
                        'Register a project before improving agent changes.',
                    ),
                ).toBeInTheDocument();
            } else if (label === 'AI Providers') {
                // The provider screen is real; the browser preview has no
                // configured provider, so it shows the empty state.
                expect(
                    await screen.findByText('No provider is configured yet. Add a local Ollama endpoint or a compatible API.'),
                ).toBeInTheDocument();
            }
        }

        expect(window.location.hash).toBe('#/settings');
    });

    it('redirects unknown routes to the dashboard', () => {
        window.location.hash = '#/unknown-section';

        render(<App />);

        expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
        expect(window.location.hash).toBe('#/');
    });

    it('switches the interface language from the header', async () => {
        const user = userEvent.setup();
        render(<App />);

        await user.selectOptions(screen.getByRole('combobox'), 'tr');

        expect(screen.getByRole('link', { name: 'Kontrol Paneli' })).toBeInTheDocument();
        expect(
            screen.getByRole('heading', { level: 1, name: 'Kontrol Paneli' }),
        ).toBeInTheDocument();
    });

    it('toggles the dark theme through the data-theme attribute', async () => {
        const user = userEvent.setup();
        render(<App />);

        const toggle = screen.getByRole('button', { name: /theme/i });
        expect(document.documentElement.dataset.theme).toBe('light');
        expect(toggle).toHaveAttribute('aria-pressed', 'false');
        expect(toggle).toHaveAttribute('title', 'Theme: Light');

        await user.click(toggle);

        expect(document.documentElement.dataset.theme).toBe('dark');
        expect(toggle).toHaveAttribute('aria-pressed', 'true');
        expect(toggle).toHaveAttribute('title', 'Theme: Dark');
    });

    it('collapses the sidebar, keeps the link names and restores the state', async () => {
        const user = userEvent.setup();
        const first = render(<App />);

        const shell = document.querySelector('.app-shell');
        expect(shell).toHaveAttribute('data-sidebar', 'expanded');

        const collapse = screen.getByRole('button', { name: 'Collapse sidebar' });
        expect(collapse).toHaveAttribute('aria-expanded', 'true');

        await user.click(collapse);

        expect(shell).toHaveAttribute('data-sidebar', 'collapsed');
        expect(window.localStorage.getItem('agentundo.sidebar.collapsed')).toBe('true');
        // Labels stay in the accessibility tree while the rail is collapsed, so
        // every link keeps a stable name.
        expect(screen.getByRole('link', { name: 'Recovery' })).toBeInTheDocument();
        const expand = screen.getByRole('button', { name: 'Expand sidebar' });
        expect(expand).toHaveAttribute('aria-expanded', 'false');

        first.unmount();
        render(<App />);

        expect(document.querySelector('.app-shell')).toHaveAttribute('data-sidebar', 'collapsed');
        expect(screen.getByRole('button', { name: 'Expand sidebar' })).toBeInTheDocument();
    });

    it('shows a tooltip with the section label when the rail is collapsed', async () => {
        const user = userEvent.setup();
        render(<App />);

        await user.click(screen.getByRole('button', { name: 'Collapse sidebar' }));
        expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();

        await user.hover(screen.getByRole('link', { name: 'Standards Compliance' }));

        const tooltip = await screen.findByRole('tooltip');
        expect(tooltip).toHaveTextContent('Standards Compliance');
    });
});
