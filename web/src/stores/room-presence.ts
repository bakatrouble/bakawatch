// Room presence helpers (ClientRoomState split): participant parsing and
// Users-strip view models. Pure functions so the room store stays lean.
import type { PresenceEntry } from '../realtime/wire-types';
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

// Participants arrive as an id-keyed map or an array; keep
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

// presence:batch entries nest the heartbeat under `presence`;
// the local contract predates it, so read it defensively with a flat
// fallback for mixed deploys.
type BatchEntry = PresenceEntry & {
    error?: unknown;
    paused?: unknown;
    loading?: unknown;
    currentTimeMs?: unknown;
    updatedAt?: unknown;
    presence?: unknown;
};

function presenceRecord(entry: PresenceEntry): Record<string, unknown> {
    const record = asStringRecord((entry as BatchEntry).presence) ?? {};
    return { ...(entry as unknown as Record<string, unknown>), ...record };
}

function entryError(entry: PresenceEntry): string | null {
    const record = presenceRecord(entry);
    const error = record.error;
    return typeof error === 'string' && error !== '' ? error : null;
}

function entryPositionMs(entry: PresenceEntry): number {
    const record = presenceRecord(entry);
    return typeof record.currentTimeMs === 'number' ? (record.currentTimeMs as number) : NaN;
}

function entryPaused(entry: PresenceEntry): boolean {
    return presenceRecord(entry).paused === true;
}

function entryLoading(entry: PresenceEntry): boolean {
    return presenceRecord(entry).loading === true;
}

// Zero means the participant has not sent a heartbeat yet: no clock to age.
function entryUpdatedAt(entry: PresenceEntry): number | null {
    const updatedAt = presenceRecord(entry).updatedAt;
    return typeof updatedAt === 'number' && updatedAt > 0 ? updatedAt : null;
}

// The batch entry carries the display name and role, so a viewer who joined
// after this client's snapshot still reads by name. The snapshot info is the
// fallback for entries without a name; the raw user id is the last resort.
function entryName(entry: PresenceEntry, detail: { name: string } | undefined): string {
    if (typeof entry.username === 'string' && entry.username !== '') {
        return entry.username;
    }
    return detail?.name ?? entry.userId;
}

// Cards for the Users strip: presence entries joined with the snapshot
// participant info (name/role). The error rides along for the badge; a
// missing position stays NaN and renders as "--:--" via formatMs.
export function buildPresenceUsers(
    entries: BatchEntry[],
    info: ParticipantInfo,
    selfUid: string | null,
): PresenceUser[] {
    return entries.map((entry) => {
        const detail = info.get(entry.userId);
        return {
            userId: entry.userId,
            name: entryName(entry, detail),
            positionMs: entryPositionMs(entry),
            paused: entryPaused(entry),
            loading: entryLoading(entry) ?? false,
            error: entryError(entry),
            role: entry.role ?? detail?.role ?? null,
            isSelf: selfUid !== null && entry.userId === selfUid,
            updatedAt: entryUpdatedAt(entry),
        };
    });
}

// One presence-batch line for the text list: name plus state.
export function presenceLine(entry: PresenceEntry, names: Map<string, string>): string {
    const name = names.get(entry.userId) ?? entry.userId;
    const error = entryError(entry);
    const paused = entryPaused(entry);
    const loading = entryLoading(entry);
    const state = error ? 'error' : loading ? 'loading' : paused ? 'paused' : 'playing';
    return `${name} • ${state} ${formatMs(entryPositionMs(entry))}`;
}
