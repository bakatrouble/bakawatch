import { describe, expect, it } from 'vitest';

import {
    isPlaylistLink,
    selectableEntryIds,
    toggleSelected,
} from '../../src/composables/playlistImport';

describe('isPlaylistLink', () => {
    it('matches a YouTube watch URL with a list parameter', () => {
        expect(isPlaylistLink('https://www.youtube.com/watch?v=abc123&list=PLxyz')).toBe(true);
    });

    it('matches a short YouTube URL carrying a list parameter', () => {
        expect(isPlaylistLink('https://youtu.be/abc123?list=PLxyz')).toBe(true);
    });

    it('matches a bare playlist URL with only a list parameter', () => {
        expect(isPlaylistLink('https://www.youtube.com/playlist?list=PLxyz')).toBe(true);
    });

    it('matches a non-YouTube URL carrying a list parameter', () => {
        expect(isPlaylistLink('https://example.com/collection?list=42')).toBe(true);
    });

    it('rejects a watch URL without a list parameter', () => {
        expect(isPlaylistLink('https://www.youtube.com/watch?v=abc123')).toBe(false);
    });

    it('rejects an empty list parameter', () => {
        expect(isPlaylistLink('https://www.youtube.com/watch?v=abc123&list=')).toBe(false);
    });

    it('rejects blank input, non-URLs, and non-http schemes', () => {
        expect(isPlaylistLink('')).toBe(false);
        expect(isPlaylistLink('   ')).toBe(false);
        expect(isPlaylistLink('not a url')).toBe(false);
        expect(isPlaylistLink('ftp://example.com/file?list=1')).toBe(false);
    });
});

describe('selectableEntryIds', () => {
    it('keeps only available, non-duplicate entries', () => {
        expect(
            selectableEntryIds([
                { duplicate: false, entryId: 'a', unavailable: null },
                { duplicate: true, entryId: 'b', unavailable: null },
                { duplicate: false, entryId: 'c', unavailable: 'private' },
            ]),
        ).toEqual(['a']);
    });

    it('returns an empty list when nothing is importable', () => {
        expect(selectableEntryIds([])).toEqual([]);
    });
});

describe('toggleSelected', () => {
    it('adds a missing id and keeps an existing one once', () => {
        expect(toggleSelected([], 'a', true)).toEqual(['a']);
        expect(toggleSelected(['a'], 'a', true)).toEqual(['a']);
    });

    it('removes the id when unchecked and leaves others alone', () => {
        expect(toggleSelected(['a', 'b'], 'a', false)).toEqual(['b']);
        expect(toggleSelected(['a'], 'missing', false)).toEqual(['a']);
    });
});
