import { describe, expect, it } from 'vitest';

import { filterTracks } from '../src/track-filter';

const tracks = [
    { label: 'English', language: 'en-US' },
    { label: 'Arabic', language: 'ar' },
    { label: 'American English', language: 'en' },
];

describe('filterTracks', () => {
    it('keeps every track on an empty query', () => {
        expect(filterTracks(tracks, '')).toHaveLength(3);
        expect(filterTracks(tracks, '   ')).toHaveLength(3);
    });

    it('matches labels case-insensitively', () => {
        const labels = filterTracks(tracks, 'arab').map((track) => track.label);
        expect(labels).toEqual(['Arabic']);
        expect(filterTracks(tracks, 'ENGLISH').map((track) => track.label)).toEqual([
            'English',
            'American English',
        ]);
    });

    it('matches language codes as well as labels', () => {
        expect(filterTracks(tracks, 'ar').map((track) => track.label)).toEqual(['Arabic']);
        expect(filterTracks(tracks, 'en-us')).toHaveLength(1);
    });

    it('returns an empty list when nothing matches', () => {
        expect(filterTracks(tracks, 'zzz')).toEqual([]);
    });
});
