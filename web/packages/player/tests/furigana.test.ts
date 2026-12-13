import { describe, expect, it } from 'vitest';

import { furiganaPieces } from '../src/furigana';

// A reader that finds one run at a fixed place, as the helper's reader does for 来ない.
const reader = {
    find: () => [{ at: 2, length: 1, reading: 'こ', salt: 5 }],
    saltOf: () => 0,
} as const;

describe('furiganaPieces', () => {
    it('keeps the text whole without a reader', () => {
        expect(furiganaPieces('来ない', undefined)).toEqual([{ salt: 0, text: '来ない' }]);
    });

    it('splits the text around the runs the reader finds', () => {
        expect(furiganaPieces('ab来cd', reader)).toEqual([
            { salt: 0, text: 'ab' },
            { salt: 5, text: '来' },
            { salt: 0, text: 'cd' },
        ]);
    });

    it('keeps the empty text as one plain piece', () => {
        expect(furiganaPieces('', reader)).toEqual([{ salt: 0, text: '' }]);
    });
});
