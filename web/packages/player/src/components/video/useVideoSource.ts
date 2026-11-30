// Source loading for the Video.js wrapper: engine choice (HLS or progressive),
// the HEAD probe for extensionless proxy URLs, and the CORS mode a cross-origin
// source needs so its frames can be read (the room's ambient glow samples
// them). A host without CORS headers refuses that load; the source is then
// retried once without the attribute, playback first.

import { recordMediaSpan } from '@bakawatch/shared/telemetry/media-span.ts';
import { type Ref, nextTick, ref } from 'vue';

import type { PlayableMedia } from './useVideoJsControls';
import { isCrossOriginSource, isHlsMime, sourceForLoaded } from './video-source';

/** The hlsjs media element: a source property instead of a URL. */
export interface HlsJsMedia extends PlayableMedia {
    source: { src: string; type?: string } | null;
}

/** How long a proxy source may wait for its re-resolved link before it is an error. */
export const RESOLVING_TIMEOUT_MS = 30_000;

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
    /** A proxy source whose upstream link expired: the server is re-resolving it. */
    onResolving?: () => void;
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
    /** The proxy source whose re-resolve is awaited, and the bound on that wait. */
    resolvingSrc: string | null;
    resolvingTimer: ReturnType<typeof setTimeout> | null;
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
        resolvingSrc: null,
        resolvingTimer: null,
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

function clearResolving(state: VideoSourceState): void {
    state.resolvingSrc = null;
    if (state.resolvingTimer !== null) {
        clearTimeout(state.resolvingTimer);
        state.resolvingTimer = null;
    }
}

// One-byte GET of a proxy source. An expired upstream link answers 409,
// and that answer starts the server-side re-resolve. The body is dropped unread.
async function proxyStatus(state: VideoSourceState, src: string): Promise<number | null> {
    try {
        const response = await state.fetchStatus(src, { headers: { Range: 'bytes=0-0' } });
        void response.body?.cancel();
        return response.status;
    } catch {
        return null;
    }
}

function scheduleResolvingTimeout(
    options: VideoSourceOptions,
    state: VideoSourceState,
    src: string,
): void {
    state.resolvingTimer = setTimeout(() => {
        state.resolvingTimer = null;
        if (state.resolvingSrc === src) {
            state.resolvingSrc = null;
            options.onError();
        }
    }, RESOLVING_TIMEOUT_MS);
}

// A failed proxy source: a 409 means the item's link expired and the server
// is re-resolving it, so the viewer sees "resolving" until the new source
// arrives (applySource clears it). Any other answer is a real failure. The
// wait is bounded by RESOLVING_TIMEOUT_MS.
async function onProxyError(
    options: VideoSourceOptions,
    state: VideoSourceState,
    src: string,
): Promise<void> {
    const status = await proxyStatus(state, src);
    if (src !== options.src()) {
        return;
    }
    if (status !== 409 || options.onResolving === undefined) {
        options.onError();
        return;
    }
    clearResolving(state);
    state.resolvingSrc = src;
    options.onResolving();
    scheduleResolvingTimeout(options, state, src);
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

function assignSource(
    options: VideoSourceOptions,
    state: VideoSourceState,
    source: LoadedSource,
): void {
    const media = options.media();
    if (!media) {
        return;
    }
    try {
        if (state.isHlsMedia.value) {
            (media as HlsJsMedia).source = { src: source.src, type: source.type };
        } else {
            (media as HTMLVideoElement).src = source.src;
        }
    } catch {
        // Media mid-rebuild; the next snapshot retries.
    }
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
        return;
    }
    if (src !== state.resolvingSrc) {
        clearResolving(state);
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
function onMediaError(options: VideoSourceOptions, state: VideoSourceState): void {
    const src = options.src();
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

// Drop any in-flight load (the media element is going away).
function cancelLoad(state: VideoSourceState): void {
    state.sourceSeq += 1;
    clearResolving(state);
}

export function useVideoSource(options: VideoSourceOptions) {
    const state = createState(options);
    return {
        applySource: () => applySource(options, state),
        cancel: () => cancelLoad(state),
        crossOrigin: state.crossOrigin,
        isHlsMedia: state.isHlsMedia,
        onMediaError: () => onMediaError(options, state),
    };
}
