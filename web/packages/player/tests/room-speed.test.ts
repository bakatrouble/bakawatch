import { describe, expect, it } from 'vitest';

import { roomRateFrame } from '../src/room-speed';

describe('roomRateFrame rate bounds', () => {
    it('keeps rates inside the 0.25 to 3 server bounds unchanged', () => {
        expect(roomRateFrame('room-a', 1.5).playbackRate).toBe(1.5);
        expect(roomRateFrame('room-a', 0.25).playbackRate).toBe(0.25);
        expect(roomRateFrame('room-a', 3).playbackRate).toBe(3);
    });

    it('clamps rates outside the bounds', () => {
        expect(roomRateFrame('room-a', 0).playbackRate).toBe(0.25);
        expect(roomRateFrame('room-a', -1).playbackRate).toBe(0.25);
        expect(roomRateFrame('room-a', 4).playbackRate).toBe(3);
        expect(roomRateFrame('room-a', Number.POSITIVE_INFINITY).playbackRate).toBe(3);
        expect(roomRateFrame('room-a', Number.NEGATIVE_INFINITY).playbackRate).toBe(0.25);
    });
});

describe('roomRateFrame', () => {
    it('builds a playback:rate frame for the room', () => {
        expect(roomRateFrame('room-a', 1.5)).toEqual({
            playbackRate: 1.5,
            roomId: 'room-a',
            type: 'playback:rate',
        });
    });

    it('sends the clamped rate', () => {
        expect(roomRateFrame('room-a', 8).playbackRate).toBe(3);
    });
});
