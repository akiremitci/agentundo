/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: projectsModel.test.ts
 * Author: Ahmet Kiremitci
 * Description: Unit tests for the pure projects screen helpers
 */

import { describe, expect, it } from 'vitest';

import {
    formatRegisteredAt,
    isAbsoluteProjectRoot,
    isSelectedProjectAvailable,
    PROJECT_HISTORY_LIMIT,
    projectRootProblem,
} from './projectsModel';

describe('isAbsoluteProjectRoot', () => {
    it('accepts POSIX, Windows drive and UNC roots', () => {
        expect(isAbsoluteProjectRoot('/Users/you/app')).toBe(true);
        expect(isAbsoluteProjectRoot('  /Users/you/app ')).toBe(true);
        expect(isAbsoluteProjectRoot('C:\\work\\app')).toBe(true);
        expect(isAbsoluteProjectRoot('d:/work/app')).toBe(true);
        expect(isAbsoluteProjectRoot('\\\\server\\share')).toBe(true);
    });

    it('rejects relative, empty and tilde paths', () => {
        // A leading tilde is a shell shorthand, not an absolute path the backend
        // can canonicalize, so the form must not accept it silently.
        expect(isAbsoluteProjectRoot('~/app')).toBe(false);
        expect(isAbsoluteProjectRoot('relative/path')).toBe(false);
        expect(isAbsoluteProjectRoot('./app')).toBe(false);
        expect(isAbsoluteProjectRoot('')).toBe(false);
        expect(isAbsoluteProjectRoot('   ')).toBe(false);
    });
});

describe('projectRootProblem', () => {
    it('separates empty from not absolute', () => {
        expect(projectRootProblem('')).toBe('empty');
        expect(projectRootProblem('   ')).toBe('empty');
        expect(projectRootProblem('app')).toBe('not_absolute');
        expect(projectRootProblem('/app')).toBeNull();
    });
});

describe('formatRegisteredAt', () => {
    it('formats a valid timestamp for the locale', () => {
        expect(formatRegisteredAt('2026-01-01T00:00:00.000Z', 'en')).toBe(
            new Date('2026-01-01T00:00:00.000Z').toLocaleString('en'),
        );
    });

    it('keeps an unparseable value visible instead of showing a wrong date', () => {
        expect(formatRegisteredAt('not-a-date', 'en')).toBe('not-a-date');
        expect(formatRegisteredAt('', 'en')).toBe('—');
    });
});

describe('isSelectedProjectAvailable', () => {
    const projects = [
        { id: 1, name: 'demo', root: '/work/demo', createdAt: '', updatedAt: '' },
    ];

    it('keeps a selection whose project is still listed', () => {
        expect(isSelectedProjectAvailable(projects, 1)).toBe(true);
    });

    it('drops a selection whose project disappeared or was never selected', () => {
        expect(isSelectedProjectAvailable(projects, 2)).toBe(false);
        expect(isSelectedProjectAvailable([], 1)).toBe(false);
        expect(isSelectedProjectAvailable(projects, null)).toBe(false);
    });
});

describe('PROJECT_HISTORY_LIMIT', () => {
    it('stays a small inspection window', () => {
        // The panel shows a compact list, not the full history table.
        expect(PROJECT_HISTORY_LIMIT).toBe(5);
    });
});
