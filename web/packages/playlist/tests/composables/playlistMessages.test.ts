import { describe, expect, it } from 'vitest';

import {
    describePlaylistRow,
    parsePlaylistPreview,
    parseSnapshotItem,
} from '../../src/composables/playlistMessages';

describe('parsePlaylistPreview', () => {
    it('reads the thumbnail, the total count and the truncation of a Jellyfin preview', () => {
        const parsed = parsePlaylistPreview({
            entries: [
                {
                    duplicate: false,
                    entryId: 'entry-0',
                    index: 0,
                    isLive: false,
                    thumbnailUrl: '/api/media/proxy/tok1',
                    title: 'S01E01 – Pilot',
                },
                {
                    duplicate: false,
                    entryId: 'entry-1',
                    index: 1,
                    isLive: false,
                    title: 'S01E02 – Second',
                },
            ],
            previewId: 'p1',
            totalCount: 40,
            truncated: true,
            type: 'playlist:preview:result',
        });
        expect(parsed?.totalCount).toBe(40);
        expect(parsed?.truncated).toBe(true);
        expect(parsed?.entries[0]?.thumbnailUrl).toBe('/api/media/proxy/tok1');
        expect(parsed?.entries[1]?.thumbnailUrl).toBeNull();
    });
});

describe('describePlaylistRow', () => {
    it('uses the URL as the label when there is no title', () => {
        const view = describePlaylistRow({
            ingestError: null,
            ingestStatus: 'resolving',
            name: '',
            playableUrl: '',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(view.label).toBe('https://example.com/v.mp4');
        expect(view.statusKind).toBe('resolving');
    });

    it('shows a refreshing item as refreshing and still playable', () => {
        const view = describePlaylistRow({
            ingestError: null,
            ingestStatus: 'refreshing',
            name: 'Clip',
            playableUrl: '/api/media/proxy/tok',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(view.statusKind).toBe('refreshing');
        expect(view.statusText).toBe('Refreshing link...');
        expect(view.showThumbnail).toBe(true);
        expect(view.showDuration).toBe(true);
    });

    it('prefers the title once metadata arrives', () => {
        const view = describePlaylistRow({
            ingestError: null,
            ingestStatus: 'ready',
            name: 'Real Title',
            playableUrl: 'https://example.com/v.mp4',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(view.label).toBe('Real Title');
        expect(view.statusKind).toBe('ready');
        expect(view.statusText).toBe('ready');
        expect(view.showThumbnail).toBe(true);
        expect(view.showDuration).toBe(true);
    });

    it('shows loading without thumbnail or duration while resolving', () => {
        const view = describePlaylistRow({
            ingestError: null,
            ingestStatus: 'resolving',
            name: 'https://example.com/v.mp4',
            playableUrl: '',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(view.statusKind).toBe('resolving');
        expect(view.statusText).toBe('Resolving...');
        expect(view.showThumbnail).toBe(false);
        expect(view.showDuration).toBe(false);
    });

    it('shows the ingest error text when failed', () => {
        const view = describePlaylistRow({
            ingestError: 'metadata failed',
            ingestStatus: 'error',
            name: 'https://example.com/v.mp4',
            playableUrl: '',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(view.statusKind).toBe('error');
        expect(view.statusText).toBe('metadata failed');
        expect(view.showThumbnail).toBe(false);
        expect(view.showDuration).toBe(false);
    });

    it('falls back to a generic error when the message is missing', () => {
        const view = describePlaylistRow({
            ingestError: null,
            ingestStatus: 'error',
            name: 'https://example.com/v.mp4',
            playableUrl: '',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(view.statusText).toBe('error');
    });

    it('keeps an empty title row parseable so the URL still shows', () => {
        const parsed = parseSnapshotItem({
            id: 'item-1',
            ingestStatus: 'resolving',
            name: '',
            playableUrl: '',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(parsed).not.toBeNull();
        expect(describePlaylistRow(parsed).label).toBe('https://example.com/v.mp4');
    });

    it('carries the author when the snapshot stamps one', () => {
        const parsed = parseSnapshotItem({
            author: 'Some Channel',
            id: 'item-1',
            ingestStatus: 'ready',
            name: 'Some Video',
            playableUrl: 'https://example.com/v.mp4',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(parsed?.author).toBe('Some Channel');
    });

    it('reads a missing author as null so author-less items stay readable', () => {
        const parsed = parseSnapshotItem({
            id: 'item-1',
            ingestStatus: 'ready',
            name: 'Some Video',
            playableUrl: 'https://example.com/v.mp4',
            sourceUrl: 'https://example.com/v.mp4',
        });
        expect(parsed?.author).toBeNull();
    });
});
