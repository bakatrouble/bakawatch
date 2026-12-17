import { describe, expect, it } from 'vitest';

import type { MyRoomRow } from '../../src/http/my-rooms';
import { currentlyPlaying, partitionRooms } from '../../src/utils/myRooms';

function row(roomId: string, permanent: boolean, name: string | null): MyRoomRow {
    return {
        createdAt: '1970-01-01T00:00:00Z',
        currentItem: name === null ? null : { name, thumbnailUrl: null },
        defaultJoinRole: 'guest',
        hasPassword: false,
        permanent,
        roomId,
        viewerCount: 0,
    };
}

describe('partitionRooms', () => {
    it('splits by permanence and preserves order', () => {
        const rooms = [row('p1', true, null), row('t1', false, null), row('p2', true, null)];
        const { permanent, temporary } = partitionRooms(rooms);
        expect(permanent.map((room) => room.roomId)).toEqual(['p1', 'p2']);
        expect(temporary.map((room) => room.roomId)).toEqual(['t1']);
    });

    it('handles empty and single-sided lists', () => {
        expect(partitionRooms([])).toEqual({ permanent: [], temporary: [] });
        const onlyTemp = partitionRooms([row('t', false, null)]);
        expect(onlyTemp.permanent).toEqual([]);
        expect(onlyTemp.temporary).toHaveLength(1);
    });
});

describe('currentlyPlaying', () => {
    it('reads the current item name', () => {
        expect(currentlyPlaying(row('r', true, 'First video'))).toBe('First video');
    });

    it('returns null when nothing is queued', () => {
        expect(currentlyPlaying(row('r', true, null))).toBeNull();
    });

    it('returns null for a blank label', () => {
        expect(currentlyPlaying(row('r', true, '   '))).toBeNull();
    });
});
