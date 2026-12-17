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
    } catch (error) {
        console.error('media-choice-storage.storage:', error);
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
            audioTrackId: pick('audioTrackId'),
            streamId: pick('streamId'),
            textTrackId: pick('textTrackId'),
        };
    } catch (error) {
        console.error('media-choice-storage.parse:', error);
        return null;
    }
}

/** The saved choice for one item of one room, or null when none was saved. */
export function loadMediaChoice(roomId: string, itemId: string): StoredMediaPreference | null {
    const raw = storage()?.getItem(storageKey(roomId, itemId)) ?? null;
    return raw === null ? null : parse(raw);
}

// Ordered list of the saved choice keys, oldest first, so the cap can evict.
const INDEX_KEY = 'bakawatch.mediaChoice.index';
// Most choices kept; saving past it drops the oldest saved first.
const CAP = 300;

function parseOrder(raw: string): string[] | null {
    try {
        const value: unknown = JSON.parse(raw);
        if (
            Array.isArray(value) &&
            value.every((entry) => typeof entry === 'string' && entry.startsWith(KEY_PREFIX))
        ) {
            return value as string[];
        }
        console.error('media-choice-storage.readOrder: index is not a key list; rebuilding');
        return null;
    } catch (error) {
        console.error('media-choice-storage.readOrder:', error);
        return null;
    }
}

// Every prefixed choice key in storage, in storage order.
function scanKeys(store: Storage): string[] {
    const keys: string[] = [];
    for (let index = 0; index < store.length; index += 1) {
        const key = store.key(index);
        if (key !== null && key.startsWith(KEY_PREFIX)) {
            keys.push(key);
        }
    }
    return keys;
}

// The saved keys, oldest first. A missing or corrupt index is rebuilt from
// storage; an indexed key that storage no longer holds is dropped.
function readOrder(store: Storage): string[] {
    const raw = store.getItem(INDEX_KEY);
    const indexed = raw === null ? null : parseOrder(raw);
    return indexed === null
        ? scanKeys(store)
        : indexed.filter((key) => store.getItem(key) !== null);
}

// Moves a just-saved key to the newest end, then drops the oldest past the cap.
function recordSave(store: Storage, key: string): void {
    const order = readOrder(store).filter((entry) => entry !== key);
    order.push(key);
    for (const stale of order.splice(0, Math.max(0, order.length - CAP))) {
        store.removeItem(stale);
    }
    store.setItem(INDEX_KEY, JSON.stringify(order));
}

/** Save the viewer's full choice for one item (replaces the earlier one). */
export function saveMediaChoice(
    roomId: string,
    itemId: string,
    choice: StoredMediaPreference,
): void {
    try {
        const store = storage();
        if (store === null) {
            return;
        }
        const key = storageKey(roomId, itemId);
        store.setItem(key, JSON.stringify(choice));
        recordSave(store, key);
    } catch (error) {
        console.error('media-choice-storage.saveMediaChoice:', error);
        // Storage full or blocked: the choice still applies for this session.
    }
}
