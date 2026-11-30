import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick, ref } from 'vue';

import { useBottomSheet } from '../../src/composables/useBottomSheet';

// Full sheet height in px. The browser shrinks the rendered sheet by the pull,
// so the stub's offsetHeight is the full height minus the pull.
const FULL_HEIGHT = 500;

type Sheet = ReturnType<typeof useBottomSheet>;

beforeEach(() => {
    // The handle's pointerdown checks `target instanceof Element`.
    vi.stubGlobal(
        'Element',
        class {
            readonly nodeType = 1;
        },
    );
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
    const sheet = useBottomSheet({ bodyEl, collapsed, enabled, layoutEl, sheetEl });
    const pulled = (): number => parseFloat(sheet.layoutStyle.value['--sheet-drag']);
    sheetEl.value = {
        get offsetHeight() {
            return FULL_HEIGHT - pulled();
        },
    } as unknown as HTMLElement;
    return { collapsed, sheet };
}

function pointer(clientY: number, timeStamp: number): PointerEvent {
    return {
        clientY,
        currentTarget: { setPointerCapture: () => undefined },
        pointerId: 1,
        timeStamp,
    } as unknown as PointerEvent;
}

interface BodyStub {
    scrollTop: number;
    handlers: Record<string, (event: unknown) => void>;
    addEventListener: (type: string, fn: (event: unknown) => void) => void;
    removeEventListener: () => void;
}

function bodyStub(scrollTop: number): BodyStub {
    const handlers: Record<string, (event: unknown) => void> = {};
    return {
        addEventListener: (type, fn) => {
            handlers[type] = fn;
        },
        handlers,
        removeEventListener: () => undefined,
        scrollTop,
    };
}

function touch(clientY: number, timeStamp: number) {
    return { preventDefault: () => undefined, timeStamp, touches: [{ clientY }] };
}

// The first downward move at the top arms the drag at y=10 (t=1); the
// distance is then measured from there, over one second.
function swipeDown(body: BodyStub, distance: number): void {
    body.handlers.touchstart?.(touch(0, 0));
    body.handlers.touchmove?.(touch(10, 1));
    body.handlers.touchmove?.(touch(10 + distance, 1001));
    body.handlers.touchend?.({});
}

function pillDown(sheet: Sheet, fromY: number, timeStamp = 0): void {
    sheet.pill.pointerdown(pointer(fromY, timeStamp));
}

async function pillDrag(sheet: Sheet, toY: number, timeStamp = 1000): Promise<void> {
    pillDown(sheet, 500, 0);
    sheet.pill.pointermove(pointer(toY, timeStamp));
    await nextTick();
    sheet.pill.pointerup();
}

async function pillPartialDown(sheet: Sheet): Promise<void> {
    pillDown(sheet, 500, 0);
    sheet.pill.pointermove(pointer(450, 100));
    await nextTick();
    sheet.pill.pointermove(pointer(460, 110));
    await nextTick();
    sheet.pill.pointerup();
}

// Stub elements: the sheet is 400px tall; the layout records the pose it is
// read at (the start of the slide is committed before the layout is read).
function setup() {
    const collapsed = ref(true);
    const enabled = ref(true);
    const poses: { offset: number; dragging: boolean }[] = [];
    const sheetEl = ref({ offsetHeight: 400 } as unknown as HTMLElement);
    const layoutEl = ref({
        getBoundingClientRect: () => {
            poses.push({
                dragging: sheet.dragging.value,
                offset: parseFloat(sheet.layoutStyle.value['--sheet-drag']),
            });
            return {} as DOMRect;
        },
    } as unknown as HTMLElement);
    const bodyEl = ref<HTMLElement | null>(null);
    const sheet = useBottomSheet({ bodyEl, collapsed, enabled, layoutEl, sheetEl });
    return { collapsed, poses, sheet };
}

async function settle(): Promise<void> {
    for (let index = 0; index < 4; index += 1) {
        await Promise.resolve();
    }
}

interface HandleDragOptions {
    fromY: number;
    ms: number;
    sheet: Sheet;
    toY: number;
}

// Presses the handle at fromY (t=0), moves to toY at ms, then releases.
function handleDrag({ fromY, ms, sheet, toY }: HandleDragOptions): void {
    sheet.grab.pointerdown(pointer(fromY, 0));
    sheet.grab.pointermove(pointer(toY, ms));
    sheet.grab.pointerup();
}

describe('dragging the handle down closes the open sheet', () => {
    it('keeps the sheet open when released without moving', () => {
        const { sheet, collapsed } = sheetFor();
        handleDrag({ fromY: 100, ms: 10, sheet, toY: 100 });
        expect(collapsed.value).toBe(false);
        expect(sheet.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });
    });

    it('keeps a short slow drag open just under 40% of the height, and closes at 40%', () => {
        const short = sheetFor();
        handleDrag({ fromY: 0, ms: 1000, sheet: short.sheet, toY: 199 });
        expect(short.collapsed.value).toBe(false);
        expect(short.sheet.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });

        const edge = sheetFor();
        handleDrag({ fromY: 0, ms: 1000, sheet: edge.sheet, toY: 200 });
        expect(edge.collapsed.value).toBe(true);
    });

    it('closes a short drag flicked faster than 0.5 px/ms, and keeps one at exactly 0.5', () => {
        const flick = sheetFor();
        handleDrag({ fromY: 0, ms: 50, sheet: flick.sheet, toY: 26 });
        expect(flick.collapsed.value).toBe(true);

        const slow = sheetFor();
        handleDrag({ fromY: 0, ms: 50, sheet: slow.sheet, toY: 25 });
        expect(slow.collapsed.value).toBe(false);
    });

    it('never closes on an upward flick', () => {
        const { sheet, collapsed } = sheetFor();
        handleDrag({ fromY: 300, ms: 50, sheet, toY: 200 });
        expect(collapsed.value).toBe(false);
    });
});

