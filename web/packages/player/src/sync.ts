// Applies room:control to the player: parses the flat S2C frames the
// generated union does not cover, decides the minimal correction, and
// carries the remote-seek lockout the player component enforces.
import type { RoomRole } from '@bakawatch/api/realtime/wire-types.ts';
import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import {
    CATCH_UP_CLEAR_SEC,
    catchUpRate,
    driftThresholdSec,
    expectedTimeSec,
    isBeyondThreshold,
    type RemoteSeekPreview,
} from './playback-sync';

export type { RemoteSeekPreview };

// Local echo of a remote change is swallowed for this long so applying
// room:control never sends the same mutation straight back.
export const REMOTE_SEEK_LOCKOUT_MS = 750;

// Buffering wait from room:control: the co-hosts and owners the room is
// holding for, and the ones dropped at the stall cap during this wait.
export interface RoomWait {
    viewers: string[];
    capped: string[];
}

// Set when a wait ended with viewers still stalled past the cap.
export interface StallNotice {
    userIds: string[];
    atMs: number;
}

export interface RoomPlayback {
    paused: boolean;
    positionSec: number;
    playbackRate: number;
    serverNowMs: number;
    itemId: string | null;
    wait: RoomWait | null;
    stallNotice: StallNotice | null;
}

export interface LocalPlayback {
    paused: boolean;
    currentTimeSec: number;
    playbackRate: number;
    // True once the media element fired `ended` (or the player reports the
    // ended state); the sync decision must not restart it past the end.
    ended: boolean;
    // Local clip length in seconds when known (media element duration or
    // the player API); null for live/unknown so behaviour is unchanged.
    durationSec: number | null;
    // True while the local player is stalled. A drift seek then only
    // restarts the stall (seek, wait, drift, seek), so none is sent.
    buffering?: boolean;
}

// Local presence heartbeat snapshot: what the player reports via
// participant:update. `error` is null while the player is healthy.
export interface PresenceSnapshot {
    paused: boolean;
    loading: boolean;
    error: string | null;
    currentTimeMs: number;
}

export type SyncAction =
    | { kind: 'play' }
    | { kind: 'pause' }
    | { kind: 'seek'; targetSec: number }
    | { kind: 'set-rate'; rate: number };

interface SyncDecision {
    actions: SyncAction[];
    driftSec: number | null;
    expectedSec: number;
}

