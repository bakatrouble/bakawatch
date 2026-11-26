import { describe, expect, it } from 'vitest';
import { clampRoomRate, roomRateFrame } from './room-speed';

describe('clampRoomRate', () => {
    it('keeps rates inside the server bounds unchanged', () => {
        expect(clampRoomRate(1.5)).toBe(1.5);
        expect(clampRoomRate(0.25)).toBe(0.25);
        expect(clampRoomRate(3)).toBe(3);
    });

    it('clamps rates outside the bounds', () => {
        expect(clampRoomRate(0)).toBe(0.25);
        expect(clampRoomRate(-1)).toBe(0.25);
        expect(clampRoomRate(4)).toBe(3);
    });
});

describe('roomRateFrame', () => {
    it('builds a playback:rate frame for the room', () => {
        expect(roomRateFrame('room-a', 1.5)).toEqual({
            type: 'playback:rate',
            roomId: 'room-a',
            playbackRate: 1.5,
        });
    });

    it('sends the clamped rate', () => {
        expect(roomRateFrame('room-a', 8).playbackRate).toBe(3);
    });
});
