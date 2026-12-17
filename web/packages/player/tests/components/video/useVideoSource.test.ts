import { describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';

import type { PlayableMedia } from '../../../src/components/video/useVideoJsControls';
import { useVideoSource } from '../../../src/components/video/useVideoSource';

const PAGE = 'http://127.0.0.1:4321';

interface FakeMedia extends PlayableMedia {
    src: string;
    attributeMap: Map<string, string>;
}

function fakeMedia(): FakeMedia {
    const element = {
        attributeMap: new Map<string, string>(),
        currentTime: 0,
        muted: false,
        pause: () => undefined,
        paused: true,
        play: () => Promise.resolve(),
        playbackRate: 1,
        removeAttribute(name: string) {
            element.attributeMap.delete(name);
        },
        setAttribute(name: string, value: string) {
            element.attributeMap.set(name, value);
        },
        src: '',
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

function createSource(media: FakeMedia, src: string, useHls: boolean) {
    return useVideoSource({
        media: () => media,
        mimeType: () => null,
        onError: () => undefined,
        pageOrigin: PAGE,
        src: () => src,
        useHls: () => useHls,
    });
}

function retrySource(media: FakeMedia, onError: () => void) {
    return useVideoSource({
        media: () => media,
        mimeType: () => null,
        onError,
        pageOrigin: PAGE,
        src: () => 'http://127.0.0.1:4421/no-cors/short.webm',
        useHls: () => false,
    });
}

function statusFetch(status: number): typeof fetch {
    return vi.fn(async () => ({ body: null, status }) as unknown as Response) as typeof fetch;
}

async function expectRetriedPlainly(
    media: FakeMedia,
    source: ReturnType<typeof useVideoSource>,
    onError: () => void,
): Promise<void> {
    media.setAttribute('crossorigin', 'anonymous');

    source.onMediaError();
    await settle();
    expect(source.crossOrigin.value).toBe(false);
    expect(media.attributeMap.has('crossorigin')).toBe(false);
    expect(media.src).toBe('http://127.0.0.1:4421/no-cors/short.webm');
    expect(onError).not.toHaveBeenCalled();
}

describe('useVideoSource', () => {
    it('loads a cross-origin source in CORS mode', async () => {
        const media = fakeMedia();
        const source = useVideoSource({
            media: () => media,
            mimeType: () => null,
            onError: () => undefined,
            pageOrigin: PAGE,
            src: () => 'http://127.0.0.1:4421/cors/long.webm',
            useHls: () => false,
        });
        source.applySource();
        await settle();
        expect(source.crossOrigin.value).toBe(true);
        expect(media.src).toBe('http://127.0.0.1:4421/cors/long.webm');
    });

    it('leaves same-origin and MSE sources alone', async () => {
        const media = fakeMedia();
        const sameOrigin = createSource(media, '/api/media/proxy/token', false);
        sameOrigin.applySource();
        await settle();
        expect(sameOrigin.crossOrigin.value).toBe(false);

        const hls = createSource(fakeMedia(), 'https://cdn.example/master.m3u8', true);
        hls.applySource();
        await settle();
        expect(hls.isHlsMedia.value).toBe(true);
        expect(hls.crossOrigin.value).toBe(false);
    });

    it('retries a refused CORS load plainly, once, then reports the error', async () => {
        const media = fakeMedia();
        const onError = vi.fn();
        const source = retrySource(media, onError);
        source.applySource();
        await settle();
        expect(source.crossOrigin.value).toBe(true);

        await expectRetriedPlainly(media, source, onError);

        source.onMediaError();
        expect(onError).toHaveBeenCalledTimes(1);
    });

    it('does not retry a source twice', async () => {
        const media = fakeMedia();
        const source = useVideoSource({
            media: () => media,
            mimeType: () => null,
            onError: () => undefined,
            pageOrigin: PAGE,
            src: () => 'http://127.0.0.1:4421/no-cors/short.webm',
            useHls: () => false,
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

    it('waits on a proxy 409 without an error: the server re-resolves and reports it', async () => {
        const onError = vi.fn();
        const source = useVideoSource({
            fetchImpl: statusFetch(409),
            media: () => fakeMedia(),
            mimeType: () => null,
            onError,
            pageOrigin: PAGE,
            src: () => '/api/media/proxy/tok',
            useHls: () => false,
        });
        source.onMediaError();
        await settle();
        expect(onError).not.toHaveBeenCalled();
    });

    it('reports any other proxy failure as an error', async () => {
        const onError = vi.fn();
        const source = useVideoSource({
            fetchImpl: statusFetch(502),
            media: () => fakeMedia(),
            mimeType: () => null,
            onError,
            pageOrigin: PAGE,
            src: () => '/api/media/proxy/tok',
            useHls: () => false,
        });
        source.onMediaError();
        await settle();
        expect(onError).toHaveBeenCalledTimes(1);
    });

    it('waits on an hls failure whose response was a proxy 409', () => {
        const onError = vi.fn();
        const source = useVideoSource({
            fetchImpl: statusFetch(200),
            media: () => fakeMedia(),
            mimeType: () => null,
            onError,
            pageOrigin: PAGE,
            src: () => '/api/media/proxy/master',
            useHls: () => true,
        });
        const failure = new ErrorEvent('error', {
            error: { data: { response: { code: 409 } } },
            message: 'level load failed',
        });
        source.onMediaError(failure);
        expect(onError).not.toHaveBeenCalled();
    });

    it('drops a load still in flight when the source is cleared', async () => {
        const media = fakeMedia();
        let src = 'http://127.0.0.1:4421/cors/long.webm';
        const source = useVideoSource({
            media: () => media,
            mimeType: () => null,
            onError: () => undefined,
            pageOrigin: PAGE,
            src: () => src,
            useHls: () => false,
        });
        source.applySource();
        src = '';
        source.applySource();
        await settle();
        expect(media.src).toBe('');
        expect(source.crossOrigin.value).toBe(false);
    });

    it('reports an hls failure that is not a proxy 409 as an error', async () => {
        const onError = vi.fn();
        const source = useVideoSource({
            fetchImpl: statusFetch(200),
            media: () => fakeMedia(),
            mimeType: () => null,
            onError,
            pageOrigin: PAGE,
            src: () => '/api/media/proxy/master',
            useHls: () => true,
        });
        const failure = new ErrorEvent('error', {
            error: { data: { response: { code: 500 } } },
            message: 'level load failed',
        });
        source.onMediaError(failure);
        await settle();
        expect(onError).toHaveBeenCalledTimes(1);
    });
});
