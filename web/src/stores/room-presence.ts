// Room presence helpers (ClientRoomState split): participant parsing and
// Users-strip view models. Pure functions so the room store stays lean.
import type { PresenceEntry } from '../api/ws-types';
import type { WireMessage } from '../realtime/ws';

// One presence card for the Users strip: display name and role come from
// the snapshot participants, position/state from the presence batch.
export interface PresenceUser {
    userId: string;
    name: string;
    positionMs: number;
    paused: boolean;
    loading: boolean;
    error: string | null;
    role: string | null;
    isSelf: boolean;
    // Server clock (ms) of the viewer's last presence update; null when not sent.
    updatedAt: number | null;
}

export type ParticipantInfo = Map<string, { name: string; role: string | null }>;

// A missing or non-finite position renders as "--:--", never "NaN:NaN".
export function formatMs(ms: number): string {
    if (typeof ms !== 'number' || !Number.isFinite(ms) || ms < 0) {
        return '--:--';
    }
    const total = Math.floor(ms / 1000);
    const minutes = Math.floor(total / 60);
    const seconds = total % 60;
    return `${minutes}:${seconds.toString().padStart(2, '0')}`;
}

function asStringRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : null;
}

function asParticipantString(value: unknown): string | null {
    return typeof value === 'string' && value !== '' ? value : null;
}

// Participants arrive as an id-keyed map or an array (PLAN §2.3); keep
// both the display names and the per-user name/role info.
export function readParticipants(frame: WireMessage): ParticipantInfo {
    const info: ParticipantInfo = new Map();
    const raw = frame.participants;
    const entries: Array<[string, unknown]> = [];
    if (Array.isArray(raw)) {
        for (const participant of raw) {
            const record = asStringRecord(participant);
            const userId = record ? asParticipantString(record.userId) : null;
            if (userId) {
                entries.push([userId, participant]);
            }
        }
    } else {
        const map = asStringRecord(raw);
        if (map) {
            for (const [userId, entry] of Object.entries(map)) {
                entries.push([userId, entry]);
            }
        }
    }
    for (const [userId, entry] of entries) {
        const record = asStringRecord(entry);
        const username = record ? asParticipantString(record.username) : null;
        const role = record ? asParticipantString(record.role) : null;
        if (username) {
            info.set(userId, { name: username, role });
        }
    }
    return info;
}

// presence:batch entries also carry the heartbeat error text (server
// presence_entry); the local contract predates it, so read it defensively.
// The server also sends updatedAt (ms, server clock) per entry; the generated type omits it.
type BatchEntry = PresenceEntry & { error?: unknown; updatedAt?: number };

function entryError(entry: PresenceEntry): string | null {
    const error = (entry as BatchEntry).error;
    return typeof error === 'string' && error !== '' ? error : null;
}

function entryPositionMs(entry: PresenceEntry): number {
    return typeof entry.currentTimeMs === 'number' ? entry.currentTimeMs : NaN;
}
// Cards for the Users strip: presence entries joined with the snapshot
// participant info (name/role), falling back to the raw user id. The error
// rides along for the badge; a missing position stays NaN and renders as
// "--:--" via formatMs.
export function buildPresenceUsers(
    entries: BatchEntry[],
    info: ParticipantInfo,
    selfUid: string | null,
): PresenceUser[] {
    return entries.map((entry) => {
        const detail = info.get(entry.userId);
        return {
            userId: entry.userId,
            name: detail?.name ?? entry.userId,
            positionMs: entryPositionMs(entry),
            paused: entry.paused,
            loading: entry.loading ?? false,
            error: entryError(entry),
            role: detail?.role ?? null,
            isSelf: selfUid !== null && entry.userId === selfUid,
            updatedAt: typeof entry.updatedAt === 'number' ? entry.updatedAt : null,
        };
    });
}

// One presence-batch line for the (legacy) text list: name plus state.
export function presenceLine(entry: PresenceEntry, names: Map<string, string>): string {
    const name = names.get(entry.userId) ?? entry.userId;
    const error = entryError(entry);
    const state = error ? 'error' : entry.loading ? 'loading' : entry.paused ? 'paused' : 'playing';
    return `${name} • ${state} ${formatMs(entryPositionMs(entry))}`;
}
