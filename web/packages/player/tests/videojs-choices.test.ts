import { describe, expect, it } from 'vitest';

import type { StreamChoice } from '../src/media-choices';
import { heightForStreamId } from '../src/videojs-choices';

function stream(overrides: Partial<StreamChoice> & { id: string }): StreamChoice {
    return { adaptive: false, height: null, label: overrides.id, src: '', ...overrides };
}

describe('heightForStreamId', () => {
    const streams = [
        stream({ adaptive: true, id: 'auto' }),
        stream({ height: 720, id: 'hd' }),
        stream({ height: 1080, id: 'full' }),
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
