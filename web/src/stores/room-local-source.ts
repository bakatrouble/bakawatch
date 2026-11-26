// Viewer capability for local-file playback: the range route needs
// ?vt=<viewerToken>&uid=<userId>, both from session:capabilities (minted on
// join, rotated by viewer:remint). Pure functions, kept out of the room store.
import type { WireMessage } from '../realtime/ws';

// Stored raw, never guessed.
export interface ViewerCapability {
    token: string;
    uid: string;
}

export function parseViewerCapability(frame: WireMessage): ViewerCapability | null {
    const token = typeof frame.viewerToken === 'string' ? frame.viewerToken : null;
    const uid = typeof frame.userId === 'string' ? frame.userId : null;
    return token && token !== '' && uid && uid !== '' ? { token, uid } : null;
}

// Local-file source: append the viewer capability to the stored range-route
// path. Without a token the player gets '' (never a guess); non-local URLs
// pass through untouched.
// HLS sources: a manifest URL (.m3u8, any query or fragment), or the local ABR
// master path /api/media/local/{id}/hls (the server's playableUrl after an ABR
// publish, which has no extension). Used by every page that picks the HLS
// engine, so the three call sites agree.
const LOCAL_HLS_PATH = /^\/api\/media\/local\/[^/?#]+\/hls(?:[?#]|$)/;

export function isHlsSource(src: string): boolean {
    return /\.m3u8(?:[?#]|$)/i.test(src) || LOCAL_HLS_PATH.test(src);
}

export function buildLocalSource(path: string, capability: ViewerCapability | null): string | null {
    if (!path.startsWith('/api/media/local/')) {
        return path;
    }
    if (!capability) {
        return '';
    }
    const sep = path.includes('?') ? '&' : '?';
    return `${path}${sep}vt=${encodeURIComponent(capability.token)}&uid=${encodeURIComponent(capability.uid)}`;
}
