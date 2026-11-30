import { describe, expect, it } from 'vitest';

import { isCrossOriginSource } from '../../../src/components/video/video-source';

const PAGE = 'http://127.0.0.1:4321';

describe('isCrossOriginSource', () => {
    it('treats same-origin and relative sources as same-origin', () => {
        expect(isCrossOriginSource('/api/media/proxy/token', PAGE)).toBe(false);
        expect(isCrossOriginSource(`${PAGE}/cors/long.webm`, PAGE)).toBe(false);
        expect(isCrossOriginSource('blob:http://127.0.0.1:4321/abc', PAGE)).toBe(false);
        expect(isCrossOriginSource('data:video/webm;base64,AAAA', PAGE)).toBe(false);
    });

    it('finds another origin', () => {
        expect(isCrossOriginSource('http://127.0.0.1:4421/cors/long.webm', PAGE)).toBe(true);
        expect(isCrossOriginSource('https://cdn.example/video.mp4', PAGE)).toBe(true);
    });

    it('leaves an empty or unparseable source alone', () => {
        expect(isCrossOriginSource('', PAGE)).toBe(false);
        expect(isCrossOriginSource('http://', PAGE)).toBe(false);
    });
});
