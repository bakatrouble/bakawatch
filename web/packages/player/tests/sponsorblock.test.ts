import { describe, expect, it } from 'vitest';
import {
    DEFAULT_SPONSOR_SETTINGS,
    parseSponsorPlayback,
    parseSponsorSegments,
    parseSponsorSettings,
    sponsorMarkAt,
    sponsorMarkLabel,
    sponsorMarkStyle,
    sponsorModeOf,
    visibleSponsorMarks,
} from '../src/sponsorblock';

describe('parseSponsorSegments', () => {
    it('keeps known categories, sorts by start, drops malformed entries', () => {
        const parsed = parseSponsorSegments([
            { startMs: 60000, endMs: 70500, category: 'selfpromo', actionType: 'skip' },
            { startMs: 10200, endMs: 20000, category: 'sponsor', actionType: 'skip' },
            { startMs: 5000, endMs: 4000, category: 'intro', actionType: 'skip' },
            { startMs: 1000, endMs: 2000, category: 'poi_highlight', actionType: 'skip' },
            { startMs: 'x', endMs: 2000, category: 'intro', actionType: 'skip' },
            'nope',
        ]);
        expect(parsed).toEqual([
            { startSec: 10.2, endSec: 20, category: 'sponsor' },
            { startSec: 60, endSec: 70.5, category: 'selfpromo' },
        ]);
    });

    it('reads a non-array as no segments', () => {
        expect(parseSponsorSegments(undefined)).toEqual([]);
        expect(parseSponsorSegments({ startMs: 1 })).toEqual([]);
    });
});

describe('parseSponsorSettings', () => {
    it('reads the switch and the explicit modes, ignoring unknown values', () => {
        expect(
            parseSponsorSettings({
                enabled: false,
                categories: { sponsor: 'show', intro: 'loud', bogus: 'skip' },
            }),
        ).toEqual({ enabled: false, categories: { sponsor: 'show' } });
    });

    it('is null without an enabled flag', () => {
        expect(parseSponsorSettings(null)).toBeNull();
        expect(parseSponsorSettings({ categories: {} })).toBeNull();
    });

    it('falls back to the server defaults per category', () => {
        const settings = { enabled: true, categories: {} };
        expect(sponsorModeOf(settings, 'sponsor')).toBe('skip');
        expect(sponsorModeOf(settings, 'selfpromo')).toBe('skip');
        expect(sponsorModeOf(settings, 'interaction')).toBe('skip');
        expect(sponsorModeOf(settings, 'intro')).toBe('show');
        expect(sponsorModeOf(DEFAULT_SPONSOR_SETTINGS, 'music_offtopic')).toBe('show');
    });
});

describe('visibleSponsorMarks', () => {
    const segments = [
        { startSec: 10, endSec: 20, category: 'sponsor' },
        { startSec: 30, endSec: 40, category: 'intro' },
        { startSec: 50, endSec: 60, category: 'outro' },
    ];

    it('draws skip and show segments, not off ones', () => {
        const marks = visibleSponsorMarks(segments, {
            enabled: true,
            categories: { outro: 'off' },
        });
        expect(marks.map((mark) => [mark.category, mark.mode])).toEqual([
            ['sponsor', 'skip'],
            ['intro', 'show'],
        ]);
    });

    it('draws nothing when SponsorBlock is off for the room', () => {
        expect(visibleSponsorMarks(segments, { enabled: false, categories: {} })).toEqual([]);
    });
});

describe('labels and lookup', () => {
    it('formats label clocks as m:ss and h:mm:ss', () => {
        expect(sponsorMarkLabel({ category: 'sponsor', startSec: 62, endSec: 105 })).toBe(
            'Sponsor · 1:02–1:45',
        );
        expect(sponsorMarkLabel({ category: 'sponsor', startSec: 62, endSec: 3725 })).toBe(
            'Sponsor · 1:02–1:02:05',
        );
    });

    it('floors fractional and clamps unknown or negative clock values to zero', () => {
        expect(sponsorMarkLabel({ category: 'sponsor', startSec: 62.9, endSec: 105.2 })).toBe(
            'Sponsor · 1:02–1:45',
        );
        expect(sponsorMarkLabel({ category: 'sponsor', startSec: Number.NaN, endSec: 5 })).toBe(
            'Sponsor · 0:00–0:05',
        );
        expect(sponsorMarkLabel({ category: 'sponsor', startSec: -5, endSec: 0 })).toBe(
            'Sponsor · 0:00–0:00',
        );
    });

    it('names the segment as "Category · start–end"', () => {
        expect(sponsorMarkLabel({ category: 'sponsor', startSec: 62, endSec: 105 })).toBe(
            'Sponsor · 1:02–1:45',
        );
        expect(sponsorMarkLabel({ category: 'selfpromo', startSec: 0, endSec: 5 })).toBe(
            'Self-promo · 0:00–0:05',
        );
    });

    it('finds the segment under a time, start inclusive and end exclusive', () => {
        const marks = visibleSponsorMarks(
            [{ startSec: 10, endSec: 20, category: 'sponsor' }],
            DEFAULT_SPONSOR_SETTINGS,
        );
        expect(sponsorMarkAt(marks, 10)?.category).toBe('sponsor');
        expect(sponsorMarkAt(marks, 19.9)?.category).toBe('sponsor');
        expect(sponsorMarkAt(marks, 20)).toBeNull();
        expect(sponsorMarkAt(marks, 9.9)).toBeNull();
    });

    it('places the overlay in percent of the duration, clamped to it', () => {
        expect(sponsorMarkStyle({ startSec: 10, endSec: 20, category: 'sponsor' }, 100)).toEqual({
            left: '10%',
            width: '10%',
            background: '#00d400',
        });
        expect(sponsorMarkStyle({ startSec: 90, endSec: 130, category: 'intro' }, 100)).toEqual({
            left: '90%',
            width: '10%',
            background: '#00ffff',
        });
        expect(sponsorMarkStyle({ startSec: 1, endSec: 2, category: 'intro' }, 0)).toBeNull();
    });
});

describe('parseSponsorPlayback', () => {
    it('reads the pending skip and the last skip of the room clock', () => {
        expect(
            parseSponsorPlayback({
                itemId: 'item-1',
                pending: { startMs: 10000, endMs: 20000, category: 'sponsor', sinceMs: 5 },
                lastSkip: { startMs: 60000, endMs: 70000, category: 'selfpromo', atMs: 99 },
            }),
        ).toEqual({
            itemId: 'item-1',
            pending: { startSec: 10, endSec: 20, category: 'sponsor', atMs: null },
            lastSkip: { startSec: 60, endSec: 70, category: 'selfpromo', atMs: 99 },
        });
    });

    it('is null when the clock carries no sponsor block', () => {
        expect(parseSponsorPlayback(undefined)).toBeNull();
    });
});
