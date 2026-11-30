// Source loading for the Video.js wrapper: engine choice (HLS or progressive),
// the HEAD probe for extensionless proxy URLs, and the CORS mode a cross-origin
// source needs so its frames can be read (the room's ambient glow samples
// them). A host without CORS headers refuses that load; the source is then
// retried once without the attribute, playback first.

import { recordMediaSpan } from '@bakawatch/shared/telemetry/media-span.ts';
import { nextTick, ref } from 'vue';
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

export function useVideoSource(options: VideoSourceOptions) {
    const pageOrigin = options.pageOrigin ?? window.location.origin;
    const fetchStatus = options.fetchImpl ?? fetch;
    // The proxy source whose re-resolve is awaited, and the bound on that wait.
    let resolvingSrc: string | null = null;
    let resolvingTimer: ReturnType<typeof setTimeout> | null = null;
    // The resolved playback engine: the useHls prop (extension-based URLs) plus
    // extensionless proxy URLs whose probed Content-Type is an HLS manifest.
    const isHlsMedia = ref(options.useHls());
    // Whether the media element loads the source in CORS mode.
    const crossOrigin = ref(false);
    // A source that already refused CORS: retried plainly from then on.
    let corsRejectedFor: string | null = null;

    function wantsCrossOrigin(src: string): boolean {
        return src !== corsRejectedFor && isCrossOriginSource(src, pageOrigin);
    }

    function clearResolving(): void {
        resolvingSrc = null;
        if (resolvingTimer !== null) {
            clearTimeout(resolvingTimer);
            resolvingTimer = null;
        }
    }

    // One-byte GET of a proxy source. An expired upstream link answers 409,
    // and that answer starts the server-side re-resolve. The body is dropped unread.
    async function proxyStatus(src: string): Promise<number | null> {
        try {
            const response = await fetchStatus(src, { headers: { Range: 'bytes=0-0' } });
            void response.body?.cancel();
            return response.status;
        } catch {
            return null;
        }
    }

    // A failed proxy source: a 409 means the item's link expired and the server
    // is re-resolving it, so the viewer sees "resolving" until the new source
    // arrives (applySource clears it). Any other answer is a real failure. The
    // wait is bounded by RESOLVING_TIMEOUT_MS.
    async function onProxyError(src: string): Promise<void> {
        const status = await proxyStatus(src);
        if (src !== options.src()) {
            return;
        }
        if (status !== 409 || options.onResolving === undefined) {
            options.onError();
            return;
        }
        clearResolving();
        resolvingSrc = src;
        options.onResolving();
        resolvingTimer = setTimeout(() => {
            resolvingTimer = null;
            if (resolvingSrc === src) {
                resolvingSrc = null;
                options.onError();
            }
        }, RESOLVING_TIMEOUT_MS);
    }

    // Latest request wins: a slow HEAD for an old source never overwrites a newer one.
    let sourceSeq = 0;
    function applySource(): void {
        const src = options.src();
        if (src === '') {
            return;
        }
        if (src !== resolvingSrc) {
            clearResolving();
        }
        const seq = ++sourceSeq;
        void sourceForLoaded(src, options.useHls(), options.mimeType()).then(async (source) => {
            if (seq !== sourceSeq) {
                return;
            }
            // An HLS manifest behind an extensionless proxy URL needs the hlsjs
            // engine, which native playback cannot handle.
            const hls = options.useHls() || isHlsMime(source.type);
            if (hls !== isHlsMedia.value) {
                isHlsMedia.value = hls;
                await nextTick();
                if (seq !== sourceSeq) {
                    return;
                }
            }
            // The attribute must be in place before the source is assigned.
            // MSE sources (hlsjs) read the same either way, so only progressive
            // ones take CORS mode.
            const cors = !hls && wantsCrossOrigin(src);
            if (cors !== crossOrigin.value) {
                crossOrigin.value = cors;
                await nextTick();
                if (seq !== sourceSeq) {
                    return;
                }
            }
            const media = options.media();
            if (!media) {
                return;
            }
            try {
                if (isHlsMedia.value) {
                    (media as HlsJsMedia).source = { src: source.src, type: source.type };
                } else {
                    (media as HTMLVideoElement).src = source.src;
                }
            } catch {
                // Media mid-rebuild; the next snapshot retries.
            }
        });
    }

    // A load refused in CORS mode (a host without CORS headers) is retried
    // without the attribute; the glow stays off for that source.
    function onMediaError(): void {
        const src = options.src();
        if (crossOrigin.value && corsRejectedFor !== src) {
            recordMediaSpan(
                'player.media-retry',
                { 'media.retry': 'cors', 'media.hls': isHlsMedia.value },
                false,
            );
            corsRejectedFor = src;
            crossOrigin.value = false;
            // The attribute has to be gone before the source is assigned again.
            options.media()?.removeAttribute('crossorigin');
            applySource();
            return;
        }
        if (src.startsWith(PROXY_PREFIX)) {
            void onProxyError(src);
            return;
        }
        options.onError();
    }

    // Drop any in-flight load (the media element is going away).
    function cancel(): void {
        sourceSeq += 1;
        clearResolving();
    }

    return { isHlsMedia, crossOrigin, applySource, onMediaError, cancel };
}
