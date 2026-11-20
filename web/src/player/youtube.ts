// YouTube IFrame helpers (SYNC-115): pure URL detection/id parsing and
// YouTube player-state → sync-event mapping. No DOM here; the component
// owns the YT.Player instance. Numeric states match the IFrame Player API
// reference (getPlayerState): -1 unstarted, 0 ended, 1 playing, 2 paused,
// 3 buffering, 5 cued.
export const YOUTUBE_PLAYER_STATE = {
    unstarted: -1,
    ended: 0,
    playing: 1,
    paused: 2,
    buffering: 3,
    cued: 5,
} as const;

const YOUTUBE_HOSTS = ['youtube.com', 'youtu.be', 'youtube-nocookie.com'] as const;

const ID_PATH_PREFIXES = new Set(['embed', 'shorts', 'live', 'v']);

function hostOf(rawUrl: string): string | null {
    try {
        return new URL(rawUrl.trim()).hostname.toLowerCase();
    } catch {
        return null;
    }
}

function isYouTubeHost(host: string): boolean {
    return YOUTUBE_HOSTS.some((known) => host === known || host.endsWith(`.${known}`));
}

// True for youtube.com, youtu.be and youtube-nocookie.com URLs (including
// subdomains like m. or music.), regardless of path.
export function isYouTubeUrl(rawUrl: string): boolean {
    const host = hostOf(rawUrl);
    return host !== null && isYouTubeHost(host);
}

function cleanId(candidate: string | null): string | null {
    if (!candidate) {
        return null;
    }
    const id = candidate.trim();
    return /^[A-Za-z0-9_-]{6,}$/.test(id) ? id : null;
}

// Video id from watch?v=, youtu.be/, /embed/, /shorts/, /live/ and /v/
// URLs. Null for non-YouTube URLs and for URLs without a usable id.
export function extractYouTubeVideoId(rawUrl: string): string | null {
    const trimmed = rawUrl.trim();
    let url: URL;
    try {
        url = new URL(trimmed);
    } catch {
        return null;
    }
    const host = url.hostname.toLowerCase();
    if (!isYouTubeHost(host)) {
        return null;
    }
    if (host === 'youtu.be' || host.endsWith('.youtu.be')) {
        return cleanId(url.pathname.split('/').filter(Boolean)[0] ?? null);
    }
    const parts = url.pathname.split('/').filter(Boolean);
    if (parts.length >= 2 && ID_PATH_PREFIXES.has(parts[0]?.toLowerCase() ?? '')) {
        return cleanId(parts[1] ?? null);
    }
    return cleanId(url.searchParams.get('v'));
}

// Local sync events the YouTube component emits, reusing the HLS player's
// vocabulary: PLAYING → local-play, PAUSED/ENDED → local-pause (the room
// converges paused at the end, like a natural pause). Buffering, cueing
// and unstarted map to presence state, not to sync events.
export type YouTubeSyncEvent = 'local-play' | 'local-pause';

export function youtubeStateToSyncEvent(state: number): YouTubeSyncEvent | null {
    if (state === YOUTUBE_PLAYER_STATE.playing) {
        return 'local-play';
    }
    if (state === YOUTUBE_PLAYER_STATE.paused || state === YOUTUBE_PLAYER_STATE.ended) {
        return 'local-pause';
    }
    return null;
}

export function isYouTubeBuffering(state: number): boolean {
    return state === YOUTUBE_PLAYER_STATE.buffering;
}
