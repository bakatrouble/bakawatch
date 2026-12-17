// Source loading for the Video.js wrapper: engine choice (HLS or progressive),
// the HEAD probe for extensionless proxy URLs, and the CORS mode a cross-origin
// source needs so its frames can be read (the room's ambient glow samples
// them). A host without CORS headers refuses that load; the source is then
// retried once without the attribute, playback first.

import { recordMediaSpan } from '@bakawatch/shared/telemetry/media-span.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { type Ref, nextTick, ref } from 'vue';

import type { PlayableMedia } from './useVideoJsControls';
import { isCrossOriginSource, isHlsMime, sourceForLoaded } from './video-source';

/** The hlsjs media element: a source property instead of a URL. */
export interface HlsJsMedia extends PlayableMedia {
    source: { src: string; type?: string } | null;
}

const PROXY_PREFIX = '/api/media/proxy/';

interface VideoSourceOptions {
    /** The source to play. */
    src: () => string;
    /** Extension-based HLS decision (the probe's answer for proxy URLs). */
    useHls: () => boolean;
    /** Explicit MIME type for extensionless local sources. */
    mimeType: () => string | null;
    /** The mounted media element. */
    media: () => PlayableMedia | null;
    /** A source that truly failed (not just the CORS attempt). */
    onError: () => void;
    /** Origin to compare sources against; the page's by default. */
    pageOrigin?: string;
    /** Fetch used for the proxy status probe; the global fetch by default. */
    fetchImpl?: typeof fetch;
}

interface VideoSourceState {
    /** A source that already refused CORS: retried plainly from then on. */
    corsRejectedFor: string | null;
    /** Whether the media element loads the source in CORS mode. */
    crossOrigin: Ref<boolean>;
    fetchStatus: typeof fetch;
    /** The resolved playback engine. */
    isHlsMedia: Ref<boolean>;
    pageOrigin: string;
    /** Latest request wins: a slow HEAD for an old source never overwrites a newer one. */
    sourceSeq: number;
}

type LoadedSource = Awaited<ReturnType<typeof sourceForLoaded>>;

function createState(options: VideoSourceOptions): VideoSourceState {
    return {
        corsRejectedFor: null,
        crossOrigin: ref(false),
        fetchStatus: options.fetchImpl ?? fetch,
        isHlsMedia: ref(options.useHls()),
        pageOrigin: options.pageOrigin ?? window.location.origin,
        sourceSeq: 0,
    };
}

function wantsCrossOrigin(
    src: string,
    corsRejectedFor: string | null,
    pageOrigin: string,
): boolean {
    return src !== corsRejectedFor && isCrossOriginSource(src, pageOrigin);
}

// One-byte GET of a proxy source. The body is dropped unread.
async function proxyStatus(state: VideoSourceState, src: string): Promise<number | null> {
    return guardedAsync(
        async () => {
            const response = await state.fetchStatus(src, { headers: { Range: 'bytes=0-0' } });
            void response.body?.cancel();
            return response.status;
        },
        (error) => {
            console.error('useVideoSource.proxyStatus:', error);
            return null;
        },
    );
}

// A failed proxy source. A 409 means the item's upstream link expired. The
// server re-resolves it and reports the refresh in the room (the item's
// ingest status); the refreshed link arrives as a new source, so this viewer
// only waits. Any other answer is a real failure.
async function onProxyError(
    options: VideoSourceOptions,
    state: VideoSourceState,
    src: string,
): Promise<void> {
    const status = await proxyStatus(state, src);
    if (src !== options.src() || status === 409) {
        return;
    }
    options.onError();
}

// hls.js reports a fatal load failure as an ErrorEvent whose `error.data` holds
// the failed response. Its status is the answer for the request that failed,
// which can be a variant playlist rather than the source URL the probe checks.
function failedResponseStatus(event: Event | undefined): number | null {
    if (!(event instanceof ErrorEvent)) {
        return null;
    }
    const failure = event.error as { data?: { response?: { code?: unknown } } } | null;
    const code = failure?.data?.response?.code;
    return typeof code === 'number' ? code : null;
}

