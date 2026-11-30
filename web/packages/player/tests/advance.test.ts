import { describe, expect, it } from 'vitest';

import { advanceTargetForEnded } from '../src/advance';

const items = [{ id: 'a' }, { id: 'b' }, { id: 'c' }];

describe('advanceTargetForEnded', () => {
    it('targets the ended item when it is the head and a next item exists', () => {
        expect(advanceTargetForEnded(items, 'a')).toBe('a');
    });

    it('returns null for the last item (skip is disabled there)', () => {
        expect(advanceTargetForEnded([{ id: 'a' }], 'a')).toBeNull();
    });

    it('returns null for a stale id (already advanced past)', () => {
        expect(advanceTargetForEnded(items, 'b')).toBeNull();
        expect(advanceTargetForEnded(items, 'c')).toBeNull();
        expect(advanceTargetForEnded(items, 'missing')).toBeNull();
    });

    it('returns null for empty lists and blank ids', () => {
        expect(advanceTargetForEnded([], 'a')).toBeNull();
        expect(advanceTargetForEnded(items, '')).toBeNull();
    });
});
