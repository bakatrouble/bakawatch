import { describe, expect, it } from 'vitest';
import {
    describePlaylistRow,
    parsePlaylistPreview,
    parseSnapshotItem,
} from '../../src/composables/playlistMessages';

describe('parsePlaylistPreview', () => {
    it('reads the thumbnail, the total count and the truncation of a Jellyfin preview', () => {
        const parsed = parsePlaylistPreview({
            type: 'playlist:preview:result',
            previewId: 'p1',
            truncated: true,
            totalCount: 40,
            entries: [
                {
                    entryId: 'entry-0',
                    index: 0,
                    title: 'S01E01 – Pilot',
                    isLive: false,
                    duplicate: false,
                    thumbnailUrl: '/api/media/proxy/tok1',
                },
                {
                    entryId: 'entry-1',
                    index: 1,
                    title: 'S01E02 – Second',
                    isLive: false,
                    duplicate: false,
                },
            ],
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
            name: '',
            ingestStatus: 'resolving',
            ingestError: null,
            sourceUrl: 'https://example.com/v.mp4',
            playableUrl: '',
        });
        expect(view.label).toBe('https://example.com/v.mp4');
        expect(view.statusKind).toBe('resolving');
    });

    it('prefers the title once metadata arrives', () => {
        const view = describePlaylistRow({
            name: 'Real Title',
            ingestStatus: 'ready',
            ingestError: null,
            sourceUrl: 'https://example.com/v.mp4',
            playableUrl: 'https://example.com/v.mp4',
        });
        expect(view.label).toBe('Real Title');
        expect(view.statusKind).toBe('ready');
        expect(view.statusText).toBe('ready');
        expect(view.showThumbnail).toBe(true);
        expect(view.showDuration).toBe(true);
    });

    it('shows loading without thumbnail or duration while resolving', () => {
        const view = describePlaylistRow({
            name: 'https://example.com/v.mp4',
            ingestStatus: 'resolving',
            ingestError: null,
            sourceUrl: 'https://example.com/v.mp4',
            playableUrl: '',
        });
        expect(view.statusKind).toBe('resolving');
        expect(view.statusText).toBe('Resolving...');
        expect(view.showThumbnail).toBe(false);
        expect(view.showDuration).toBe(false);
    });

    it('shows the ingest error text when failed', () => {
        const view = describePlaylistRow({
            name: 'https://example.com/v.mp4',
            ingestStatus: 'error',
            ingestError: 'metadata failed',
            sourceUrl: 'https://example.com/v.mp4',
            playableUrl: '',
        });
        expect(view.statusKind).toBe('error');
        expect(view.statusText).toBe('metadata failed');
        expect(view.showThumbnail).toBe(false);
        expect(view.showDuration).toBe(false);
    });

    it('falls back to a generic error when the message is missing', () => {
        const view = describePlaylistRow({
            name: 'https://example.com/v.mp4',
            ingestStatus: 'error',
            ingestError: null,
            sourceUrl: 'https://example.com/v.mp4',
            playableUrl: '',
        });
        expect(view.statusText).toBe('error');
    });

    it('keeps an empty title row parseable so the URL still shows', () => {
        const parsed = parseSnapshotItem({
            id: 'item-1',
            name: '',
            ingestStatus: 'resolving',
            sourceUrl: 'https://example.com/v.mp4',
            playableUrl: '',
        });
        expect(parsed).not.toBeNull();
        expect(describePlaylistRow(parsed).label).toBe('https://example.com/v.mp4');
    });

    it('carries the author when the snapshot stamps one', () => {
        const parsed = parseSnapshotItem({
            id: 'item-1',
            name: 'Some Video',
            ingestStatus: 'ready',
            sourceUrl: 'https://example.com/v.mp4',
            playableUrl: 'https://example.com/v.mp4',
            author: 'Some Channel',
        });
        expect(parsed?.author).toBe('Some Channel');
    });

    it('reads a missing author as null so author-less items stay readable', () => {
        const parsed = parseSnapshotItem({
            id: 'item-1',
            name: 'Some Video',
            ingestStatus: 'ready',
            sourceUrl: 'https://example.com/v.mp4',
            playableUrl: 'https://example.com/v.mp4',
        });
        expect(parsed?.author).toBeNull();
    });
});
