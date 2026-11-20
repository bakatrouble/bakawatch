import { describe, expect, it } from 'vitest';
import {
    isSensitiveKey,
    REDACTED,
    redactAttributeValue,
    redactText,
    sanitizeAttributes,
    stripQuery,
} from './redact';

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

describe('isSensitiveKey', () => {
    it.each([
        'password',
        'joinPassword',
        'secret',
        'userSecret',
        'token',
        'cookie',
        'auth',
        'session',
    ])('matches sensitive key %s', (key) => {
        expect(isSensitiveKey(key)).toBe(true);
    });

    it('matches case-insensitively', () => {
        expect(isSensitiveKey('JoinPassword')).toBe(true);
        expect(isSensitiveKey('X-Auth-Token')).toBe(true);
    });

    it.each(['username', 'title', 'positionMs', 'playbackRate', 'roomId'])(
        'does not match ordinary key %s',
        (key) => {
            expect(isSensitiveKey(key)).toBe(false);
        },
    );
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

describe('redactAttributeValue and sanitizeAttributes', () => {
    it('redacts values under sensitive keys', () => {
        expect(redactAttributeValue('joinPassword', 'hunter2')).toBe(REDACTED);
        expect(redactAttributeValue('token', 'abc')).toBe(REDACTED);
    });

    it('redacts query strings in ordinary string values', () => {
        expect(redactAttributeValue('url', 'https://cdn.example.com/a.m3u8?sig=abc')).toBe(
            'https://cdn.example.com/a.m3u8',
        );
    });

    it('leaves ordinary values alone', () => {
        expect(redactAttributeValue('roomId', 'room-1')).toBe('room-1');
        expect(redactAttributeValue('positionMs', 12500)).toBe(12500);
        expect(redactAttributeValue('paused', false)).toBe(false);
    });

    it('sanitizes a whole attribute map', () => {
        expect(
            sanitizeAttributes({
                joinPassword: 'hunter2',
                url: 'https://cdn.example.com/a.m3u8?sig=abc',
                roomId: 'room-1',
                positionMs: 12500,
            }),
        ).toEqual({
            joinPassword: REDACTED,
            url: 'https://cdn.example.com/a.m3u8',
            roomId: 'room-1',
            positionMs: 12500,
        });
    });
});
