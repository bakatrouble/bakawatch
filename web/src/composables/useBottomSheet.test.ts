import { describe, expect, it } from 'vitest';
import { SHEET_CLOSE_FRACTION, SHEET_FLICK_PX_PER_MS, shouldCloseSheet } from './useBottomSheet';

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
