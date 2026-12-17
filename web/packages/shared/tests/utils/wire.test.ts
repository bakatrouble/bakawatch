import { afterEach, describe, expect, it, vi } from 'vitest';

import {
    asFiniteNumber,
    asRecord,
    asString,
    isSameOriginUrl,
    stringList,
} from '../../src/utils/wire';

afterEach(() => {
    vi.restoreAllMocks();
});

describe('asRecord', () => {
    it('keeps plain objects only', () => {
        const record = { a: 1 };
        expect(asRecord(record)).toBe(record);
        expect(asRecord({})).toEqual({});
    });

    it('rejects null, primitives and arrays', () => {
        expect(asRecord(null)).toBeNull();
        expect(asRecord(undefined)).toBeNull();
        expect(asRecord('x')).toBeNull();
        expect(asRecord(3)).toBeNull();
        expect(asRecord([{ a: 1 }])).toBeNull();
    });
});

describe('asString and asFiniteNumber', () => {
    it('accept only the matching primitive', () => {
        expect(asString('')).toBe('');
        expect(asString(1)).toBeNull();
        expect(asFiniteNumber(0)).toBe(0);
        expect(asFiniteNumber(Number.NaN)).toBeNull();
        expect(asFiniteNumber(Number.POSITIVE_INFINITY)).toBeNull();
        expect(asFiniteNumber('1')).toBeNull();
    });
});

describe('stringList', () => {
    it('keeps non-empty strings and drops every other entry', () => {
        expect(stringList(['a', '', 1, null, { x: 1 }, ['b'], 'c'])).toEqual(['a', 'c']);
    });

    it('returns an empty list for a non-array', () => {
        expect(stringList('abc')).toEqual([]);
        expect(stringList({ 0: 'a' })).toEqual([]);
        expect(stringList(undefined)).toEqual([]);
    });
});

describe('isSameOriginUrl', () => {
    const base = 'https://bakawatch.example/room/1';

    it('matches the origin of the base, resolving relative paths', () => {
        expect(isSameOriginUrl('/api/otlp', base)).toBe(true);
        expect(isSameOriginUrl('https://bakawatch.example/x.vtt', base)).toBe(true);
        expect(isSameOriginUrl('https://other.example/x.vtt', base)).toBe(false);
        expect(isSameOriginUrl('http://bakawatch.example/x.vtt', base)).toBe(false);
    });

    it('logs and returns false for a URL that does not parse', () => {
        const error = vi.spyOn(console, 'error').mockImplementation(() => {});
        expect(isSameOriginUrl('http://[', base)).toBe(false);
        expect(error).toHaveBeenCalledTimes(1);
    });
});
