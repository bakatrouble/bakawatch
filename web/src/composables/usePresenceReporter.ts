// Presence heartbeat sender (SYNC-94): participant:update {paused?, loading?,
// error?, currentTimeMs?} over the page RoomSocket. A single 500 ms poll
// applies the old app's cadence: a heartbeat at least every 2000 ms, an
// immediate send when paused/loading/error flips, and an immediate send when
// currentTimeMs drifts by >= 750 ms from the last sent value. Nothing is sent
// while not joined (no snapshot yet) or while sending is not allowed.
import { onUnmounted } from 'vue';
import type { PresenceSnapshot } from '../player/sync';
import type { RoomSocket } from '../realtime/ws';
import { notePresenceSend } from '../telemetry/events';

// At least this often while joined (the old app's heartbeat cadence).
export const PRESENCE_HEARTBEAT_MS = 2000;
// Immediate resend once the playhead moves this far from the last send.
export const PRESENCE_DRIFT_MS = 750;
// Poll granularity: flag flips surface within one tick.
const PRESENCE_POLL_MS = 500;

export interface PresenceReporterOptions {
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
    let timer: number | null = null;

    function readState(): PresenceSnapshot | null {
        try {
            return options.getPlayer()?.getPresenceState() ?? null;
        } catch {
            return null;
        }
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
            type: 'participant:update',
            roomId,
            paused: state.paused,
            loading: state.loading,
            error: state.error,
            currentTimeMs: Math.round(state.currentTimeMs),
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
        if (!state) {
            return;
        }
        if (shouldSend(Date.now(), roomId, state)) {
            send(roomId, state);
        }
    }

    // Nudge for player state flips (play/pause/buffer/error/seek events);
    // the poll covers anything missed.
    function reportNow(): void {
        tick();
    }

    timer = window.setInterval(tick, PRESENCE_POLL_MS);
    onUnmounted(() => {
        if (timer !== null) {
            window.clearInterval(timer);
            timer = null;
        }
    });

    return { reportNow };
}
