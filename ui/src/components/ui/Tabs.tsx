/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: Tabs.tsx
 * Author: Ahmet Kiremitci
 * Description: Accessible tab strip with roving focus and arrow-key navigation
 */

import { useRef, type KeyboardEvent, type ReactNode } from 'react';

import { cn } from '../../lib/cn';

/** One selectable tab. */
export interface TabItem {
    /** Stable identifier passed back to `onChange`. */
    id: string;
    /** Visible tab label. */
    label: ReactNode;
    /** Optional glyph before the label. */
    icon?: ReactNode;
    /** Disables the tab without removing it from the strip. */
    disabled?: boolean;
}

/** Props of {@link Tabs}. */
export interface TabsProps {
    /** Tabs in display order. */
    items: readonly TabItem[];
    /** Id of the active tab. */
    value: string;
    /** Called with the id of the tab the user activated. */
    onChange: (id: string) => void;
    /** Accessible name of the tab strip. */
    label: string;
    className?: string;
}

/**
 * Tab strip only; the panels are rendered by the screen.
 *
 * Roving `tabIndex` keeps the strip to a single tab stop, and the arrow keys,
 * Home and End move focus between tabs as expected.
 */
export function Tabs({ items, value, onChange, label, className }: TabsProps) {
    const listRef = useRef<HTMLDivElement>(null);

    /** Enabled tabs in DOM order, which is the order the keyboard walks. */
    function enabledTabs(): HTMLButtonElement[] {
        const tabs = listRef.current?.querySelectorAll<HTMLButtonElement>(
            '[role="tab"]:not(:disabled)',
        );
        return tabs ? Array.from(tabs) : [];
    }

    function focusAt(index: number) {
        const tabs = enabledTabs();
        if (tabs.length === 0) {
            return;
        }
        const next = ((index % tabs.length) + tabs.length) % tabs.length;
        tabs[next]?.focus();
    }

    function handleKeyDown(event: KeyboardEvent<HTMLDivElement>) {
        if (event.key === 'Home') {
            event.preventDefault();
            focusAt(0);
            return;
        }

        if (event.key === 'End') {
            event.preventDefault();
            focusAt(enabledTabs().length - 1);
            return;
        }

        if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') {
            return;
        }

        // Navigation is relative to the focused tab, not to the selected one:
        // with manual activation the two differ, and using the selection would
        // make repeated presses stick on the same neighbour.
        const enabled = items.filter((item) => !item.disabled);
        const focused = enabledTabs().indexOf(document.activeElement as HTMLButtonElement);
        const selected = enabled.findIndex((item) => item.id === value);
        const base = focused >= 0 ? focused : Math.max(selected, 0);

        event.preventDefault();
        focusAt(event.key === 'ArrowRight' ? base + 1 : base - 1);
    }

    return (
        <div
            ref={listRef}
            role="tablist"
            aria-label={label}
            className={cn('au-tabs', className)}
            onKeyDown={handleKeyDown}
        >
            {items.map((item) => {
                const active = item.id === value;

                return (
                    <button
                        key={item.id}
                        type="button"
                        role="tab"
                        id={`tab-${item.id}`}
                        aria-selected={active}
                        tabIndex={active ? 0 : -1}
                        disabled={item.disabled}
                        className={cn('au-tabs__tab', active && 'au-tabs__tab--active')}
                        onClick={() => onChange(item.id)}
                    >
                        {item.icon ? (
                            <span className="au-tabs__icon" aria-hidden="true">
                                {item.icon}
                            </span>
                        ) : null}
                        {item.label}
                    </button>
                );
            })}
        </div>
    );
}
