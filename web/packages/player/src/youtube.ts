import { guarded } from '@bakawatch/shared/utils/guard.ts';
// YouTube IFrame helpers: pure URL detection/id parsing and
// YouTube player-state → sync-event mapping. No DOM here; the component
// owns the YT.Player instance. Numeric states match the IFrame Player API
// reference (getPlayerState): -1 unstarted, 0 ended, 1 playing, 2 paused,
// 3 buffering, 5 cued.
export const YOUTUBE_PLAYER_STATE = {
    buffering: 3,
    cued: 5,
    ended: 0,
    paused: 2,
    playing: 1,
    unstarted: -1,
} as const;

const YOUTUBE_HOSTS = ['youtube.com', 'youtu.be', 'youtube-nocookie.com'] as const;

const ID_PATH_PREFIXES = new Set(['embed', 'shorts', 'live', 'v']);

function parseUrl(raw: string): URL | null {
    return guarded(
        'youtube.parseUrl:',
        () => {
            return new URL(raw);
        },
        null,
    );
}

function isYouTubeHost(host: string): boolean {
    return YOUTUBE_HOSTS.some((known) => host === known || host.endsWith(`.${known}`));
}

function cleanId(candidate: string | null): string | null {
    if (!candidate) {
        return null;
    }
    const id = candidate.trim();
    return /^[A-Za-z0-9_-]{6,}$/.test(id) ? id : null;
}

function pathSegments(url: URL): string[] {
    return url.pathname.split('/').filter(Boolean);
}

// youtu.be/<id>: the first non-empty path segment is the id.
function idFromShortUrl(url: URL): string | null {
    return cleanId(pathSegments(url).find(Boolean) ?? null);
}

// /embed/<id>, /shorts/<id>, /live/<id>, /v/<id> and watch?v=<id>.
function idFromPathOrQuery(url: URL): string | null {
    const parts = pathSegments(url);
    if (parts.length >= 2 && ID_PATH_PREFIXES.has(parts[0]?.toLowerCase() ?? '')) {
        return cleanId(parts[1] ?? null);
    }
    return cleanId(url.searchParams.get('v'));
}

// Video id from watch?v=, youtu.be/, /embed/, /shorts/, /live/ and /v/
// URLs. Null for non-YouTube URLs and for URLs without a usable id.
export function extractYouTubeVideoId(rawUrl: string): string | null {
    const url = parseUrl(rawUrl.trim());
    if (!url) {
        return null;
    }
    const host = url.hostname.toLowerCase();
    if (!isYouTubeHost(host)) {
        return null;
    }
    if (host === 'youtu.be' || host.endsWith('.youtu.be')) {
        return idFromShortUrl(url);
    }
    return idFromPathOrQuery(url);
}

// Local sync events the YouTube component emits, reusing the HLS player's
// vocabulary: PLAYING → local-play, PAUSED/ENDED → local-pause (the room
// converges paused at the end, like a natural pause). Buffering, cueing
// and unstarted map to presence state, not to sync events.
type YouTubeSyncEvent = 'local-play' | 'local-pause';

export function youtubeStateToSyncEvent(state: number): YouTubeSyncEvent | null {
    if (state === YOUTUBE_PLAYER_STATE.playing) {
        return 'local-play';
    }
    if (state === YOUTUBE_PLAYER_STATE.paused || state === YOUTUBE_PLAYER_STATE.ended) {
        return 'local-pause';
    }
    return null;
}
