// Player write-back rules (SYNC-300): what a viewer's player reports for the
// room's current item. Pure: the room passes the snapshot item and the
// player's value, and gets back what to send, or null when the rule says
// not to send. The server accepts these from owners and moderators only, so
// the sender checks that first (see useRoomPlayback).

export interface ReportableItem {
    id: string;
    name: string;
    ingestStatus: string;
    durationSeconds?: number | null;
    isLive?: boolean;
}

function isCurrent(item: ReportableItem | null, itemId: string): item is ReportableItem {
    return item !== null && item.id === itemId && itemId !== '';
}

// The item's known length, when the room already has one (the server's probe
// or an earlier report). Non-positive and non-finite values count as unknown.
export function hasKnownDuration(item: ReportableItem): boolean {
    const secs = item.durationSeconds;
    return typeof secs === 'number' && Number.isFinite(secs) && secs > 0;
}

// The error text for a failed load of the current item. An item already
// marked `error` is not reported again: the snapshot shows it, and a retry
// resets the status so a later failure is reported.
export function errorToReport(
    item: ReportableItem | null,
    itemId: string,
    message: string,
): string | null {
    if (!isCurrent(item, itemId) || item.ingestStatus === 'error') {
        return null;
    }
    const text = message.trim();
    return text === '' ? 'playback error' : text;
}

// The duration the player knows for the current item that has none. Live
// broadcasts have no fixed length, and a known duration is never overwritten.
export function durationToReport(
    item: ReportableItem | null,
    itemId: string,
    secs: number,
): number | null {
    if (!isCurrent(item, itemId) || item.isLive === true || hasKnownDuration(item)) {
        return null;
    }
    return Number.isFinite(secs) && secs > 0 ? secs : null;
}

// The title the player reports for the current item. A blank title, or one
// the item already has, is not sent.
export function titleToReport(
    item: ReportableItem | null,
    itemId: string,
    title: string,
): string | null {
    if (!isCurrent(item, itemId)) {
        return null;
    }
    const text = title.trim();
    return text === '' || text === item.name ? null : text;
}

// Once-per-item gate for the duration and title reports: the player fires its
// duration event on every load, so one send per item (until the item changes)
// keeps the room from being written on each event. Holds one item at a time.
export interface OncePerItem {
    take(kind: 'duration' | 'title', itemId: string): boolean;
}

export function createOncePerItem(): OncePerItem {
    let activeId = '';
    const taken = new Set<string>();
    return {
        take(kind, itemId) {
            if (itemId !== activeId) {
                activeId = itemId;
                taken.clear();
            }
            if (taken.has(kind)) {
                return false;
            }
            taken.add(kind);
            return true;
        },
    };
}
