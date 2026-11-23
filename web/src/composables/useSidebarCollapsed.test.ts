import { describe, expect, it } from 'vitest';
import {
    resolveSidebarCollapsed,
    SIDEBAR_STORAGE_KEY,
    serializeSidebarState,
} from './useSidebarCollapsed';

describe('sidebar persistence', () => {
    it('uses the bakawatch.room.sidebar storage key', () => {
        expect(SIDEBAR_STORAGE_KEY).toBe('bakawatch.room.sidebar');
    });

    it('serializes collapsed state to stored values', () => {
        expect(serializeSidebarState(true)).toBe('collapsed');
        expect(serializeSidebarState(false)).toBe('open');
    });

    it("reads back a stored 'open' value on any viewport", () => {
        expect(resolveSidebarCollapsed('open', true)).toBe(false);
        expect(resolveSidebarCollapsed('open', false)).toBe(false);
    });

    it("reads back a stored 'collapsed' value on any viewport", () => {
        expect(resolveSidebarCollapsed('collapsed', true)).toBe(true);
        expect(resolveSidebarCollapsed('collapsed', false)).toBe(true);
    });

    it('falls back to the viewport default when nothing is stored', () => {
        expect(resolveSidebarCollapsed(null, true)).toBe(false);
        expect(resolveSidebarCollapsed(null, false)).toBe(true);
    });

    it('falls back to the viewport default for a bad stored value', () => {
        expect(resolveSidebarCollapsed('banana', true)).toBe(false);
        expect(resolveSidebarCollapsed('banana', false)).toBe(true);
        expect(resolveSidebarCollapsed('', true)).toBe(false);
        expect(resolveSidebarCollapsed('OPEN', false)).toBe(true);
    });

    it('round-trips through the stored format on any viewport', () => {
        for (const collapsed of [true, false]) {
            const stored = serializeSidebarState(collapsed);
            expect(['open', 'collapsed']).toContain(stored);
            expect(resolveSidebarCollapsed(stored, true)).toBe(collapsed);
            expect(resolveSidebarCollapsed(stored, false)).toBe(collapsed);
        }
    });
});
