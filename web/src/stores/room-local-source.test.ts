import { describe, expect, it } from 'vitest';
import { parseSnapshotItem } from '../composables/usePlaylist';
import { buildLocalSource, isHlsSource, parseViewerCapability } from './room-local-source';

describe('HLS source detection', () => {
    it('treats the ABR master path as HLS, with or without the viewer capability', () => {
        const master = '/api/media/local/parent-1/hls';
        expect(isHlsSource(master)).toBe(true);
        const capability = { token: 'vt-1', uid: 'user-9' };
        expect(isHlsSource(buildLocalSource(master, capability) ?? '')).toBe(true);
        expect(isHlsSource('/api/media/local/parent-1/hls?vt=vt-1&uid=user-9')).toBe(true);
        expect(isHlsSource('/api/media/local/parent-1/hls#x')).toBe(true);
    });

    it('keeps .m3u8 manifests HLS and leaves plain files progressive', () => {
        expect(isHlsSource('https://cdn.example/master.m3u8')).toBe(true);
        expect(isHlsSource('https://cdn.example/master.M3U8?sig=1')).toBe(true);
        expect(isHlsSource('/api/media/local/abc')).toBe(false);
        expect(isHlsSource('/api/media/local/abc?vt=vt-1&uid=u')).toBe(false);
        expect(isHlsSource('/api/media/local/parent-1/hlsx')).toBe(false);
        expect(isHlsSource('/api/media/local/parent-1/hls/variant-2')).toBe(false);
        expect(isHlsSource('https://cdn.example/video.mp4')).toBe(false);
        expect(isHlsSource('')).toBe(false);
    });
});

describe('local-file source builder', () => {
    const capability = { token: 'vt-1', uid: 'user-9' };

    it('appends vt and uid to the range-route path', () => {
        expect(buildLocalSource('/api/media/local/abc', capability)).toBe(
            '/api/media/local/abc?vt=vt-1&uid=user-9',
        );
    });

    it('appends to the HLS path with & when a query is present', () => {
        expect(buildLocalSource('/api/media/local/abc/hls?x=1', capability)).toBe(
            '/api/media/local/abc/hls?x=1&vt=vt-1&uid=user-9',
        );
    });

    it('encodes vt and uid values', () => {
        const encoded = buildLocalSource('/api/media/local/abc', {
            token: 'a b/c+d',
            uid: 'u?e&f',
        });
        expect(encoded).toBe('/api/media/local/abc?vt=a%20b%2Fc%2Bd&uid=u%3Fe%26f');
    });

    it('returns an empty source without a token instead of guessing', () => {
        expect(buildLocalSource('/api/media/local/abc', null)).toBe('');
    });

    it('leaves URL and HLS sources alone', () => {
        expect(buildLocalSource('https://cdn.example/v.mp4', capability)).toBe(
            'https://cdn.example/v.mp4',
        );
        expect(buildLocalSource('https://cdn.example/m.m3u8?x=1', capability)).toBe(
            'https://cdn.example/m.m3u8?x=1',
        );
        expect(buildLocalSource('https://cdn.example/m.m3u8', null)).toBe(
            'https://cdn.example/m.m3u8',
        );
    });
});

describe('viewer capability parsing', () => {
    it('reads viewerToken and userId from a capabilities frame', () => {
        expect(
            parseViewerCapability({
                type: 'session:capabilities',
                viewerToken: 'vt-1',
                userId: 'u-1',
            }),
        ).toEqual({ token: 'vt-1', uid: 'u-1' });
    });

    it('rejects frames missing either field', () => {
        expect(
            parseViewerCapability({ type: 'session:capabilities', viewerToken: 'vt-1' }),
        ).toBeNull();
        expect(parseViewerCapability({ type: 'session:capabilities', userId: 'u-1' })).toBeNull();
        expect(parseViewerCapability({ type: 'session:capabilities' })).toBeNull();
    });
});

describe('snapshot item mime type', () => {
    it('reads the flattened localMimeType extra for local files', () => {
        const item = parseSnapshotItem({
            id: 'item-1',
            name: 'clip.mp4',
            sourceUrl: '',
            playableUrl: '/api/media/local/abc',
            localMimeType: 'video/mp4',
        });
        expect(item?.mimeType).toBe('video/mp4');
    });

    it('is null for URL items without the extra', () => {
        const item = parseSnapshotItem({
            id: 'item-2',
            name: 'remote',
            sourceUrl: 'https://cdn.example/v.mp4',
            playableUrl: 'https://cdn.example/v.mp4',
        });
        expect(item?.mimeType).toBeNull();
    });
});
