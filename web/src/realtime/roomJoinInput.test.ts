import { describe, expect, it } from 'vitest';
import type { RoomJoinInput } from './ws';

describe('RoomJoinInput', () => {
    it('has no initialMediaUrl field (the server never read it)', () => {
        const join: RoomJoinInput = { roomId: 'room-1' };
        // @ts-expect-error SYNC-302: initialMediaUrl was removed from the join input.
        join.initialMediaUrl = 'https://example.com/a.mp4';
        expect(join.roomId).toBe('room-1');
    });
});
