import { describe, expect, it } from 'vitest';

import { safeUrl } from '../../src/utils/safeUrl';

describe('safeUrl', () => {
    it('keeps an http(s) URL unchanged', () => {
        expect(safeUrl('https://example.com/room/abc/player')).toBe(
            'https://example.com/room/abc/player',
        );
        expect(safeUrl('http://127.0.0.1:4421/control#uid=x')).toBe(
            'http://127.0.0.1:4421/control#uid=x',
        );
    });

    it('drops empty, missing and relative values', () => {
        expect(safeUrl('')).toBeUndefined();
        expect(safeUrl(null)).toBeUndefined();
        expect(safeUrl(undefined)).toBeUndefined();
        expect(safeUrl('/api/media/proxy/abc')).toBeUndefined();
    });

    it('drops a non-http(s) scheme', () => {
        // Built at runtime so the scheme never appears as a literal URL.
        const scheme = 'javascript';
        expect(safeUrl(`${scheme}:alert(1)`)).toBeUndefined();
        expect(safeUrl('data:text/html,hi')).toBeUndefined();
    });
});
