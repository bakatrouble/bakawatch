import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick, ref } from 'vue';
import { useBottomSheet } from '../../src/composables/useBottomSheet';

// Full sheet height in px. The browser shrinks the rendered sheet by the pull,
// so the stub's offsetHeight is the full height minus the pull.
const FULL_HEIGHT = 500;

type Sheet = ReturnType<typeof useBottomSheet>;

beforeEach(() => {
    // The handle's pointerdown checks `target instanceof Element`.
    vi.stubGlobal('Element', class {});
});

afterEach(() => {
    vi.unstubAllGlobals();
});

function sheetFor(options: { collapsed?: boolean; body?: unknown } = {}) {
    const collapsed = ref(options.collapsed ?? false);
    const enabled = ref(true);
    const layoutEl = ref<HTMLElement | null>(null);
    const sheetEl = ref<HTMLElement | null>(null);
    const bodyEl = ref<HTMLElement | null>((options.body ?? null) as HTMLElement | null);
    const sheet = useBottomSheet({ sheetEl, layoutEl, bodyEl, enabled, collapsed });
    const pulled = (): number => parseFloat(sheet.layoutStyle.value['--sheet-drag']);
    sheetEl.value = {
        get offsetHeight() {
            return FULL_HEIGHT - pulled();
        },
    } as unknown as HTMLElement;
    return { sheet, collapsed };
}

function pointer(clientY: number, timeStamp: number): PointerEvent {
    return {
        clientY,
        timeStamp,
        pointerId: 1,
        currentTarget: { setPointerCapture: () => undefined },
    } as unknown as PointerEvent;
}

// Presses the handle at fromY (t=0), moves to toY at ms, then releases.
function handleDrag(sheet: Sheet, fromY: number, toY: number, ms: number): void {
    sheet.grab.pointerdown(pointer(fromY, 0));
    sheet.grab.pointermove(pointer(toY, ms));
    sheet.grab.pointerup();
}

describe('dragging the handle down closes the open sheet', () => {
    it('keeps the sheet open when released without moving', () => {
        const { sheet, collapsed } = sheetFor();
        handleDrag(sheet, 100, 100, 10);
        expect(collapsed.value).toBe(false);
        expect(sheet.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });
    });

    it('keeps a short slow drag open just under 40% of the height, and closes at 40%', () => {
        const short = sheetFor();
        handleDrag(short.sheet, 0, 199, 1000);
        expect(short.collapsed.value).toBe(false);
        expect(short.sheet.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });

        const edge = sheetFor();
        handleDrag(edge.sheet, 0, 200, 1000);
        expect(edge.collapsed.value).toBe(true);
    });

    it('closes a short drag flicked faster than 0.5 px/ms, and keeps one at exactly 0.5', () => {
        const flick = sheetFor();
        handleDrag(flick.sheet, 0, 26, 50);
        expect(flick.collapsed.value).toBe(true);

        const slow = sheetFor();
        handleDrag(slow.sheet, 0, 25, 50);
        expect(slow.collapsed.value).toBe(false);
    });

    it('never closes on an upward flick', () => {
        const { sheet, collapsed } = sheetFor();
        handleDrag(sheet, 300, 200, 50);
        expect(collapsed.value).toBe(false);
    });
});

describe('swiping the content closes the sheet from the top only', () => {
    interface BodyStub {
        scrollTop: number;
        handlers: Record<string, (event: unknown) => void>;
        addEventListener: (type: string, fn: (event: unknown) => void) => void;
        removeEventListener: () => void;
    }

    function bodyStub(scrollTop: number): BodyStub {
        const handlers: Record<string, (event: unknown) => void> = {};
        return {
            scrollTop,
            handlers,
            addEventListener: (type, fn) => {
                handlers[type] = fn;
            },
            removeEventListener: () => undefined,
        };
    }

    function touch(clientY: number, timeStamp: number) {
        return { touches: [{ clientY }], timeStamp, preventDefault: () => undefined };
    }

    // The first downward move at the top arms the drag at y=10 (t=1); the
    // distance is then measured from there, over one second.
    function swipeDown(body: BodyStub, distance: number): void {
        body.handlers.touchstart?.(touch(0, 0));
        body.handlers.touchmove?.(touch(10, 1));
        body.handlers.touchmove?.(touch(10 + distance, 1001));
        body.handlers.touchend?.({});
    }

    it('closes at 40% of the height and keeps a shorter swipe open', () => {
        const short = bodyStub(0);
        const shortSheet = sheetFor({ body: short });
        swipeDown(short, 199);
        expect(shortSheet.collapsed.value).toBe(false);

        const edge = bodyStub(0);
        const edgeSheet = sheetFor({ body: edge });
        swipeDown(edge, 200);
        expect(edgeSheet.collapsed.value).toBe(true);
    });

    it('does not swipe the sheet when the body is scrolled off the top', () => {
        const body = bodyStub(40);
        const { collapsed } = sheetFor({ body });
        swipeDown(body, 300);
        expect(collapsed.value).toBe(false);
    });
});

