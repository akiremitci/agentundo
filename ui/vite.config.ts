/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: vite.config.ts
 * Author: Ahmet Kiremitci
 * Description: Vite build, dev server and Vitest configuration for the UI
 */

import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig({
    plugins: [react()],
    // The Tauri dev shell attaches to this fixed port, so it must never move.
    server: {
        host: '127.0.0.1',
        port: 1420,
        strictPort: true,
    },
    build: {
        target: 'es2022',
        outDir: 'dist',
        emptyOutDir: true,
        // Production bundles must not ship source maps: they would expose the
        // full source tree inside the distributed desktop application.
        sourcemap: false,
    },
    test: {
        environment: 'jsdom',
        environmentOptions: {
            jsdom: {
                url: 'http://localhost/',
            },
        },
        setupFiles: ['./src/test/setup.ts'],
        include: ['src/**/*.test.{ts,tsx}'],
        restoreMocks: true,
    },
});