describe('swiping the content closes the sheet from the top only', () => {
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
        await pillDrag(opened.sheet, 300);
        expect(opened.collapsed.value).toBe(false);
        expect(opened.sheet.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });

        const short = sheetFor({ collapsed: true });
        await pillDrag(short.sheet, 301);
        expect(short.collapsed.value).toBe(true);
    });

    it('a flick up opens a short pull; a flick at exactly 0.5 px/ms does not', async () => {
        const slow = sheetFor({ collapsed: true });
        await pillDrag(slow.sheet, 450, 100);
        expect(slow.collapsed.value).toBe(true);

        const fast = sheetFor({ collapsed: true });
        await pillDrag(fast.sheet, 449, 100);
        expect(fast.collapsed.value).toBe(false);
    });

    it('a drag down never opens the closed sheet, even after a partial pull', async () => {
        const { sheet, collapsed } = sheetFor({ collapsed: true });
        await pillDrag(sheet, 540, 100);
        expect(collapsed.value).toBe(true);

        // Pulled 50 px up, then a fast move back down: a downward flick.
        const pulled = sheetFor({ collapsed: true });
        await pillPartialDown(pulled.sheet);
        expect(pulled.collapsed.value).toBe(true);
    });
});

describe('pill tap opens the sheet with the slide-up', () => {
    it('starts pulled down by the full sheet height, then animates to open', async () => {
        const { collapsed, poses, sheet } = setup();
        sheet.pillClick(() => {
            collapsed.value = false;
        });
        expect(collapsed.value).toBe(false);
        await settle();
        expect(poses).toEqual([{ dragging: true, offset: 400 }]);
        expect(sheet.dragging.value).toBe(false);
        expect(sheet.layoutStyle.value).toEqual({ '--sheet-drag': '0px' });
    });

    it('opens at once off the sheet layout', async () => {
        const { collapsed, poses, sheet } = setup();
        const enabled = ref(false);
        const other = useBottomSheet({
            bodyEl: ref<HTMLElement | null>(null),
            collapsed,
            enabled,
            layoutEl: ref<HTMLElement | null>(null),
            sheetEl: ref<HTMLElement | null>(null),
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