describe('pulling the closed sheet up from its pill', () => {
    function pillDown(sheet: Sheet, fromY: number, t = 0): void {
        sheet.pill.pointerdown(pointer(fromY, t));
    }

    it('a drag up of 7 px is a tap; 8 px starts following the finger, and a short pull snaps back', async () => {
        const { sheet, collapsed } = sheetFor({ collapsed: true });
        pillDown(sheet, 500, 0);
        sheet.pill.pointermove(pointer(493, 10));
        await nextTick();
        expect(collapsed.value).toBe(true);

        sheet.pill.pointermove(pointer(492, 20));
        await nextTick();
        expect(collapsed.value).toBe(false);

        sheet.pill.pointerup();
        expect(collapsed.value).toBe(true);
    });

    it('opens once pulled up 200 px, and snaps back closed at 199 px', async () => {
        const opened = sheetFor({ collapsed: true });
        pillDown(opened.sheet, 500, 0);
        opened.sheet.pill.pointermove(pointer(300, 1000));
        await nextTick();
        opened.sheet.pill.pointerup();
        expect(opened.collapsed.value).toBe(false);
        expect(opened.sheet.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });

        const short = sheetFor({ collapsed: true });
        pillDown(short.sheet, 500, 0);
        short.sheet.pill.pointermove(pointer(301, 1000));
        await nextTick();
        short.sheet.pill.pointerup();
        expect(short.collapsed.value).toBe(true);
    });

    it('a flick up opens a short pull; a flick at exactly 0.5 px/ms does not', async () => {
        const slow = sheetFor({ collapsed: true });
        pillDown(slow.sheet, 500, 0);
        slow.sheet.pill.pointermove(pointer(450, 100));
        await nextTick();
        slow.sheet.pill.pointerup();
        expect(slow.collapsed.value).toBe(true);

        const fast = sheetFor({ collapsed: true });
        pillDown(fast.sheet, 500, 0);
        fast.sheet.pill.pointermove(pointer(449, 100));
        await nextTick();
        fast.sheet.pill.pointerup();
        expect(fast.collapsed.value).toBe(false);
    });

    it('a drag down never opens the closed sheet, even after a partial pull', async () => {
        const { sheet, collapsed } = sheetFor({ collapsed: true });
        pillDown(sheet, 500, 0);
        sheet.pill.pointermove(pointer(540, 100));
        await nextTick();
        sheet.pill.pointerup();
        expect(collapsed.value).toBe(true);

        // Pulled 50 px up, then a fast move back down: a downward flick.
        const pulled = sheetFor({ collapsed: true });
        pillDown(pulled.sheet, 500, 0);
        pulled.sheet.pill.pointermove(pointer(450, 100));
        await nextTick();
        pulled.sheet.pill.pointermove(pointer(460, 110));
        await nextTick();
        pulled.sheet.pill.pointerup();
        expect(pulled.collapsed.value).toBe(true);
    });
});

describe('pill tap opens the sheet with the slide-up', () => {
    // Stub elements: the sheet is 400px tall; the layout records the pose it
    // is read at (the start of the slide is committed before the layout is read).
    function setup() {
        const collapsed = ref(true);
        const enabled = ref(true);
        const poses: { offset: number; dragging: boolean }[] = [];
        const sheetEl = ref({ offsetHeight: 400 } as unknown as HTMLElement);
        const layoutEl = ref({
            getBoundingClientRect: () => {
                poses.push({
                    offset: parseFloat(sheet.layoutStyle.value['--sheet-drag']),
                    dragging: sheet.dragging.value,
                });
                return {} as DOMRect;
            },
        } as unknown as HTMLElement);
        const bodyEl = ref<HTMLElement | null>(null);
        const sheet = useBottomSheet({ sheetEl, layoutEl, bodyEl, enabled, collapsed });
        return { collapsed, poses, sheet };
    }

    async function settle(): Promise<void> {
        for (let i = 0; i < 4; i += 1) {
            await Promise.resolve();
        }
    }

    it('starts pulled down by the full sheet height, then animates to open', async () => {
        const { collapsed, poses, sheet } = setup();
        sheet.pillClick(() => {
            collapsed.value = false;
        });
        expect(collapsed.value).toBe(false);
        await settle();
        expect(poses).toEqual([{ offset: 400, dragging: true }]);
        expect(sheet.dragging.value).toBe(false);
        expect(sheet.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });
    });

    it('opens at once off the sheet layout', async () => {
        const { collapsed, poses, sheet } = setup();
        const enabled = ref(false);
        const other = useBottomSheet({
            sheetEl: ref(null),
            layoutEl: ref(null),
            bodyEl: ref(null),
            enabled,
            collapsed,
        });
        other.pillClick(() => {
            collapsed.value = false;
        });
        await settle();
        expect(collapsed.value).toBe(false);
        expect(other.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });
        expect(poses).toEqual([]);
        expect(sheet.dragging.value).toBe(false);
    });
});
