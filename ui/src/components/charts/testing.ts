/**
 * Copyright (c) 2026 Ahmet Kiremitci.
 * Licensed under the Apache License, Version 2.0.
 *
 * File: testing.ts
 * Author: Ahmet Kiremitci
 * Description: jsdom sizing shims that let recharts render real geometry in tests
 */

/** Size handed to the responsive container while the shim is installed. */
export interface ChartTestEnvOptions {
    /** Reported width of the responsive container, in pixels. */
    width?: number;
    /** Reported height of the responsive container, in pixels. */
    height?: number;
}

const CONTAINER_CLASS = 'recharts-responsive-container';

/**
 * Gives recharts a measurable box inside jsdom.
 *
 * `ResponsiveContainer` measures itself with `ResizeObserver`, which jsdom does
 * not implement, and otherwise falls back to `clientWidth`/`clientHeight`, which
 * jsdom always reports as zero - either way the chart would render nothing and
 * every interaction test would be meaningless. This shim installs a no-op
 * observer and reports a fixed box for the container element only, so the chart
 * draws real axes, lines and bars at a stable size.
 *
 * Returns a restore function; call it from `afterEach` or `afterAll`.
 */
export function installChartTestEnv(options: ChartTestEnvOptions = {}): () => void {
    const width = options.width ?? 640;
    const height = options.height ?? 260;

    const widthDescriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientWidth');
    const heightDescriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight');
    const originalObserver = window.ResizeObserver;

    Object.defineProperty(HTMLElement.prototype, 'clientWidth', {
        configurable: true,
        get(this: HTMLElement) {
            if (this.classList.contains(CONTAINER_CLASS)) {
                return width;
            }
            return typeof widthDescriptor?.get === 'function' ? widthDescriptor.get.call(this) : 0;
        },
    });

    Object.defineProperty(HTMLElement.prototype, 'clientHeight', {
        configurable: true,
        get(this: HTMLElement) {
            if (this.classList.contains(CONTAINER_CLASS)) {
                return height;
            }
            return typeof heightDescriptor?.get === 'function' ? heightDescriptor.get.call(this) : 0;
        },
    });

    // recharts measures immediately when the container mounts, so the observer
    // only has to exist; the callback is intentionally never invoked.
    class MockResizeObserver implements ResizeObserver {
        constructor(_callback: ResizeObserverCallback) {}
        observe(_target: Element): void {}
        unobserve(_target: Element): void {}
        disconnect(): void {}
    }

    window.ResizeObserver = MockResizeObserver as unknown as typeof ResizeObserver;

    return () => {
        if (widthDescriptor) {
            Object.defineProperty(HTMLElement.prototype, 'clientWidth', widthDescriptor);
        }
        if (heightDescriptor) {
            Object.defineProperty(HTMLElement.prototype, 'clientHeight', heightDescriptor);
        }
        if (originalObserver) {
            window.ResizeObserver = originalObserver;
        } else {
            delete (window as { ResizeObserver?: unknown }).ResizeObserver;
        }
    };
}
