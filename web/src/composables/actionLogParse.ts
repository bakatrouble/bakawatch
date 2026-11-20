// Pure parsing for the room action log (PLAN §2.3): one snapshot actionLog row
// into an entry, plus the time label. Kept free of Vue and stores so the room
// store can parse every room:snapshot without an import cycle.
import type { WireMessage } from '../realtime/ws';

export interface ActionLogEntry {
    id: string;
    at: number;
    roomId: string;
    actorUserId: string | null;
    actorUsername: string | null;
    action: string;
    payload: unknown;
    error: string | null;
}

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : null;
}

function asString(value: unknown): string | null {
    return typeof value === 'string' ? value : null;
}

function asFiniteNumber(value: unknown): number | null {
    return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

// One snapshot actionLog row, tolerant of missing optionals. The server
// (actionlog.rs) sends no id, so the client synthesizes one from the
// room, timestamp, and position in the received (newest-first) order.
export function parseActionLogEntry(
    raw: unknown,
    roomIdFallback: string,
    index: number,
): ActionLogEntry | null {
    const record = asRecord(raw);
    if (!record) {
        return null;
    }
    const action = asString(record.action);
    const at = asFiniteNumber(record.at);
    if (!action || at === null) {
        return null;
    }
    const roomId = asString(record.roomId) ?? roomIdFallback;
    return {
        id: `${roomId}:${at}:${index}`,
        at,
        roomId,
        actorUserId: asString(record.actorUserId),
        actorUsername: asString(record.actorUsername),
        action,
        payload: record.payload ?? {},
        error: asString(record.error),
    };
}

// Snapshot actionLog rows in received order (the server sends newest
// first and caps the length at ROOM_ACTION_LOG_LIMIT). `frame` is the
// unwrapped snapshot payload.
export function parseActionLog(frame: WireMessage): ActionLogEntry[] {
    if (!Array.isArray(frame.actionLog)) {
        return [];
    }
    const roomId = asString(frame.roomId) ?? '';
    const entries: ActionLogEntry[] = [];
    frame.actionLog.forEach((raw, index) => {
        const entry = parseActionLogEntry(raw, roomId, index);
        if (entry) {
            entries.push(entry);
        }
    });
    return entries;
}

// HH:MM:SS in the local timezone for one log row.
export function formatLogTime(at: number): string {
    const date = new Date(at);
    const pad = (n: number): string => n.toString().padStart(2, '0');
    return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}
