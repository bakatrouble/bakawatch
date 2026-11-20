// English labels for room action-log entries. The server records internal codes
// (playback:seek, playlist.advance, ...) with a detail object; the frontend turns
// them into readable lines here. Unknown codes fall back to a humanized code, so a
// new server action is still shown.
import type { ActionLogEntry } from './actionLogParse';

type Detail = Record<string, unknown>;

function detailOf(entry: ActionLogEntry): Detail {
    return typeof entry.payload === 'object' && entry.payload !== null
        ? (entry.payload as Detail)
        : {};
}

function num(value: unknown): number | null {
    return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function str(value: unknown): string | null {
    return typeof value === 'string' && value !== '' ? value : null;
}

/** Milliseconds as m:ss (or h:mm:ss past an hour). */
export function formatPosition(ms: number | null): string {
    if (ms === null || ms < 0) {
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

const LOOP_MODES: Record<string, string> = { off: 'off', once: 'once', always: 'always' };

function describeLoop(detail: Detail): string {
    const scope = str(detail.scope) === 'playlist' ? 'Playlist loop' : 'Video loop';
    const next = str(detail.nextMode);
    const mode = next !== null ? (LOOP_MODES[next] ?? next) : 'changed';
    return `${scope} set to ${mode}`;
}

/** Humanize an unknown code: `local-media:ready` -> `Local media ready`. */
export function humanizeCode(code: string): string {
    const words = code.replace(/[:._-]+/g, ' ').trim();
    return words.charAt(0).toUpperCase() + words.slice(1);
}

/** One English line for a log entry. */
export function describeAction(entry: ActionLogEntry): string {
    const detail = detailOf(entry);
    switch (entry.action) {
        case 'playback:pause':
            return `Paused at ${formatPosition(num(detail.atMs))}`;
        case 'playback:unpause':
            return `Playing from ${formatPosition(num(detail.atMs))}`;
        case 'playback:seek':
            return `Seeked to ${formatPosition(num(detail.toMs))}`;
        case 'playback:rate': {
            const rate = num(detail.playbackRate);
            return rate === null ? 'Speed changed' : `Speed set to ${rate}×`;
        }
        case 'playback:loop':
            return describeLoop(detail);
        case 'playlist.add':
            return 'Media added';
        case 'playlist.remove':
            return 'Item removed';
        case 'playlist.select':
            return typeof detail.index === 'number'
                ? `Item ${detail.index + 1} selected`
                : 'Item selected';
        case 'playlist.reorder':
            return 'Playlist reordered';
        case 'playlist.rename':
            return `Item renamed to ${str(detail.name) ?? 'an empty name'}`;
        case 'playlist.retry':
            return 'Item retried';
        case 'playlist.resolve':
            return str(detail.status) === 'error'
                ? `Media could not be loaded${str(detail.error) ? `: ${str(detail.error)}` : ''}`
                : 'Media loaded';
        case 'playlist.item_duration':
            return 'Duration recorded';
        case 'playlist.advance':
            return str(detail.reason) === 'ended'
                ? 'Finished; next item started'
                : 'Skipped; next item started';
        case 'playlist.refresh':
            return 'Media link refreshed';
        case 'ownership.transferred':
            return 'Room ownership transferred';
        case 'room.delete':
            return 'Room deleted';
        default:
            return humanizeCode(entry.action);
    }
}
