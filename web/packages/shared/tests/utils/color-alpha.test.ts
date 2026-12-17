// hexToAlpha: the alpha byte of a #rrggbbaa colour as 0 to 1; any colour without one is opaque.
import { describe, expect, it } from 'vitest';

import { hexToAlpha } from '../../src/utils/color';

describe('hexToAlpha', () => {
    it('reads the alpha byte of #rrggbbaa', () => {
        expect(hexToAlpha('#000000bf')).toBeCloseTo(191 / 255);
        expect(hexToAlpha('#ffffff00')).toBe(0);
        expect(hexToAlpha('#ffffffff')).toBe(1);
    });

    it('is opaque for a colour without an alpha byte', () => {
        expect(hexToAlpha('#ffffff')).toBe(1);
        expect(hexToAlpha('#fff')).toBe(1);
    });

    it('ignores surrounding spaces, as hexToRgb does', () => {
        expect(hexToAlpha('  #00000080 ')).toBeCloseTo(128 / 255);
    });

    it('is opaque for text that is not a colour', () => {
        expect(hexToAlpha('red')).toBe(1);
        expect(hexToAlpha('#zzzzzzzz')).toBe(1);
        expect(hexToAlpha('')).toBe(1);
    });
});
