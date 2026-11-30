import { describe, expect, it } from 'vitest';

import {
    formatInstantClock,
    formatInstantDate,
    formatInstantLocal,
    parseInstant,
} from '../../src/utils/instant';

// 2023-11-14T22:13:20.123Z in the test runner's local timezone.
const INSTANT = '2023-11-14T22:13:20.123Z';

describe('parseInstant', () => {
    it('parses the RFC 3339 form the server sends', () => {
        expect(parseInstant(INSTANT)?.toUTC().toISO()).toBe(INSTANT);
        expect(parseInstant('2023-11-14T22:13:20Z')?.toUTC().toISO()).toBe(
            '2023-11-14T22:13:20.000Z',
        );
    });

    it('rejects text that is not an instant', () => {
        expect(parseInstant('')).toBeNull();
        expect(parseInstant('nope')).toBeNull();
    });
});

function pad(value: number): string {
    return value.toString().padStart(2, '0');
}

describe('the display helpers', () => {
    it('format a parsed instant through the local clock', () => {
        const date = new Date(INSTANT);
        expect(formatInstantDate(INSTANT)).toBe(date.toLocaleDateString());
        expect(formatInstantLocal(INSTANT)).toBe(date.toLocaleString());
        expect(formatInstantClock(INSTANT)).toBe(
            `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`,
        );
    });

    it('show unparseable text as received', () => {
        expect(formatInstantDate('nope')).toBe('nope');
        expect(formatInstantLocal('nope')).toBe('nope');
        expect(formatInstantClock('nope')).toBe('nope');
    });
});
