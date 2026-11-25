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