// Switch the engine ref, then wait a tick so the media element is re-rendered
// before the source is assigned. False when a newer request took over meanwhile.
async function syncEngine(state: VideoSourceState, hls: boolean, seq: number): Promise<boolean> {
    if (hls === state.isHlsMedia.value) {
        return true;
    }
    state.isHlsMedia.value = hls;
    await nextTick();
    return seq === state.sourceSeq;
}

// Same for the CORS attribute: it must be in place before the source is assigned.
async function syncCors(state: VideoSourceState, cors: boolean, seq: number): Promise<boolean> {
    if (cors === state.crossOrigin.value) {
        return true;
    }
    state.crossOrigin.value = cors;
    await nextTick();
    return seq === state.sourceSeq;
}

// Drop any in-flight load (the media element is going away, or its source was cleared).
function cancelLoad(state: VideoSourceState): void {
    state.sourceSeq += 1;
}

function assignSource(
    options: VideoSourceOptions,
    state: VideoSourceState,
    source: LoadedSource,
): void {
    const media = options.media();
    if (!media) {
        return;
    }
    // Media mid-rebuild; the next snapshot retries.
    guarded(
        'useVideoSource.assignSource:',
        () => {
            if (state.isHlsMedia.value) {
                (media as HlsJsMedia).source = { src: source.src, type: source.type };
            } else {
                (media as HTMLVideoElement).src = source.src;
            }
        },
        undefined,
    );
}

async function applyLoadedSource(
    options: VideoSourceOptions,
    state: VideoSourceState,
    request: { seq: number; source: LoadedSource; src: string },
): Promise<void> {
    const { seq, source, src } = request;
    // An HLS manifest behind an extensionless proxy URL needs the hlsjs
    // engine, which native playback cannot handle.
    const hls = options.useHls() || isHlsMime(source.type);
    if (!(await syncEngine(state, hls, seq))) {
        return;
    }
    // MSE sources (hlsjs) read the same either way, so only progressive
    // ones take CORS mode.
    const cors = !hls && wantsCrossOrigin(src, state.corsRejectedFor, state.pageOrigin);
    if (!(await syncCors(state, cors, seq))) {
        return;
    }
    assignSource(options, state, source);
}

async function loadSource(
    options: VideoSourceOptions,
    state: VideoSourceState,
    request: { seq: number; src: string },
): Promise<void> {
    const { seq, src } = request;
    const source = await sourceForLoaded(src, options.useHls(), options.mimeType());
    if (seq !== state.sourceSeq) {
        return;
    }
    void applyLoadedSource(options, state, { seq, source, src });
}

function applySource(options: VideoSourceOptions, state: VideoSourceState): void {
    const src = options.src();
    if (src === '') {
        // A cleared source drops any load still in flight, so its late
        // answer cannot assign the old source back onto the element.
        cancelLoad(state);
        return;
    }
    const seq = ++state.sourceSeq;
    void loadSource(options, state, { seq, src });
}

function retryWithoutCors(options: VideoSourceOptions, state: VideoSourceState, src: string): void {
    recordMediaSpan(
        'player.media-retry',
        { 'media.hls': state.isHlsMedia.value, 'media.retry': 'cors' },
        false,
    );
    state.corsRejectedFor = src;
    state.crossOrigin.value = false;
    // The attribute has to be gone before the source is assigned again.
    options.media()?.removeAttribute('crossorigin');
    applySource(options, state);
}

// A load refused in CORS mode (a host without CORS headers) is retried
// without the attribute; the glow stays off for that source.
function onMediaError(options: VideoSourceOptions, state: VideoSourceState, event?: Event): void {
    const src = options.src();
    // An expired link: the server refreshes it and the room shows that status.
    if (src.startsWith(PROXY_PREFIX) && failedResponseStatus(event) === 409) {
        return;
    }
    if (state.crossOrigin.value && state.corsRejectedFor !== src) {
        retryWithoutCors(options, state, src);
        return;
    }
    if (src.startsWith(PROXY_PREFIX)) {
        void onProxyError(options, state, src);
        return;
    }
    options.onError();
}

export function useVideoSource(options: VideoSourceOptions) {
    const state = createState(options);
    return {
        applySource: () => applySource(options, state),
        cancel: () => cancelLoad(state),
        crossOrigin: state.crossOrigin,
        isHlsMedia: state.isHlsMedia,
        onMediaError: (event?: Event) => onMediaError(options, state, event),
    };
}
