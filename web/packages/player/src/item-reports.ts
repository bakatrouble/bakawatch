// Player write-back rules: what a viewer's player reports for the
// room's current item. Pure: the room passes the snapshot item and the
// player's value, and gets back what to send, or null when the rule says
// not to send. The server accepts these from owners and co-hosts only, so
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
function hasKnownDuration(item: ReportableItem): boolean {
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
interface OncePerItem {
    // Runs `send` unless this kind was already sent for the item. The item
    // counts as sent only when `send` returns true, so a refused send is
    // tried again on the next event.
    sendOnce: (kind: 'duration' | 'title', itemId: string, send: () => boolean) => boolean;
}

export function createOncePerItem(): OncePerItem {
    let activeId = '';
    const sent = new Set<string>();
    return {
        sendOnce(kind, itemId, send) {
            if (itemId !== activeId) {
                activeId = itemId;
                sent.clear();
            }
            if (sent.has(kind) || !send()) {
                return false;
            }
            sent.add(kind);
            return true;
        },
    };
}
