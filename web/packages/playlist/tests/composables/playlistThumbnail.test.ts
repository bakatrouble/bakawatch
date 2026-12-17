import { describe, expect, it } from 'vitest';

import { thumbnailForItem } from '../../src/composables/playlistThumbnail';

describe('thumbnailForItem', () => {
    it('prefers the server thumbnail when the item has one', () => {
        expect(
            thumbnailForItem({
                sourceUrl: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
                thumbnailUrl: '/api/thumbnails/abc123',
            }),
        ).toBe('/api/thumbnails/abc123');
    });

    it('falls back to the YouTube image for YouTube items without a server frame', () => {
        expect(
            thumbnailForItem({
                sourceUrl: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
                thumbnailUrl: null,
            }),
        ).toBe('https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg');
    });

    it('treats a blank server url as absent and falls back', () => {
        expect(
            thumbnailForItem({
                sourceUrl: 'https://youtu.be/dQw4w9WgXcQ',
                thumbnailUrl: '   ',
            }),
        ).toBe('https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg');
    });

    it('returns null when neither source exists', () => {
        expect(
            thumbnailForItem({ sourceUrl: 'https://cdn.example/v.mp4', thumbnailUrl: null }),
        ).toBeNull();
        expect(thumbnailForItem({ sourceUrl: '', thumbnailUrl: null })).toBeNull();
        expect(thumbnailForItem(null)).toBeNull();
        expect(thumbnailForItem(undefined)).toBeNull();
    });
});
