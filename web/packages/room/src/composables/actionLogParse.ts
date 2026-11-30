// Pure parsing for the room action log: one snapshot actionLog row
// into an entry, plus the time label. Kept free of Vue and stores so the room
// store can parse every room:snapshot without an import cycle.
import type {
    ParticipantTargetDetail,
    PlaybackPauseDetail,
    PlaybackRateDetail,
    PlaybackSeekDetail,
    PlaybackSkipCancelledDetail,
    PlaybackSkipDetail,
    PlaybackSkipUndoneDetail,
    PlaybackWaitEndDetail,
    PlaybackWaitStartDetail,
    PlaylistAddDetail,
    PlaylistAdvanceDetail,
    PlaylistItemDetail,
    PlaylistItemDurationDetail,
    PlaylistItemErrorDetail,
    PlaylistItemTitleDetail,
    PlaylistReorderDetail,
    PlaylistResolveDetail,
} from '@bakawatch/api/generated/types.gen.ts';
import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { formatInstantClock, parseInstant } from '@bakawatch/shared/utils/instant.ts';

/** Wire payload of one action, keyed by the action code the entry stores. */
export interface ActionPayloadMap {
    'participant.kick': ParticipantTargetDetail;
    'participant.role': ParticipantTargetDetail;
    'playback:pause': PlaybackPauseDetail;
    'playback:unpause': PlaybackPauseDetail;
    'playback:seek': PlaybackSeekDetail;
    'playback:rate': PlaybackRateDetail;
    'playback.skip': PlaybackSkipDetail;
    'playback.skip.cancelled': PlaybackSkipCancelledDetail;
    'playback.skip.undone': PlaybackSkipUndoneDetail;
    'playback:wait:start': PlaybackWaitStartDetail;
    'playback:wait:end': PlaybackWaitEndDetail;
    'playlist.add': PlaylistAddDetail;
    'playlist.resolve': PlaylistResolveDetail;
    'playlist.reorder': PlaylistReorderDetail;
    'playlist.remove': PlaylistItemDetail;
    'playlist.retry': PlaylistItemDetail;
    'playlist.advance': PlaylistAdvanceDetail;
    'playlist.item_error': PlaylistItemErrorDetail;
    'playlist.item_duration': PlaylistItemDurationDetail;
    'playlist.item_title': PlaylistItemTitleDetail;
}

/** Actions whose payload this client knows how to type. */
export type KnownAction = keyof ActionPayloadMap;

// A record, not an array: the `Record<KnownAction, true>` type makes every
// action in `ActionPayloadMap` a required key.
const KNOWN_ACTIONS: Record<KnownAction, true> = {
    'participant.kick': true,
    'participant.role': true,
    'playback.skip': true,
    'playback.skip.cancelled': true,
    'playback.skip.undone': true,
    'playback:pause': true,
    'playback:rate': true,
    'playback:seek': true,
    'playback:unpause': true,
    'playback:wait:end': true,
    'playback:wait:start': true,
    'playlist.add': true,
    'playlist.advance': true,
    'playlist.item_duration': true,
    'playlist.item_error': true,
    'playlist.item_title': true,
    'playlist.remove': true,
    'playlist.reorder': true,
    'playlist.resolve': true,
    'playlist.retry': true,
};

interface ActionLogEntryBase {
    id: string;
    // The RFC 3339 instant the entry was recorded.
    at: string;
    roomId: string;
    actorUserId: string | null;
    actorUsername: string | null;
    error: string | null;
}

/** One row for an action this client models, with its typed payload. */
type KnownActionLogEntry = {
    [K in KnownAction]: ActionLogEntryBase & {
        action: K;
        known: true;
        payload: ActionPayloadMap[K];
    };
}[KnownAction];

/** One row for an action this client does not model (older or newer server). */
export interface UnknownActionLogEntry extends ActionLogEntryBase {
    action: string;
    known: false;
    payload: unknown;
}

export type ActionLogEntry = KnownActionLogEntry | UnknownActionLogEntry;

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

function asString(value: unknown): string | null {
    return typeof value === 'string' ? value : null;
}

function isKnownAction(action: string): action is KnownAction {
    return Object.hasOwn(KNOWN_ACTIONS, action);
}

// The server writes `ActionPayloadMap[K]` for action `K`; the object reached
// the client as JSON, so this is the parse boundary that trusts that pairing.
function payloadOf<K extends KnownAction>(
    _action: K,
    value: Record<string, unknown>,
): ActionPayloadMap[K] {
    return value as ActionPayloadMap[K];
}

// The error line the list shows under a row: the two actions whose detail
// carries one (the snapshot no longer lifts it into a separate field).
function errorOf(entry: KnownActionLogEntry): string | null {
    switch (entry.action) {
        case 'playlist.resolve': {
            return entry.payload.status === 'error' ? (entry.payload.error ?? null) : null;
        }
        case 'playlist.item_error': {
            return entry.payload.error;
        }
        default: {
            return null;
        }
    }
}

function knownEntry<K extends KnownAction>(
    base: ActionLogEntryBase,
    action: K,
    payload: Record<string, unknown>,
): KnownActionLogEntry {
    const entry = {
        ...base,
        action,
        known: true,
        payload: payloadOf(action, payload),
    } as KnownActionLogEntry;
    return { ...entry, error: errorOf(entry) };
}

interface EntryBaseInput {
    at: string;
    index: number;
    record: Record<string, unknown>;
    roomIdFallback: string;
}

function entryBase({ at, index, record, roomIdFallback }: EntryBaseInput): ActionLogEntryBase {
    const roomId = asString(record.roomId) ?? roomIdFallback;
    return {
        actorUserId: asString(record.actorUserId),
        actorUsername: asString(record.actorUsername),
        at,
        error: null,
        id: `${roomId}:${at}:${index}`,
        roomId,
    };
}

function entryFields(record: Record<string, unknown>): { action: string; at: string } | null {
    const action = asString(record.action);
    const at = asString(record.at);
    if (!action || at === null || parseInstant(at) === null) {
        return null;
    }
    return { action, at };
}

function toEntry(base: ActionLogEntryBase, action: string, rawPayload: unknown): ActionLogEntry {
    const payload = asRecord(rawPayload);
    if (isKnownAction(action) && payload !== null) {
        return knownEntry(base, action, payload);
    }
    return { ...base, action, known: false, payload: rawPayload ?? {} };
}

// One snapshot actionLog row, tolerant of missing optionals. The server
// (actionlog.rs) sends no id, so the client synthesizes one from the
// room, timestamp, and position in the received (newest-first) order.
// A known action without an object payload stays unknown: the payload shape
// is what makes the typed row trustworthy.
export function parseActionLogEntry(
    raw: unknown,
    roomIdFallback: string,
    index: number,
): ActionLogEntry | null {
    const record = asRecord(raw);
    if (!record) {
        return null;
    }
    const fields = entryFields(record);
    if (fields === null) {
        return null;
    }
    const base = entryBase({ at: fields.at, index, record, roomIdFallback });
    return toEntry(base, fields.action, record.payload);
}

// Snapshot actionLog rows in received order (the server sends newest
// first and caps the length at REALTIME__ROOM_ACTION_LOG_LIMIT). `frame` is the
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
export function formatLogTime(at: string): string {
    return formatInstantClock(at);
}
