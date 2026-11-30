import { describe, expect, it } from 'vitest';

import { originalMediaLink } from '../../src/utils/mediaLink';

describe('originalMediaLink', () => {
    it('links an http(s) source URL to itself', () => {
        expect(originalMediaLink('https://www.youtube.com/watch?v=abc')).toBe(
            'https://www.youtube.com/watch?v=abc',
        );
        expect(originalMediaLink('http://127.0.0.1:4421/cors/long.webm')).toBe(
            'http://127.0.0.1:4421/cors/long.webm',
        );
    });

    it('trims surrounding whitespace from the link', () => {
        expect(originalMediaLink('  https://example.com/a.mp4 ')).toBe('https://example.com/a.mp4');
    });

    it('gives no link for an empty source (local files)', () => {
        expect(originalMediaLink('')).toBeNull();
        expect(originalMediaLink('   ')).toBeNull();
        expect(originalMediaLink(null)).toBeNull();
        expect(originalMediaLink(undefined)).toBeNull();
    });

    it('gives no link for a non-http(s) or relative URL', () => {
        expect(originalMediaLink('/api/media/proxy/abc')).toBeNull();
        // Built at runtime so the scheme never appears as a literal URL.
        const scheme = 'javascript';
        expect(originalMediaLink(`${scheme}:alert(1)`)).toBeNull();
        expect(originalMediaLink('ftp://example.com/a.mp4')).toBeNull();
        expect(originalMediaLink('not a url')).toBeNull();
    });
});
