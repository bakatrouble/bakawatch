import { beforeEach, describe, expect, it, vi } from 'vitest';

import { useSidebarCollapsed } from '../../src/composables/useSidebarCollapsed';

// vueuse reads the window when it is imported, so the stub is installed first.
// It provides a map-backed localStorage and a matchMedia whose answer the test
// sets (the viewport width check).
const env = vi.hoisted(() => {
    const map = new Map<string, string>();
    const local = {
        clear: () => map.clear(),
        getItem: (key: string) => map.get(key) ?? null,
        key: () => null,
        get length() {
            return map.size;
        },
        removeItem: (key: string) => {
            map.delete(key);
        },
        setItem: (key: string, value: string) => {
            map.set(key, value);
        },
    };
    const viewport = { wide: false };
    Object.assign(globalThis, {
        document: { createElement: () => ({ style: {} }) },
        window: {
            localStorage: local,
            matchMedia: (query: string) => ({
                addEventListener: () => undefined,
                matches: viewport.wide,
                media: query,
                removeEventListener: () => undefined,
            }),
        },
    });
    return { map, viewport };
});

const KEY = 'bakawatch.room.sidebar';

function setViewport(wide: boolean): void {
    env.viewport.wide = wide;
}

describe('useSidebarCollapsed', () => {
    beforeEach(() => {
        env.map.clear();
        setViewport(false);
    });

    it('writes the open and collapsed states under the sidebar key', () => {
        setViewport(true);
        const sidebar = useSidebarCollapsed();
        // Nothing is written until the user changes the state.
        expect(env.map.has(KEY)).toBe(false);
        sidebar.toggleSidebar();
        expect(env.map.get(KEY)).toBe('collapsed');
        sidebar.toggleSidebar();
        expect(env.map.get(KEY)).toBe('open');
    });

    it('expanding a collapsed sidebar stores open; expanding an open one writes nothing', () => {
        setViewport(false);
        const sidebar = useSidebarCollapsed();
        expect(sidebar.sidebarCollapsed.value).toBe(true);
        sidebar.expandSidebar();
        expect(sidebar.sidebarCollapsed.value).toBe(false);
        expect(env.map.get(KEY)).toBe('open');
        env.map.set(KEY, 'marker');
        sidebar.expandSidebar();
        expect(env.map.get(KEY)).toBe('marker');
    });

    it("restores a stored 'open' value on either viewport", () => {
        for (const wide of [true, false]) {
            env.map.set(KEY, 'open');
            setViewport(wide);
            expect(useSidebarCollapsed().sidebarCollapsed.value).toBe(false);
        }
    });

    it("restores a stored 'collapsed' value on either viewport", () => {
        for (const wide of [true, false]) {
            env.map.set(KEY, 'collapsed');
            setViewport(wide);
            expect(useSidebarCollapsed().sidebarCollapsed.value).toBe(true);
        }
    });

    it('falls back to the viewport default when nothing is stored', () => {
        setViewport(true);
        expect(useSidebarCollapsed().sidebarCollapsed.value).toBe(false);
        setViewport(false);
        expect(useSidebarCollapsed().sidebarCollapsed.value).toBe(true);
    });

    it('falls back to the viewport default for a bad stored value', () => {
        for (const bad of ['banana', '', 'OPEN']) {
            env.map.set(KEY, bad);
            setViewport(true);
            expect(useSidebarCollapsed().sidebarCollapsed.value).toBe(false);
            setViewport(false);
            expect(useSidebarCollapsed().sidebarCollapsed.value).toBe(true);
        }
    });

    it('round-trips a toggle through storage on any viewport', () => {
        for (const wide of [true, false]) {
            env.map.clear();
            setViewport(wide);
            const first = useSidebarCollapsed();
            first.toggleSidebar();
            const expected = first.sidebarCollapsed.value;
            expect(useSidebarCollapsed().sidebarCollapsed.value).toBe(expected);
            first.toggleSidebar();
            expect(useSidebarCollapsed().sidebarCollapsed.value).toBe(!expected);
        }
    });
});