function asNumber(value: unknown): number | null {
    return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function asString(value: unknown): string | null {
    return typeof value === 'string' ? value : null;
}

// room:control carries the instant room clock. Returns null when the
// frame carries no usable clock fields at all.
export function toRoomPlayback(message: WireMessage): RoomPlayback | null {
    const paused = message.paused;
    const positionMs = asNumber(message.positionMs) ?? asNumber(message.currentTimeMs);
    const positionSec = asNumber(message.positionSec);
    const hasClock = typeof paused === 'boolean' || positionMs !== null || positionSec !== null;
    if (!hasClock) {
        return null;
    }
    const position = positionMs !== null ? positionMs / 1000 : (positionSec ?? 0);
    const rate = asNumber(message.playbackRate) ?? asNumber(message.rate) ?? 1;
    const serverNowMs = asNumber(message.serverNowMs) ?? Date.now();
    return {
        paused: typeof paused === 'boolean' ? paused : true,
        positionSec: Math.max(0, position),
        playbackRate: rate > 0 ? rate : 1,
        serverNowMs,
        itemId: asString(message.itemId),
        wait: toRoomWait(message.wait),
        stallNotice: toStallNotice(message.stallNotice),
    };
}

function stringList(value: unknown): string[] {
    return Array.isArray(value)
        ? value.filter((entry): entry is string => typeof entry === 'string' && entry !== '')
        : [];
}

// The wire `wait` block; absent or without viewers means no wait.
function toRoomWait(raw: unknown): RoomWait | null {
    if (typeof raw !== 'object' || raw === null) {
        return null;
    }
    const record = raw as Record<string, unknown>;
    const viewers = stringList(record.viewers);
    return viewers.length > 0 ? { viewers, capped: stringList(record.capped) } : null;
}

function toStallNotice(raw: unknown): StallNotice | null {
    if (typeof raw !== 'object' || raw === null) {
        return null;
    }
    const record = raw as Record<string, unknown>;
    const userIds = stringList(record.userIds);
    const atMs = asNumber(record.atMs);
    return userIds.length > 0 && atMs !== null ? { userIds, atMs } : null;
}

// session:capabilities decides who may mutate: owner and
// co-host may, guests may not. Unknown shapes fail closed to null.
export function toRoomRole(message: WireMessage): RoomRole | null {
    const role = asString(message.role) ?? asString(message.roomRole);
    return role === 'owner' || role === 'cohost' || role === 'guest' ? role : null;
}

// An in-progress scrub by another user, when the frame carries one.
export function toSeekPreview(message: WireMessage): RemoteSeekPreview | null {
    const raw = message.seekPreview;
    if (typeof raw !== 'object' || raw === null) {
        return null;
    }
    const preview = raw as Record<string, unknown>;
    if (preview.active !== true) {
        return null;
    }
    const targetMs = asNumber(preview.targetMs) ?? 0;
    const updatedAt = asNumber(preview.updatedAt) ?? 0;
    const userId = asString(preview.userId);
    return { active: true, userId, targetMs: Math.max(0, targetMs), updatedAt };
}

// Minimal correction that converges the local playhead onto the room
// clock: pause/play first, a hard seek past the threshold, rate
// catch-up while behind inside the band, and room-rate restore once
// converged. Never seeks while paused beyond clamping to the anchor.
// Once the local clip has ended, no play and no seek at/past its end:
// the room pauses through the `ended` sender instead of looping play +
// clamp-to-end. Seek targets clamp to the local duration when known.
export function decideSyncAction(
    local: LocalPlayback,
    room: RoomPlayback,
    nowMs: number,
    rttMs: number,
): SyncDecision {
    const durationSec =
        typeof local.durationSec === 'number' &&
        Number.isFinite(local.durationSec) &&
        local.durationSec > 0
            ? local.durationSec
            : null;
    const localEnded =
        local.ended === true || (durationSec !== null && local.currentTimeSec >= durationSec);
    // Best-known end of the local clip: its duration when known, else the
    // frozen playhead of an ended element (whose duration is unknown).
    const endSec =
        durationSec ??
        (local.ended === true && Number.isFinite(local.currentTimeSec)
            ? local.currentTimeSec
            : null);
    const expectedSec = expectedTimeSec(
        {
            paused: room.paused,
            playbackRate: room.playbackRate,
            timelineAnchorMs: room.positionSec * 1000,
            serverNowMs: room.serverNowMs,
        },
        nowMs,
    );
    const actions: SyncAction[] = [];
    // A clip at its end stays put while the room still runs past it: the
    // `ended` sender pauses the room instead of replaying the tail.
    const atEnd = localEnded && endSec !== null && expectedSec >= endSec;
    if (room.paused && !local.paused) {
        actions.push({ kind: 'pause' });
    }
    if (!room.paused && local.paused && !atEnd) {
        actions.push({ kind: 'play' });
    }
    const driftSec =
        Number.isFinite(local.currentTimeSec) && Number.isFinite(expectedSec)
            ? local.currentTimeSec - expectedSec
            : null;
    const threshold = driftThresholdSec(rttMs);
    // While the local player is stalled no drift correction is sent: a seek
    // would restart the stall the room is waiting on, so the viewer catches up
    // after the stall ends.
    const buffering = local.buffering === true;
    if (
        !buffering &&
        driftSec !== null &&
        isBeyondThreshold(local.currentTimeSec, expectedSec, threshold)
    ) {
        const targetSec =
            durationSec !== null
                ? Math.min(Math.max(0, expectedSec), durationSec)
                : Math.max(0, expectedSec);
        if (!(localEnded && endSec !== null && targetSec >= endSec)) {
            actions.push({ kind: 'seek', targetSec });
        }
    } else if (!buffering && driftSec !== null && !room.paused) {
        const catchUp = catchUpRate(room.playbackRate, driftSec);
        if (catchUp !== null && Math.abs(local.playbackRate - catchUp) > 0.01) {
            actions.push({ kind: 'set-rate', rate: catchUp });
        } else if (
            catchUp === null &&
            Math.abs(driftSec) <= CATCH_UP_CLEAR_SEC &&
            Math.abs(local.playbackRate - room.playbackRate) > 0.01
        ) {
            actions.push({ kind: 'set-rate', rate: room.playbackRate });
        }
    }
    return { actions, driftSec, expectedSec };
}
