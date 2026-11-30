// English labels for room action-log entries. The server records internal codes
// (playback:seek, playlist.advance, ...) with a typed payload; the frontend
// turns them into readable lines here. Unknown codes fall back to a humanized
// code, so an action this client does not model is still shown.
import type { ActionLogEntry } from './actionLogParse';

/** Milliseconds as m:ss (or h:mm:ss past an hour). */
function formatPosition(ms: number | null): string {
    if (ms === null || !Number.isFinite(ms) || ms < 0) {
        return '--:--';
    }
    const total = Math.floor(ms / 1000);
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor((total % 3600) / 60);
    const seconds = total % 60;
    const ss = seconds.toString().padStart(2, '0');
    if (hours > 0) {
        return `${hours}:${minutes.toString().padStart(2, '0')}:${ss}`;
    }
    return `${minutes}:${ss}`;
}

/** Humanize an unknown code: `local-media:ready` -> `Local media ready`. */
function humanizeCode(code: string): string {
    const words = code.replace(/[:._-]+/g, ' ').trim();
    return words.charAt(0).toUpperCase() + words.slice(1);
}

/** One English line for a log entry. */
export function describeAction(entry: ActionLogEntry): string {
    if (!entry.known) {
        return humanizeCode(entry.action);
    }
    return describeKnownAction(entry);
}

type KnownEntry = Extract<ActionLogEntry, { known: true }>;

function describeKnownAction(entry: KnownEntry): string {
    const playback = describePlaybackAction(entry);
    if (playback !== null) {
        return playback;
    }
    const playlist = describePlaylistAction(entry);
    if (playlist !== null) {
        return playlist;
    }
    return humanizeCode(entry.action);
}

function describePlaybackAction(entry: KnownEntry): string | null {
    switch (entry.action) {
        case 'playback:pause': {
            return `Paused at ${formatPosition(entry.payload.atMs)}`;
        }
        case 'playback:unpause': {
            return `Playing from ${formatPosition(entry.payload.atMs)}`;
        }
        case 'playback:seek': {
            return `Seeked to ${formatPosition(entry.payload.toMs)}`;
        }
        case 'playback:rate': {
            const rate = entry.payload.playbackRate;
            return Number.isFinite(rate) ? `Speed set to ${rate}×` : 'Speed changed';
        }
        case 'playback.skip':
        case 'playback.skip.cancelled':
        case 'playback.skip.undone':
        case 'playback:wait:start':
        case 'playback:wait:end': {
            return humanizeCode(entry.action);
        }
        default: {
            return null;
        }
    }
}

function describePlaylistAction(entry: KnownEntry): string | null {
    switch (entry.action) {
        case 'playlist.add': {
            return 'Media added';
        }
        case 'playlist.remove': {
            return 'Item removed';
        }
        case 'playlist.reorder': {
            return 'Playlist reordered';
        }
        case 'playlist.retry': {
            return 'Item retried';
        }
        case 'playlist.resolve': {
            return entry.payload.status === 'error'
                ? `Media could not be loaded${entry.payload.error ? `: ${entry.payload.error}` : ''}`
                : 'Media loaded';
        }
        case 'playlist.item_duration': {
            return 'Duration recorded';
        }
        case 'playlist.advance': {
            return entry.payload.reason === 'ended'
                ? 'Finished; next item started'
                : 'Skipped; next item started';
        }
        case 'playlist.item_error':
        case 'playlist.item_title': {
            return humanizeCode(entry.action);
        }
        default: {
            return null;
        }
    }
}
