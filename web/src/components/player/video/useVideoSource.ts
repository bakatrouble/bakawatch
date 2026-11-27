// Source loading for the Video.js wrapper: engine choice (HLS or progressive),
// the HEAD probe for extensionless proxy URLs, and the CORS mode a cross-origin
// source needs so its frames can be read (the room's ambient glow samples
// them). A host without CORS headers refuses that load; the source is then
// retried once without the attribute, playback first.
import { nextTick, ref } from 'vue';
import { recordMediaSpan } from '../../../telemetry/media-span';
import type { PlayableMedia } from './useVideoJsControls';
import { isCrossOriginSource, isHlsMime, sourceForLoaded } from './video-source';

/** The hlsjs media element: a source property instead of a URL. */
export interface HlsJsMedia extends PlayableMedia {
    source: { src: string; type?: string } | null;
}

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
}

export function useVideoSource(options: VideoSourceOptions) {
    const pageOrigin = options.pageOrigin ?? window.location.origin;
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

    // Latest request wins: a slow HEAD for an old source never overwrites a newer one.
    let sourceSeq = 0;
    function applySource(): void {
        const src = options.src();
        if (src === '') {
            return;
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
        options.onError();
    }

    // Drop any in-flight load (the media element is going away).
    function cancel(): void {
        sourceSeq += 1;
    }

    return { isHlsMedia, crossOrigin, applySource, onMediaError, cancel };
}
