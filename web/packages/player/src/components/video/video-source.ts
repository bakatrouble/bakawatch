import { guarded, guardedAsync } from '@bakawatch/shared/utils/guard.ts';
// Source resolution for the Video.js v10 wrapper: HLS vs progressive by
// flag, the HEAD probe for proxied extensionless proxy URLs, and the HLS
// MIME check that picks the hlsjs engine for manifest payloads behind
// extensionless proxy URLs. No DOM or player access, so it stays small.
interface LoadedSource {
    src: string;
    type?: string;
}

// Extensionless local sources need an explicit MIME type or the engine
// rejects them before any byte loads; HLS keeps its own type.
function sourceFor(src: string, hls: boolean, mimeType: string | null): LoadedSource {
    if (hls) {
        return { src, type: 'application/x-mpegURL' };
    }
    return mimeType ? { src, type: mimeType } : { src };
}

// Progressive proxy URLs (the proxy path prefix) have no extension and no
// MIME type. Ask the proxy for the upstream Content-Type with a HEAD
// request first.
async function proxyContentType(src: string): Promise<string | null> {
    return guardedAsync<string | null>(
        async () => {
            const res = await fetch(src, { credentials: 'same-origin', method: 'HEAD' });
            const type = res.headers.get('content-type')?.split(';')[0].trim() ?? '';
            const playable =
                type.startsWith('video/') ||
                type.startsWith('audio/') ||
                type === 'application/vnd.apple.mpegurl' ||
                type === 'application/x-mpegurl';
            return playable ? type : null;
        },
        (error) => {
            console.error('video-source.proxyContentType:', error);
            return null;
        },
    );
}

export async function sourceForLoaded(
    src: string,
    hls: boolean,
    mimeType: string | null,
): Promise<LoadedSource> {
    if (hls || mimeType || !src.startsWith('/api/media/proxy/')) {
        return sourceFor(src, hls, mimeType);
    }
    const type = await proxyContentType(src);
    return type ? { src, type } : { src };
}

export function isHlsMime(type: string | null | undefined): boolean {
    const mime = (type ?? '').split(';', 1)[0].trim().toLowerCase();
    return mime === 'application/vnd.apple.mpegurl' || mime === 'application/x-mpegurl';
}

// A cross-origin source needs CORS mode on the media element for its frames to
// be readable (the room's ambient glow samples them). Blob and data sources are
// same-origin by construction; anything that fails to parse is not treated as
// cross-origin.
export function isCrossOriginSource(src: string, pageOrigin: string): boolean {
    if (src === '' || src.startsWith('blob:') || src.startsWith('data:')) {
        return false;
    }
    return guarded(
        'video-source.isCrossOriginSource:',
        () => new URL(src, pageOrigin).origin !== pageOrigin,
        false,
    );
}
