// The viewer's own stream, audio and caption choice per room item, kept in
// localStorage so it survives a server restart, a reload or a leave. The
// server keeps the same choice on the viewer's presence entry while they
// are in the room; this copy restores it when the entry is gone.
import type { StoredMediaPreference } from './media-choices';

const KEY_PREFIX = 'bakawatch.mediaChoice:';

function storageKey(roomId: string, itemId: string): string {
    return `${KEY_PREFIX}${roomId}:${itemId}`;
}

function storage(): Storage | null {
    try {
        return globalThis.localStorage ?? null;
    } catch {
        return null;
    }
}

function parse(raw: string): StoredMediaPreference | null {
    try {
        const value: unknown = JSON.parse(raw);
        if (typeof value !== 'object' || value === null) {
            return null;
        }
        const record = value as Record<string, unknown>;
        const pick = (key: string): string | null =>
            typeof record[key] === 'string' ? (record[key] as string) : null;
        return {
            streamId: pick('streamId'),
            textTrackId: pick('textTrackId'),
            audioTrackId: pick('audioTrackId'),
        };
    } catch {
        return null;
    }
}

/** The saved choice for one item of one room, or null when none was saved. */
export function loadMediaChoice(roomId: string, itemId: string): StoredMediaPreference | null {
    const raw = storage()?.getItem(storageKey(roomId, itemId)) ?? null;
    return raw === null ? null : parse(raw);
}

/** Save the viewer's full choice for one item (replaces the earlier one). */
export function saveMediaChoice(
    roomId: string,
    itemId: string,
    choice: StoredMediaPreference,
): void {
    try {
        storage()?.setItem(storageKey(roomId, itemId), JSON.stringify(choice));
    } catch {
        // Storage full or blocked: the choice still applies for this session.
    }
}
