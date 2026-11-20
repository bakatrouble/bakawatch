// Action-log controller (PLAN §2.3, §2.4): reads `actionLog` from
// room:snapshot (payload-first, as usePlaylist does) and keeps every row in
// received order (newest first). No filters: the log lists all room actions,
// including media add/remove/select, reorder, play/pause, seek and rate.
import { onUnmounted, ref } from 'vue';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { unwrapPayload } from './usePlaylist';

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
// first and caps the length at ROOM_ACTION_LOG_LIMIT).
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

export function useActionLog(socket: RoomSocket) {
    const entries = ref<ActionLogEntry[]>([]);

    function onSnapshot(message: WireMessage): void {
        entries.value = parseActionLog(unwrapPayload(message));
    }

    const off = socket.on('room:snapshot', onSnapshot);

    function dispose(): void {
        off();
    }

    onUnmounted(dispose);

    return { entries, dispose };
}

export type ActionLogController = ReturnType<typeof useActionLog>;
