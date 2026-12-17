// The reorder maths of a playlist drag: where the dragged row lands. Rows are 100 px tall,
// the first row (the current item) is pinned above the others.
import { describe, expect, it } from 'vitest';

import { countBefore, orderWithMove } from '../src/composables/playlistOrder';

const ORDER = ['A', 'B', 'C', 'D'];
const SPANS = new Map([
    ['A', { bottom: 100, top: 0 }],
    ['B', { bottom: 200, top: 100 }],
    ['C', { bottom: 300, top: 200 }],
    ['D', { bottom: 400, top: 300 }],
]);

// The dragged row is B (queued position 1); the others keep their order.
function countFor(centre: number): number {
    return countBefore({
        centre,
        current: 1,
        others: ['A', 'C', 'D'],
        queued: ORDER,
        spans: SPANS,
    });
}

describe('countBefore', () => {
    it('keeps the order while the centre stays inside the dragged row slot', () => {
        // Centre 150 is the middle of B's own slot: A is above (150 > 100) and C is not
        // yet passed (150 < 200).
        expect(countFor(150)).toBe(1);
    });

    it('moves a row below the dragged one once the centre passes its top edge', () => {
        // Centre 260: A is still before, and C (top 200) is passed.
        expect(countFor(260)).toBe(2);
    });

    it('keeps the row above before the dragged one only while the centre is below its bottom edge', () => {
        // At A's bottom edge (100) A is no longer before B; one px lower it is again.
        expect(countFor(100)).toBe(0);
        expect(countFor(101)).toBe(1);
    });

    it('counts nothing before the dragged row when its centre is above the first row', () => {
        // The drag keeps the centre below the first row's bottom edge (the rail clamp), so this
        // only pins the function's own rule.
        expect(countFor(50)).toBe(0);
    });

    it('ignores rows that have no measured span', () => {
        const count = countBefore({
            centre: 500,
            current: 1,
            others: ['A', 'Z'],
            queued: ['A', 'B', 'Z'],
            spans: new Map([['A', { bottom: 100, top: 0 }]]),
        });
        expect(count).toBe(1);
    });
});

describe('orderWithMove', () => {
    it('places the dragged row after the number of rows counted before it', () => {
        const others = ['A', 'C', 'D'];
        expect(orderWithMove(ORDER, 'B', others, 1)).toEqual(['A', 'B', 'C', 'D']);
        expect(orderWithMove(ORDER, 'B', others, 2)).toEqual(['A', 'C', 'B', 'D']);
        expect(orderWithMove(ORDER, 'B', others, 3)).toEqual(['A', 'C', 'D', 'B']);
    });

    it('puts the dragged row first only when nothing is counted before it', () => {
        expect(orderWithMove(ORDER, 'B', ['A', 'C', 'D'], 0)).toEqual(['B', 'A', 'C', 'D']);
    });

    it('moves a row down the list in one step from any position', () => {
        const order = ['A', 'B', 'C', 'D', 'E'];
        expect(orderWithMove(order, 'D', ['A', 'B', 'C', 'E'], 4)).toEqual([
            'A',
            'B',
            'C',
            'E',
            'D',
        ]);
    });

    it('does not change the list it was given', () => {
        const order = [...ORDER];
        orderWithMove(order, 'B', ['A', 'C', 'D'], 2);
        expect(order).toEqual(ORDER);
    });
});
