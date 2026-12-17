import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ref, shallowRef } from 'vue';

import { useBottomSheet } from '../../src/composables/useBottomSheet';

// The close animates the layout element's --sheet-drag, then collapses the sheet. These tests
// end (or never end) that animation by hand: the element records its listeners so a test can
// fire the transition events itself.
interface LayoutStub {
    el: HTMLElement;
    fire: (type: 'transitionend' | 'transitioncancel') => void;
    listenerCount: (type: string) => number;
}

function layoutStub(): LayoutStub {
    const listeners: Record<string, ((event: unknown) => void)[]> = {};
    const el = {
        addEventListener: (type: string, fn: (event: unknown) => void) => {
            listeners[type] = [...(listeners[type] ?? []), fn];
        },
        getBoundingClientRect: () => ({}),
        removeEventListener: (type: string, fn: (event: unknown) => void) => {
            listeners[type] = (listeners[type] ?? []).filter((listener) => listener !== fn);
        },
    } as unknown as HTMLElement;
    return {
        el,
        fire: (type) => {
            for (const fn of listeners[type] ?? []) {
                fn({ propertyName: '--sheet-drag', target: el });
            }
        },
        listenerCount: (type) => (listeners[type] ?? []).length,
    };
}

function openSheet() {
    const layout = layoutStub();
    const collapsed = ref(false);
    const sheet = useBottomSheet({
        bodyEl: ref<HTMLElement | null>(null),
        collapsed,
        enabled: ref(true),
        // shallowRef: a ref would proxy the stub, and the event target would not match it.
        layoutEl: shallowRef<HTMLElement | null>(layout.el),
        sheetEl: ref({ offsetHeight: 400 } as unknown as HTMLElement),
    });
    return { collapsed, layout, sheet };
}

beforeEach(() => {
    vi.useFakeTimers();
});

afterEach(() => {
    vi.useRealTimers();
});

describe('the sheet close animation', () => {
    it('collapses when the --sheet-drag transition ends', () => {
        const { collapsed, layout, sheet } = openSheet();
        sheet.close();
        expect(collapsed.value).toBe(false);
        layout.fire('transitionend');
        expect(collapsed.value).toBe(true);
    });

    it('collapses when the transition is cancelled, so the sheet is not left closing', () => {
        const { collapsed, layout, sheet } = openSheet();
        sheet.close();
        layout.fire('transitioncancel');
        expect(collapsed.value).toBe(true);
    });

    it('collapses on a fallback timer when no transition event ever comes', () => {
        const { collapsed, sheet } = openSheet();
        sheet.close();
        vi.advanceTimersByTime(399);
        expect(collapsed.value).toBe(false);
        vi.advanceTimersByTime(1);
        expect(collapsed.value).toBe(true);
    });

    it('does nothing more when asked to close a sheet that is already collapsed', () => {
        const { collapsed, sheet } = openSheet();
        sheet.close();
        vi.advanceTimersByTime(400);
        expect(collapsed.value).toBe(true);
        // A second close on the same sheet has nothing to close: it stays collapsed.
        sheet.close();
        expect(collapsed.value).toBe(true);
    });

    it('removes its listeners once the close has finished, so the timer does not run twice', () => {
        const { collapsed, layout, sheet } = openSheet();
        sheet.close();
        layout.fire('transitionend');
        expect(collapsed.value).toBe(true);
        expect(layout.listenerCount('transitionend')).toBe(0);
        expect(layout.listenerCount('transitioncancel')).toBe(0);
        expect(vi.getTimerCount()).toBe(0);
    });
});
