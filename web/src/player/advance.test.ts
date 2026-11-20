import { describe, expect, it } from 'vitest';
import { advanceTargetForEnded } from './advance';

const items = [{ id: 'a' }, { id: 'b' }, { id: 'c' }];

describe('advanceTargetForEnded', () => {
    it('targets the ended item when it is current and a next item exists', () => {
        expect(advanceTargetForEnded(items, 0, 'a')).toBe('a');
        expect(advanceTargetForEnded(items, 1, 'b')).toBe('b');
    });

    it('returns null for the last item (skip is disabled there)', () => {
        expect(advanceTargetForEnded(items, 2, 'c')).toBeNull();
        expect(advanceTargetForEnded([{ id: 'a' }], 0, 'a')).toBeNull();
    });

    it('returns null for a stale id (already advanced past)', () => {
        expect(advanceTargetForEnded(items, 1, 'a')).toBeNull();
        expect(advanceTargetForEnded(items, 0, 'b')).toBeNull();
        expect(advanceTargetForEnded(items, 0, 'missing')).toBeNull();
    });

    it('returns null for empty lists, blank ids, and out-of-range indexes', () => {
        expect(advanceTargetForEnded([], 0, 'a')).toBeNull();
        expect(advanceTargetForEnded(items, 0, '')).toBeNull();
        expect(advanceTargetForEnded(items, -1, 'a')).toBeNull();
        expect(advanceTargetForEnded(items, 3, 'c')).toBeNull();
    });
});
