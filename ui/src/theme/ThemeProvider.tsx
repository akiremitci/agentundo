/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: ThemeProvider.tsx
 * Author: Ahmet Kiremitci
 * Description: Light and dark theme state applied through a data-theme attribute
 */

import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useState,
    type ReactNode,
} from 'react';

import { readStoredString, writeStoredString } from '../lib/storage';

/** Interface color themes. */
export type Theme = 'light' | 'dark';

/** Storage key of the persisted theme. */
export const THEME_STORAGE_KEY = 'agentundo.theme';

/** Theme API exposed to components. */
export interface ThemeContextValue {
    /** Active color theme. */
    theme: Theme;
    /** Applies a specific theme. */
    setTheme: (theme: Theme) => void;
    /** Switches between light and dark. */
    toggleTheme: () => void;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

function isTheme(value: unknown): value is Theme {
    return value === 'light' || value === 'dark';
}

/**
 * Picks the initial theme: an explicit override for tests, then the persisted
 * choice, then the operating system preference.
 */
function detectInitialTheme(explicitTheme?: Theme): Theme {
    if (explicitTheme) {
        return explicitTheme;
    }

    const stored = readStoredString(THEME_STORAGE_KEY);
    if (isTheme(stored)) {
        return stored;
    }

    if (
        typeof window !== 'undefined' &&
        typeof window.matchMedia === 'function' &&
        window.matchMedia('(prefers-color-scheme: dark)').matches
    ) {
        return 'dark';
    }

    return 'light';
}

/** Props of {@link ThemeProvider}. */
export interface ThemeProviderProps {
    children: ReactNode;
    /** Forces a theme and disables detection; used by tests. */
    initialTheme?: Theme;
}

/** Provides the active theme to the whole application. */
export function ThemeProvider({ children, initialTheme }: ThemeProviderProps) {
    const [theme, setTheme] = useState<Theme>(() => detectInitialTheme(initialTheme));

    useEffect(() => {
        // The attribute drives every token in tokens.css, so both themes share one
        // stylesheet and switching never reloads the view.
        document.documentElement.dataset.theme = theme;
        writeStoredString(THEME_STORAGE_KEY, theme);
    }, [theme]);

    const toggleTheme = useCallback(() => {
        setTheme((current) => (current === 'light' ? 'dark' : 'light'));
    }, []);

    const value = useMemo<ThemeContextValue>(
        () => ({ theme, setTheme, toggleTheme }),
        [theme, toggleTheme],
    );

    return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

/** Returns the theme API; throws when used outside the provider. */
export function useTheme(): ThemeContextValue {
    const value = useContext(ThemeContext);
    if (!value) {
        throw new Error('useTheme must be used inside a ThemeProvider');
    }
    return value;
}
