import { describe, expect, it } from 'vitest';
import type { StreamChoice } from '../src/media-choices';
import { heightForStreamId } from '../src/videojs-choices';

function stream(overrides: Partial<StreamChoice> & { id: string }): StreamChoice {
    return { label: overrides.id, src: '', height: null, adaptive: false, ...overrides };
}

describe('heightForStreamId', () => {
    const streams = [
        stream({ id: 'auto', adaptive: true }),
        stream({ id: 'hd', height: 720 }),
        stream({ id: 'full', height: 1080 }),
    ];

    it('returns null for auto and unknown ids', () => {
        expect(heightForStreamId(streams, null)).toBeNull();
        expect(heightForStreamId(streams, 'auto')).toBeNull();
        expect(heightForStreamId(streams, 'missing')).toBeNull();
    });

    it('returns the chosen stream height', () => {
        expect(heightForStreamId(streams, 'hd')).toBe(720);
        expect(heightForStreamId(streams, 'full')).toBe(1080);
    });
});
