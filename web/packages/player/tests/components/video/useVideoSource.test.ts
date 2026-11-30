import { describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import type { PlayableMedia } from '../../../src/components/video/useVideoJsControls';
import { RESOLVING_TIMEOUT_MS, useVideoSource } from '../../../src/components/video/useVideoSource';

const PAGE = 'http://127.0.0.1:4321';

interface FakeMedia extends PlayableMedia {
    src: string;
    attributeMap: Map<string, string>;
}

function fakeMedia(): FakeMedia {
    const element = {
        src: '',
        attributeMap: new Map<string, string>(),
        play: () => Promise.resolve(),
        pause: () => undefined,
        muted: false,
        paused: true,
        currentTime: 0,
        playbackRate: 1,
        setAttribute(name: string, value: string) {
            element.attributeMap.set(name, value);
        },
        removeAttribute(name: string) {
            element.attributeMap.delete(name);
        },
    };
    return element as unknown as FakeMedia;
}

/** Let the source promise and the attribute's render settle. */
async function settle(): Promise<void> {
    for (let index = 0; index < 6; index += 1) {
        await nextTick();
        await Promise.resolve();
    }
}

describe('useVideoSource', () => {
    it('loads a cross-origin source in CORS mode', async () => {
        const media = fakeMedia();
        const source = useVideoSource({
            src: () => 'http://127.0.0.1:4421/cors/long.webm',
            useHls: () => false,
            mimeType: () => null,
            media: () => media,
            onError: () => undefined,
            pageOrigin: PAGE,
        });
        source.applySource();
        await settle();
        expect(source.crossOrigin.value).toBe(true);
        expect(media.src).toBe('http://127.0.0.1:4421/cors/long.webm');
    });

    it('leaves same-origin and MSE sources alone', async () => {
        const media = fakeMedia();
        const sameOrigin = useVideoSource({
            src: () => '/api/media/proxy/token',
            useHls: () => false,
            mimeType: () => null,
            media: () => media,
            onError: () => undefined,
            pageOrigin: PAGE,
        });
        sameOrigin.applySource();
        await settle();
        expect(sameOrigin.crossOrigin.value).toBe(false);

        const media2 = fakeMedia();
        const hls = useVideoSource({
            src: () => 'https://cdn.example/master.m3u8',
            useHls: () => true,
            mimeType: () => null,
            media: () => media2,
            onError: () => undefined,
            pageOrigin: PAGE,
        });
        hls.applySource();
        await settle();
        expect(hls.isHlsMedia.value).toBe(true);
        expect(hls.crossOrigin.value).toBe(false);
    });

    it('retries a refused CORS load plainly, once, then reports the error', async () => {
        const media = fakeMedia();
        const onError = vi.fn();
        const source = useVideoSource({
            src: () => 'http://127.0.0.1:4421/no-cors/short.webm',
            useHls: () => false,
            mimeType: () => null,
            media: () => media,
            onError,
            pageOrigin: PAGE,
        });
        source.applySource();
        await settle();
        expect(source.crossOrigin.value).toBe(true);
        media.setAttribute('crossorigin', 'anonymous');

        source.onMediaError();
        await settle();
        expect(source.crossOrigin.value).toBe(false);
        expect(media.attributeMap.has('crossorigin')).toBe(false);
        expect(media.src).toBe('http://127.0.0.1:4421/no-cors/short.webm');
        expect(onError).not.toHaveBeenCalled();

        source.onMediaError();
        expect(onError).toHaveBeenCalledTimes(1);
    });

    it('does not retry a source twice', async () => {
        const media = fakeMedia();
        const source = useVideoSource({
            src: () => 'http://127.0.0.1:4421/no-cors/short.webm',
            useHls: () => false,
            mimeType: () => null,
            media: () => media,
            onError: () => undefined,
            pageOrigin: PAGE,
        });
        source.applySource();
        await settle();
        source.onMediaError();
        await settle();
        // A later load of the same source never asks for CORS mode again.
        source.applySource();
        await settle();
        expect(source.crossOrigin.value).toBe(false);
    });

    function statusFetch(status: number): typeof fetch {
        return vi.fn(async () => ({ status, body: null }) as unknown as Response) as typeof fetch;
    }

    it('reports a proxy 409 as resolving, not as an error', async () => {
        const onError = vi.fn();
        const onResolving = vi.fn();
        const source = useVideoSource({
            src: () => '/api/media/proxy/tok',
            useHls: () => false,
            mimeType: () => null,
            media: () => fakeMedia(),
            onError,
            onResolving,
            fetchImpl: statusFetch(409),
            pageOrigin: PAGE,
        });
        source.onMediaError();
        await settle();
        expect(onResolving).toHaveBeenCalledTimes(1);
        expect(onError).not.toHaveBeenCalled();
    });

    it('reports any other proxy failure as an error', async () => {
        const onError = vi.fn();
        const onResolving = vi.fn();
        const source = useVideoSource({
            src: () => '/api/media/proxy/tok',
            useHls: () => false,
            mimeType: () => null,
            media: () => fakeMedia(),
            onError,
            onResolving,
            fetchImpl: statusFetch(502),
            pageOrigin: PAGE,
        });
        source.onMediaError();
        await settle();
        expect(onResolving).not.toHaveBeenCalled();
        expect(onError).toHaveBeenCalledTimes(1);
    });

    it('gives up on a resolve that never delivers a new source', async () => {
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
        try {
            const onError = vi.fn();
            const source = useVideoSource({
                src: () => '/api/media/proxy/tok',
                useHls: () => false,
                mimeType: () => null,
                media: () => fakeMedia(),
                onError,
                onResolving: () => undefined,
                fetchImpl: statusFetch(409),
                pageOrigin: PAGE,
            });
            source.onMediaError();
            await settle();
            expect(onError).not.toHaveBeenCalled();
            vi.advanceTimersByTime(RESOLVING_TIMEOUT_MS);
            expect(onError).toHaveBeenCalledTimes(1);
        } finally {
            vi.useRealTimers();
        }
    });
});
