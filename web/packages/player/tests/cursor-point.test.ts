import { describe, expect, it } from 'vitest';

import {
    fromNormalized,
    pictureRect,
    pointerOpacity,
    toNormalized,
    toRemotePointers,
} from '../src/cursor-point';

describe('pictureRect', () => {
    it('letterboxes a 16:9 picture in a square stage', () => {
        const rect = pictureRect(1000, 1000, 1600, 900);
        expect(rect.width).toBe(1000);
        expect(rect.height).toBe(562.5);
        expect(rect.left).toBe(0);
        expect(rect.top).toBeCloseTo(218.75, 9);
    });

    it('pillarboxes a 4:3 picture in a wide stage', () => {
        const rect = pictureRect(1600, 900, 400, 300);
        expect(rect.height).toBe(900);
        expect(rect.width).toBe(1200);
        expect(rect.left).toBe(200);
        expect(rect.top).toBe(0);
    });

    it('fills the stage when the video size is unknown', () => {
        expect(pictureRect(800, 450, 0, 0)).toEqual({ height: 450, left: 0, top: 0, width: 800 });
        expect(pictureRect(800, 450, Number.NaN, 300)).toEqual({
            height: 450,
            left: 0,
            top: 0,
            width: 800,
        });
    });
});

describe('toNormalized and fromNormalized', () => {
    const rect = pictureRect(1000, 1000, 1600, 900);

    it('maps stage pixels to the picture rect, not the stage', () => {
        // The picture's top-left corner sits at (0, 218.75) on the stage.
        expect(toNormalized(0, 218.75, rect)).toEqual({ x: 0, y: 0 });
        expect(toNormalized(500, 500, rect)).toEqual({ x: 0.5, y: 0.5 });
        expect(toNormalized(1000, 781.25, rect)).toEqual({ x: 1, y: 1 });
    });

    it('returns null outside the picture (letterbox bars)', () => {
        expect(toNormalized(500, 100, rect)).toBeNull();
        expect(toNormalized(500, 900, rect)).toBeNull();
        expect(toNormalized(-1, 500, rect)).toBeNull();
    });

    it('round-trips a normalized point through the same rect', () => {
        const point = { x: 0.25, y: 0.8 };
        const pixel = fromNormalized(point, rect);
        expect(pixel.left).toBe(250);
        expect(pixel.top).toBeCloseTo(218.75 + 0.8 * 562.5, 9);
        expect(toNormalized(pixel.left, pixel.top, rect)).toEqual({
            x: expect.closeTo(0.25, 9),
            y: expect.closeTo(0.8, 9),
        });
    });

    it('refuses a degenerate rect', () => {
        expect(toNormalized(1, 1, { height: 0, left: 0, top: 0, width: 0 })).toBeNull();
    });
});

describe('pointerOpacity', () => {
    const t0 = 10_000;

    // The server TTL is 3 s; the marker fades over the last 500 ms of it.
    it('is full while fresh and through the first part of the TTL', () => {
        expect(pointerOpacity(t0, t0)).toBe(1);
        expect(pointerOpacity(t0, t0 + 2500)).toBe(1);
    });

    it('fades linearly over the last half second', () => {
        expect(pointerOpacity(t0, t0 + 2750)).toBeCloseTo(0.5, 9);
    });

    it('is gone at and after the TTL', () => {
        expect(pointerOpacity(t0, t0 + 3000)).toBe(0);
        expect(pointerOpacity(t0, t0 + 3001)).toBe(0);
    });

    it('is still visible one millisecond before the fade ends', () => {
        expect(pointerOpacity(t0, t0 + 2999)).toBeCloseTo(1 / 500, 9);
    });

    it('reads a future timestamp as fresh', () => {
        expect(pointerOpacity(t0 + 5000, t0)).toBe(1);
    });
});

describe('toRemotePointers', () => {
    it('reads each valid entry keyed by user id', () => {
        expect(
            toRemotePointers({
                'user-1': { updatedAt: 42, x: 0.1, y: 0.9 },
                'user-2': { updatedAt: 43, x: 0, y: 1 },
            }),
        ).toEqual([
            { updatedAt: 42, userId: 'user-1', x: 0.1, y: 0.9 },
            { updatedAt: 43, userId: 'user-2', x: 0, y: 1 },
        ]);
    });

    it('drops malformed entries', () => {
        expect(
            toRemotePointers({
                bad_nan: { updatedAt: 1, x: Number.NaN, y: 0.5 },
                bad_range: { updatedAt: 1, x: 1.5, y: 0.5 },
                missing_time: { x: 0.5, y: 0.5 },
                not_object: 7,
                null_entry: null,
            }),
        ).toEqual([]);
    });

    it('reads absent or non-object frames as none', () => {
        expect(toRemotePointers(undefined)).toEqual([]);
        expect(toRemotePointers(null)).toEqual([]);
        expect(toRemotePointers([{ updatedAt: 1, x: 0, y: 0 }])).toEqual([]);
    });
});
