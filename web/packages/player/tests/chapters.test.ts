import { describe, expect, it } from 'vitest';

import {
    type ChapterMark,
    chapterIndexAt,
    chapterLabel,
    coveredWithin,
    parseChapters,
    previewLabel,
    seekSegments,
    segmentIndexAt,
    segmentStyle,
} from '../src/chapters';

const threeChapters: ChapterMark[] = [
    { endSec: 40, startSec: 0, title: 'Intro' },
    { endSec: 90, startSec: 40, title: '' },
    { endSec: 120, startSec: 90, title: 'Outro' },
];

describe('parseChapters', () => {
    it('reads wire chapters as seconds, sorted, trimmed', () => {
        const parsed = parseChapters([
            { endMs: 90_000, startMs: 40_000, title: ' Main ' },
            { endMs: 40_000, startMs: 0, title: 'Intro' },
        ]);
        expect(parsed).toEqual([
            { endSec: 40, startSec: 0, title: 'Intro' },
            { endSec: 90, startSec: 40, title: 'Main' },
        ]);
    });

    it('drops malformed entries and keeps no list under two chapters', () => {
        expect(
            parseChapters([
                { endMs: 40_000, startMs: 0, title: 'ok' },
                { endMs: 1000, startMs: 'x' },
                { endMs: 1000, startMs: -1 },
                { endMs: 5000, startMs: 5000 },
                null,
            ]),
        ).toEqual([]);
        expect(parseChapters('nope')).toEqual([]);
        expect(parseChapters(undefined)).toEqual([]);
    });

    it('returns the list when two valid chapters remain', () => {
        expect(
            parseChapters([
                { endMs: 10_000, startMs: 0, title: 'a' },
                { endMs: 20_000, startMs: 10_000 },
            ]),
        ).toHaveLength(2);
    });
});

describe('seekSegments', () => {
    it('is one whole-width segment without chapters', () => {
        const segments = seekSegments([], 120);
        expect(segments).toHaveLength(1);
        expect(segmentStyle(segments[0] as (typeof segments)[number])).toEqual({
            left: '0%',
            width: '100%',
        });
    });

    it('is one whole-width segment without a known duration', () => {
        const segments = seekSegments(threeChapters, 0);
        expect(segments).toHaveLength(1);
        expect(segments[0]?.endSec).toBe(0);
    });

    it('lays out one segment per chapter, with gaps at shared boundaries only', () => {
        const segments = seekSegments(threeChapters, 120);
        expect(segments.map((segment) => [segment.startPct, segment.widthPct])).toEqual([
            [0, (40 / 120) * 100],
            [(40 / 120) * 100, (50 / 120) * 100],
            [(90 / 120) * 100, (30 / 120) * 100],
        ]);
        expect(segments.map((segment) => [segment.gapStartPx, segment.gapEndPx])).toEqual([
            [0, 1],
            [1, 1],
            [1, 0],
        ]);
        const [, middle] = segments;
        expect(middle && segmentStyle(middle)).toEqual({
            left: `calc(${(40 / 120) * 100}% + 1px)`,
            width: `calc(${(50 / 120) * 100}% - 2px)`,
        });
    });

    it('clamps chapters to the duration and drops those past it', () => {
        const segments = seekSegments(
            [
                { endSec: 60, startSec: 0, title: 'a' },
                { endSec: 400, startSec: 60, title: 'b' },
                { endSec: 600, startSec: 500, title: 'c' },
            ],
            120,
        );
        expect(segments).toHaveLength(2);
        expect(segments[1]?.endSec).toBe(120);
        expect(segments[1]?.widthPct).toBeCloseTo(50);
    });
});

describe('fill and buffer per segment', () => {
    it('measures the covered share of each segment', () => {
        const segments = seekSegments(threeChapters, 120);
        const [first, second, third] = segments;
        expect(first && coveredWithin(first, 20)).toBe(50);
        expect(second && coveredWithin(second, 20)).toBe(0);
        expect(second && coveredWithin(second, 65)).toBe(50);
        expect(third && coveredWithin(third, 200)).toBe(100);
    });

    it('is zero for a degenerate segment', () => {
        const [only] = seekSegments([], 0);
        expect(only && coveredWithin(only, 10)).toBe(0);
    });
});

describe('hover and labels', () => {
    it('names the chapter under the pointer with the time', () => {
        expect(previewLabel(threeChapters, 50, '0:50')).toBe('Chapter 2 · 0:50');
        expect(previewLabel(threeChapters, 10, '0:10')).toBe('Intro · 0:10');
        expect(previewLabel(threeChapters, 119, '1:59')).toBe('Outro · 1:59');
    });

    it('shows only the time without chapters', () => {
        expect(previewLabel([], 10, '0:10')).toBe('0:10');
    });

    it('labels untitled chapters by position', () => {
        const [, untitled] = threeChapters;
        expect(untitled && chapterLabel(untitled, 1)).toBe('Chapter 2');
    });

    it('finds the chapter at a time, including the end of the last one', () => {
        expect(chapterIndexAt(threeChapters, 0)).toBe(0);
        expect(chapterIndexAt(threeChapters, 40)).toBe(1);
        expect(chapterIndexAt(threeChapters, 120)).toBe(2);
        expect(chapterIndexAt(threeChapters, 121)).toBe(-1);
        expect(chapterIndexAt(threeChapters, Number.NaN)).toBe(-1);
    });

    it('finds the segment under a track percentage', () => {
        const segments = seekSegments(threeChapters, 120);
        expect(segmentIndexAt(segments, 10)).toBe(0);
        expect(segmentIndexAt(segments, 50)).toBe(1);
        expect(segmentIndexAt(segments, 99)).toBe(2);
    });
});
