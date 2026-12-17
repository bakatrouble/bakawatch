// Snap decisions after a bottom-sheet release: a pulled-down sheet closes past 40% of its
// height or on a fast downward flick; a closed sheet opens past 60% pulled up or on a fast
// upward flick.
import { describe, expect, it } from 'vitest';

import { shouldCloseSheet, shouldOpenSheet } from '../../src/composables/bottomSheetRelease';

const HEIGHT = 400;

describe('shouldCloseSheet', () => {
    it('keeps the sheet open when it is not pulled down', () => {
        expect(shouldCloseSheet({ height: HEIGHT, offset: 0, velocity: 1 })).toBe(false);
    });

    it('closes at 40% of the height', () => {
        expect(shouldCloseSheet({ height: HEIGHT, offset: 160, velocity: 0 })).toBe(true);
        expect(shouldCloseSheet({ height: HEIGHT, offset: 159, velocity: 0 })).toBe(false);
    });

    it('closes on a downward flick faster than 0.5 px/ms, whatever the distance', () => {
        expect(shouldCloseSheet({ height: HEIGHT, offset: 10, velocity: 0.6 })).toBe(true);
        expect(shouldCloseSheet({ height: HEIGHT, offset: 10, velocity: 0.5 })).toBe(false);
    });
});

describe('shouldOpenSheet', () => {
    it('opens at 60% pulled up, which is 240 px of offset for a 400 px sheet', () => {
        expect(shouldOpenSheet({ height: HEIGHT, offset: 240, velocity: 0 })).toBe(true);
        expect(shouldOpenSheet({ height: HEIGHT, offset: 241, velocity: 0 })).toBe(false);
    });

    it('opens on an upward flick faster than 0.5 px/ms, whatever the distance', () => {
        expect(shouldOpenSheet({ height: HEIGHT, offset: 350, velocity: -0.6 })).toBe(true);
        expect(shouldOpenSheet({ height: HEIGHT, offset: 350, velocity: -0.5 })).toBe(false);
    });
});
