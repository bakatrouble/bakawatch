import { describe, expect, it } from 'vitest';
import { ref } from 'vue';
import {
    SHEET_CLOSE_FRACTION,
    SHEET_FLICK_PX_PER_MS,
    shouldCloseSheet,
    shouldOpenSheet,
    useBottomSheet,
} from './useBottomSheet';

describe('shouldCloseSheet', () => {
    const height = 500;

    it('keeps the sheet open when it was not dragged down', () => {
        expect(shouldCloseSheet({ offset: 0, height, velocity: 2 })).toBe(false);
    });

    it('keeps a short slow drag open', () => {
        expect(
            shouldCloseSheet({ offset: height * SHEET_CLOSE_FRACTION - 1, height, velocity: 0 }),
        ).toBe(false);
    });

    it('closes once the drag passes the distance threshold', () => {
        expect(
            shouldCloseSheet({ offset: height * SHEET_CLOSE_FRACTION, height, velocity: 0 }),
        ).toBe(true);
    });

    it('closes a short drag that is flicked downward', () => {
        expect(
            shouldCloseSheet({ offset: 40, height, velocity: SHEET_FLICK_PX_PER_MS + 0.01 }),
        ).toBe(true);
    });

    it('keeps a short drag open when the flick is not fast enough', () => {
        expect(shouldCloseSheet({ offset: 40, height, velocity: SHEET_FLICK_PX_PER_MS })).toBe(
            false,
        );
    });

    it('never closes on an upward flick', () => {
        expect(shouldCloseSheet({ offset: 40, height, velocity: -3 })).toBe(false);
    });
});

describe('shouldOpenSheet', () => {
    const height = 500;
    // offset is how far the sheet is still pulled down from its open position.
    const openEdge = height * (1 - SHEET_CLOSE_FRACTION);

    it('opens once the pill drag has pulled the sheet up far enough', () => {
        expect(shouldOpenSheet({ offset: openEdge, height, velocity: 0 })).toBe(true);
        expect(shouldOpenSheet({ offset: 0, height, velocity: 0 })).toBe(true);
    });

    it('keeps a short pill drag closed', () => {
        expect(shouldOpenSheet({ offset: openEdge + 1, height, velocity: 0 })).toBe(false);
    });

    it('opens a short pill drag that is flicked upward', () => {
        expect(
            shouldOpenSheet({ offset: height, velocity: -(SHEET_FLICK_PX_PER_MS + 0.01), height }),
        ).toBe(true);
    });

    it('never opens on a downward flick', () => {
        expect(shouldOpenSheet({ offset: openEdge + 1, height, velocity: 3 })).toBe(false);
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
