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
            { actionType: 'skip', category: 'selfpromo', endMs: 70_500, startMs: 60_000 },
            { actionType: 'skip', category: 'sponsor', endMs: 20_000, startMs: 10_200 },
            { actionType: 'skip', category: 'intro', endMs: 4000, startMs: 5000 },
            { actionType: 'skip', category: 'poi_highlight', endMs: 2000, startMs: 1000 },
            { actionType: 'skip', category: 'intro', endMs: 2000, startMs: 'x' },
            'nope',
        ]);
        expect(parsed).toEqual([
            { category: 'sponsor', endSec: 20, startSec: 10.2 },
            { category: 'selfpromo', endSec: 70.5, startSec: 60 },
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
                categories: { bogus: 'skip', intro: 'loud', sponsor: 'show' },
                enabled: false,
            }),
        ).toEqual({ categories: { sponsor: 'show' }, enabled: false });
    });

    it('is null without an enabled flag', () => {
        expect(parseSponsorSettings(null)).toBeNull();
        expect(parseSponsorSettings({ categories: {} })).toBeNull();
    });

    it('falls back to the server defaults per category', () => {
        const settings = { categories: {}, enabled: true };
        expect(sponsorModeOf(settings, 'sponsor')).toBe('skip');
        expect(sponsorModeOf(settings, 'selfpromo')).toBe('skip');
        expect(sponsorModeOf(settings, 'interaction')).toBe('skip');
        expect(sponsorModeOf(settings, 'intro')).toBe('show');
        expect(sponsorModeOf(DEFAULT_SPONSOR_SETTINGS, 'music_offtopic')).toBe('show');
    });
});

describe('visibleSponsorMarks', () => {
    const segments = [
        { category: 'sponsor', endSec: 20, startSec: 10 },
        { category: 'intro', endSec: 40, startSec: 30 },
        { category: 'outro', endSec: 60, startSec: 50 },
    ];

    it('draws skip and show segments, not off ones', () => {
        const marks = visibleSponsorMarks(segments, {
            categories: { outro: 'off' },
            enabled: true,
        });
        expect(marks.map((mark) => [mark.category, mark.mode])).toEqual([
            ['sponsor', 'skip'],
            ['intro', 'show'],
        ]);
    });

    it('draws nothing when SponsorBlock is off for the room', () => {
        expect(visibleSponsorMarks(segments, { categories: {}, enabled: false })).toEqual([]);
    });
});

describe('labels and lookup', () => {
    it('formats label clocks as m:ss and h:mm:ss', () => {
        expect(sponsorMarkLabel({ category: 'sponsor', endSec: 105, startSec: 62 })).toBe(
            'Sponsor · 1:02–1:45',
        );
        expect(sponsorMarkLabel({ category: 'sponsor', endSec: 3725, startSec: 62 })).toBe(
            'Sponsor · 1:02–1:02:05',
        );
    });

    it('floors fractional and clamps unknown or negative clock values to zero', () => {
        expect(sponsorMarkLabel({ category: 'sponsor', endSec: 105.2, startSec: 62.9 })).toBe(
            'Sponsor · 1:02–1:45',
        );
        expect(sponsorMarkLabel({ category: 'sponsor', endSec: 5, startSec: Number.NaN })).toBe(
            'Sponsor · 0:00–0:05',
        );
        expect(sponsorMarkLabel({ category: 'sponsor', endSec: 0, startSec: -5 })).toBe(
            'Sponsor · 0:00–0:00',
        );
    });

    it('names the segment as "Category · start–end"', () => {
        expect(sponsorMarkLabel({ category: 'sponsor', endSec: 105, startSec: 62 })).toBe(
            'Sponsor · 1:02–1:45',
        );
        expect(sponsorMarkLabel({ category: 'selfpromo', endSec: 5, startSec: 0 })).toBe(
            'Self-promo · 0:00–0:05',
        );
    });

    it('finds the segment under a time, start inclusive and end exclusive', () => {
        const marks = visibleSponsorMarks(
            [{ category: 'sponsor', endSec: 20, startSec: 10 }],
            DEFAULT_SPONSOR_SETTINGS,
        );
        expect(sponsorMarkAt(marks, 10)?.category).toBe('sponsor');
        expect(sponsorMarkAt(marks, 19.9)?.category).toBe('sponsor');
        expect(sponsorMarkAt(marks, 20)).toBeNull();
        expect(sponsorMarkAt(marks, 9.9)).toBeNull();
    });

    it('places the overlay in percent of the duration, clamped to it', () => {
        expect(sponsorMarkStyle({ category: 'sponsor', endSec: 20, startSec: 10 }, 100)).toEqual({
            background: '#00d400',
            left: '10%',
            width: '10%',
        });
        expect(sponsorMarkStyle({ category: 'intro', endSec: 130, startSec: 90 }, 100)).toEqual({
            background: '#00ffff',
            left: '90%',
            width: '10%',
        });
        expect(sponsorMarkStyle({ category: 'intro', endSec: 2, startSec: 1 }, 0)).toBeNull();
    });
});

describe('parseSponsorPlayback', () => {
    it('reads the pending skip and the last skip of the room clock', () => {
        expect(
            parseSponsorPlayback({
                itemId: 'item-1',
                lastSkip: { atMs: 99, category: 'selfpromo', endMs: 70_000, startMs: 60_000 },
                pending: { category: 'sponsor', endMs: 20_000, sinceMs: 5, startMs: 10_000 },
            }),
        ).toEqual({
            itemId: 'item-1',
            lastSkip: { atMs: 99, category: 'selfpromo', endSec: 70, startSec: 60 },
            pending: { atMs: null, category: 'sponsor', endSec: 20, startSec: 10 },
        });
    });

    it('is null when the clock carries no sponsor block', () => {
        expect(parseSponsorPlayback(undefined)).toBeNull();
    });
});
