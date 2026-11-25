import { describe, expect, it } from 'vitest';
import {
    AMBIENT_SAMPLE_INTERVAL_MS,
    brightestChannel,
    canReadSource,
    frameHasLight,
    readFramePixels,
    sampleDue,
    shouldSampleFrame,
} from './ambient-light';

const PAGE = 'http://127.0.0.1:4321';

describe('shouldSampleFrame', () => {
    const running = { enabled: true, visible: true, paused: false, readable: true };

    it('samples a playing, readable source while the setting is on', () => {
        expect(shouldSampleFrame(running)).toBe(true);
    });

    it('does no work when the setting is off, the tab is hidden or the video is paused', () => {
        expect(shouldSampleFrame({ ...running, enabled: false })).toBe(false);
        expect(shouldSampleFrame({ ...running, visible: false })).toBe(false);
        expect(shouldSampleFrame({ ...running, paused: true })).toBe(false);
    });

    it('skips sources whose pixels cannot be read', () => {
        expect(shouldSampleFrame({ ...running, readable: false })).toBe(false);
    });
});

describe('sampleDue', () => {
    it('throttles playing frames to the sampling interval', () => {
        expect(sampleDue(AMBIENT_SAMPLE_INTERVAL_MS - 1, false, true)).toBe(false);
        expect(sampleDue(AMBIENT_SAMPLE_INTERVAL_MS, false, true)).toBe(true);
        expect(sampleDue(5000, false, false)).toBe(true);
    });

    it('takes one still per source under reduced motion', () => {
        expect(sampleDue(0, true, false)).toBe(true);
        expect(sampleDue(0, true, true)).toBe(false);
        expect(sampleDue(5000, true, true)).toBe(false);
    });
});

describe('canReadSource', () => {
    it('reads same-origin, blob and data sources', () => {
        expect(canReadSource(`${PAGE}/api/media/proxy/token`, null, PAGE)).toBe(true);
        expect(canReadSource('/api/media/proxy/token', null, PAGE)).toBe(true);
        expect(canReadSource('blob:http://127.0.0.1:4321/abc', null, PAGE)).toBe(true);
        expect(canReadSource('data:video/webm;base64,AAAA', null, PAGE)).toBe(true);
    });

    it('skips a cross-origin source loaded without CORS (it would taint the canvas)', () => {
        expect(canReadSource('http://127.0.0.1:4421/no-cors/short.webm', null, PAGE)).toBe(false);
    });

    it('reads a cross-origin source that was loaded in CORS mode', () => {
        expect(canReadSource('http://127.0.0.1:4421/cors/short.webm', 'anonymous', PAGE)).toBe(
            true,
        );
    });

    it('skips an empty or unparseable source', () => {
        expect(canReadSource('', null, PAGE)).toBe(false);
        expect(canReadSource('http://', null, PAGE)).toBe(false);
    });
});

describe('frameHasLight', () => {
    it('treats an all-black frame as no glow', () => {
        expect(brightestChannel(new Uint8ClampedArray(16 * 9 * 4))).toBe(0);
        expect(frameHasLight(new Uint8ClampedArray(16 * 9 * 4))).toBe(false);
    });

    it('finds light in any channel of the frame', () => {
        const pixels = new Uint8ClampedArray(4 * 4);
        pixels[6] = 200;
        expect(brightestChannel(pixels)).toBe(200);
        expect(frameHasLight(pixels)).toBe(true);
    });

    it('has no light without pixels', () => {
        expect(brightestChannel(new Uint8ClampedArray(0))).toBe(0);
    });
});

describe('readFramePixels', () => {
    it('returns the pixels the context read', () => {
        const data = new Uint8ClampedArray([1, 2, 3, 255]);
        const source = { getImageData: () => ({ data }) };
        expect(readFramePixels(source, 1, 1)).toBe(data);
    });

    it('returns null when the canvas is tainted', () => {
        const source = {
            getImageData: () => {
                throw new Error('SecurityError: the canvas has been tainted');
            },
        };
        expect(readFramePixels(source, 16, 9)).toBeNull();
    });
});
