// The focus index for menu navigation keys: arrows step and wrap, Home and End jump to the ends.
import { describe, expect, it } from 'vitest';

import { isMenuNavKey, menuFocusIndex } from '../src/menu-focus';

describe('isMenuNavKey', () => {
    it('is true for the four list keys only', () => {
        for (const key of ['ArrowDown', 'ArrowUp', 'Home', 'End']) {
            expect(isMenuNavKey(key)).toBe(true);
        }
        expect(isMenuNavKey('Escape')).toBe(false);
        expect(isMenuNavKey('a')).toBe(false);
    });
});

describe('menuFocusIndex', () => {
    it('steps down one item and wraps from the last to the first', () => {
        expect(menuFocusIndex('ArrowDown', 1, 4)).toBe(2);
        expect(menuFocusIndex('ArrowDown', 3, 4)).toBe(0);
    });

    it('steps up one item and wraps from the first to the last', () => {
        expect(menuFocusIndex('ArrowUp', 2, 4)).toBe(1);
        expect(menuFocusIndex('ArrowUp', 0, 4)).toBe(3);
    });

    it('jumps to the first item with Home and the last with End', () => {
        expect(menuFocusIndex('Home', 2, 4)).toBe(0);
        expect(menuFocusIndex('End', 1, 4)).toBe(3);
    });

    it('returns -1 for an empty list', () => {
        expect(menuFocusIndex('ArrowDown', -1, 0)).toBe(-1);
        expect(menuFocusIndex('End', -1, 0)).toBe(-1);
    });
});
