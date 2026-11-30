import { describe, expect, it } from 'vitest';

import { redactText, sanitizeAttributes, stripQuery } from '../../src/telemetry/redact';

// The redaction marker every sensitive value is replaced with.
const MASK = '[REDACTED]';

describe('stripQuery', () => {
    it('removes the query string', () => {
        expect(stripQuery('https://example.com/video.m3u8?token=abc&x=1')).toBe(
            'https://example.com/video.m3u8',
        );
    });

    it('removes the fragment', () => {
        expect(stripQuery('https://example.com/room#section')).toBe('https://example.com/room');
    });

    it('removes query and fragment together', () => {
        expect(stripQuery('https://example.com/r?a=1#frag')).toBe('https://example.com/r');
    });

    it('leaves a URL without query or fragment alone', () => {
        expect(stripQuery('https://example.com/plain')).toBe('https://example.com/plain');
    });

    it('leaves non-URL text alone', () => {
        expect(stripQuery('just some text')).toBe('just some text');
    });
});

describe('redactText', () => {
    it('strips the query from an embedded URL', () => {
        expect(redactText('GET https://cdn.example.com/a.m3u8?sig=abc failed')).toBe(
            'GET https://cdn.example.com/a.m3u8 failed',
        );
    });

    it('strips a leftover fragment', () => {
        expect(redactText('see https://example.com/r#frag for details')).toBe(
            'see https://example.com/r for details',
        );
    });

    it('leaves text without URLs alone', () => {
        expect(redactText('playback stalled at 12.5s')).toBe('playback stalled at 12.5s');
    });
});

// sanitizeAttributes is the redaction the telemetry log path applies to every
// attribute (browser.ts), so the key rules and value rules are checked there.
describe('sanitizeAttributes', () => {
    it.each([
        'password',
        'joinPassword',
        'secret',
        'userSecret',
        'token',
        'cookie',
        'auth',
        'session',
    ])('redacts the value under sensitive key %s', (key) => {
        expect(sanitizeAttributes({ [key]: 'hunter2' })).toEqual({ [key]: MASK });
    });

    it('matches sensitive keys case-insensitively and as substrings', () => {
        expect(sanitizeAttributes({ JoinPassword: 'a', 'X-Auth-Token': 'b' })).toEqual({
            JoinPassword: MASK,
            'X-Auth-Token': MASK,
        });
    });

    it('redacts a sensitive key whatever the value type', () => {
        expect(sanitizeAttributes({ secret: false, session: { id: 1 }, token: 12_345 })).toEqual({
            secret: MASK,
            session: MASK,
            token: MASK,
        });
    });

    it.each(['username', 'title', 'positionMs', 'playbackRate', 'roomId'])(
        'leaves the ordinary key %s alone',
        (key) => {
            expect(sanitizeAttributes({ [key]: 'value' })).toEqual({ [key]: 'value' });
        },
    );

    it('redacts query strings in ordinary string values', () => {
        expect(sanitizeAttributes({ url: 'https://cdn.example.com/a.m3u8?sig=abc' })).toEqual({
            url: 'https://cdn.example.com/a.m3u8',
        });
    });

    it('leaves non-string ordinary values alone', () => {
        expect(sanitizeAttributes({ paused: false, positionMs: 12_500 })).toEqual({
            paused: false,
            positionMs: 12_500,
        });
    });

    it('sanitizes a whole attribute map', () => {
        expect(
            sanitizeAttributes({
                joinPassword: 'hunter2',
                positionMs: 12_500,
                roomId: 'room-1',
                url: 'https://cdn.example.com/a.m3u8?sig=abc',
            }),
        ).toEqual({
            joinPassword: MASK,
            positionMs: 12_500,
            roomId: 'room-1',
            url: 'https://cdn.example.com/a.m3u8',
        });
    });
});
