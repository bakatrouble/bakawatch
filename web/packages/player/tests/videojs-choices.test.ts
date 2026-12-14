import { describe, expect, it } from 'vitest';

import type { StreamChoice } from '../src/media-choices';
import { heightForStreamId, separateStreamSources, srcForStreamId } from '../src/videojs-choices';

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

describe('srcForStreamId', () => {
    const streams = [
        stream({ height: 1080, id: 'default', src: '/master-1080.m3u8' }),
        stream({ height: 720, id: 'h720', src: '/master-720.m3u8' }),
    ];

    it('loads the chosen stream source', () => {
        expect(srcForStreamId(streams, 'h720', '/fallback.m3u8')).toBe('/master-720.m3u8');
    });

    it('falls back to the item source for auto, unknown and sourceless picks', () => {
        expect(srcForStreamId(streams, null, '/fallback.m3u8')).toBe('/fallback.m3u8');
        expect(srcForStreamId(streams, 'missing', '/fallback.m3u8')).toBe('/fallback.m3u8');
        expect(srcForStreamId([stream({ id: 'bare' })], 'bare', '/fallback.m3u8')).toBe(
            '/fallback.m3u8',
        );
    });
});

describe('separateStreamSources', () => {
    it('is true for a ladder where each quality carries its own source', () => {
        const ladder = [
            stream({ height: 1080, id: 'default', src: '/a.m3u8' }),
            stream({ height: 720, id: 'h720', src: '/b.m3u8' }),
            stream({ height: 480, id: 'h480', src: '/c.m3u8' }),
        ];
        expect(separateStreamSources(ladder)).toBe(true);
    });

    it('is false when streams share one master, lack sources, or span one height', () => {
        const shared = [
            stream({ height: 1080, id: 'default', src: '/a.m3u8' }),
            stream({ height: 720, id: 'h720', src: '/a.m3u8' }),
        ];
        const sourceless = [stream({ height: 1080, id: 'x' }), stream({ height: 720, id: 'y' })];
        const oneHeight = [
            stream({ height: 720, id: 'x', src: '/a.m3u8' }),
            stream({ height: 720, id: 'y', src: '/b.m3u8' }),
        ];
        expect(separateStreamSources(shared)).toBe(false);
        expect(separateStreamSources(sourceless)).toBe(false);
        expect(separateStreamSources(oneHeight)).toBe(false);
        expect(separateStreamSources([])).toBe(false);
    });
});
