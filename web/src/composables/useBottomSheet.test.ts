import { describe, expect, it } from 'vitest';
import {
    SHEET_CLOSE_FRACTION,
    SHEET_FLICK_PX_PER_MS,
    shouldCloseSheet,
    shouldOpenSheet,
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
