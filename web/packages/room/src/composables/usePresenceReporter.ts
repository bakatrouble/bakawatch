// Presence heartbeat sender: participant:update {paused?, loading?,
// error?, currentTimeMs?} over the page RoomSocket. A single 500 ms poll
// applies the presence cadence: a heartbeat at least every 2000 ms, an
// immediate send when paused/loading/error flips, and an immediate send when
// currentTimeMs drifts by >= 750 ms from the last sent value. Nothing is sent
// while not joined (no snapshot yet) or while sending is not allowed. With no
// player (a room with no media queued) the viewer reports an idle state, so
// it still counts in the viewers strip. A player that has no state yet (or
// whose state read failed) sends nothing for that tick: an idle report there
// would show the viewer paused until the real state arrives.

import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import type { PresenceSnapshot } from '@bakawatch/player/sync.ts';
import { notePresenceSend } from '@bakawatch/shared/telemetry/events.ts';
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { useIntervalFn } from '@vueuse/core';

// At least this often while joined (the heartbeat cadence).
const PRESENCE_HEARTBEAT_MS = 2000;
// Immediate resend once the playhead moves this far from the last send.
const PRESENCE_DRIFT_MS = 750;
// Poll granularity: flag flips surface within one tick.
const PRESENCE_POLL_MS = 500;
// Reported while no player state is available.
const IDLE_PRESENCE: PresenceSnapshot = {
    currentTimeMs: 0,
    error: null,
    loading: false,
    paused: true,
};

interface PresenceReporterOptions {
    socket: RoomSocket;
    getRoomId: () => string;
    getPlayer: () => { getPresenceState: () => PresenceSnapshot | null } | null;
    // Joined means the socket is open and the first snapshot for this room
    // arrived (before that the sender is not a participant yet and the
    // server would nack the update).
    isJoined: () => boolean;
    // Presence updates are room mutations; guests are not allowed to mutate.
    canSend: () => boolean;
}

function sameError(a: string | null, b: string | null): boolean {
    return (a ?? '') === (b ?? '');
}

export function usePresenceReporter(options: PresenceReporterOptions) {
    let lastSent: PresenceSnapshot | null = null;
    let lastSentAt = 0;
    let lastRoomId: string | null = null;

    // IDLE only when there is no player; null when a player exists but gives
    // no state (or the read failed), so the tick skips the send.
    function readState(): PresenceSnapshot | null {
        return guarded(
            'presence: reading the player state failed',
            () => {
                const player = options.getPlayer();
                if (!player) {
                    return IDLE_PRESENCE;
                }
                return player.getPresenceState();
            },
            null,
        );
    }

    function shouldSend(now: number, roomId: string, state: PresenceSnapshot): boolean {
        if (lastSent === null || lastRoomId !== roomId) {
            return true;
        }
        if (state.paused !== lastSent.paused || state.loading !== lastSent.loading) {
            return true;
        }
        if (!sameError(state.error, lastSent.error)) {
            return true;
        }
        if (Math.abs(state.currentTimeMs - lastSent.currentTimeMs) >= PRESENCE_DRIFT_MS) {
            return true;
        }
        return now - lastSentAt >= PRESENCE_HEARTBEAT_MS;
    }

    function send(roomId: string, state: PresenceSnapshot): boolean {
        const ok = options.socket.send({
            currentTimeMs: Math.round(state.currentTimeMs),
            error: state.error,
            loading: state.loading,
            paused: state.paused,
            roomId,
            type: 'participant:update',
        });
        if (ok) {
            lastSent = { ...state };
            lastSentAt = Date.now();
            lastRoomId = roomId;
            notePresenceSend(undefined, roomId);
        }
        return ok;
    }

    function tick(): void {
        if (!options.isJoined() || !options.canSend()) {
            return;
        }
        const roomId = options.getRoomId();
        if (roomId === '') {
            return;
        }
        const state = readState();
        if (state !== null && shouldSend(Date.now(), roomId, state)) {
            send(roomId, state);
        }
    }

    // Nudge for player state flips (play/pause/buffer/error/seek events);
    // the poll covers anything missed.
    function reportNow(): void {
        tick();
    }

    // Same 500 ms poll, started here and stopped on unmount, as the
    // previous setInterval/clearInterval pair.
    useIntervalFn(tick, PRESENCE_POLL_MS);

    return { reportNow };
}
