// Room playback senders (extracted from Room.vue to keep the page under
// the file cap): the playback:* control sender plus the seek:preview and
// cursor:point senders, each gated on the caller's mutate/join state.

import { playerLog } from '../player/playerLog';
import { roomRateFrame } from '../player/room-speed';
import type { RoomSocket } from '../realtime/ws';
import { logSeekPreview } from '../telemetry/events';

export type PlaybackSendType = 'playback:play' | 'playback:pause' | 'playback:seek';
export type SponsorCommandType = 'sponsorblock:cancel' | 'sponsorblock:undo';

export function useRoomPlayback(options: {
    socket: RoomSocket;
    getRoomId: () => string;
    canSend: () => boolean;
    isConnected: () => boolean;
    isSnapshotSeen: () => boolean;
}) {
    const { socket, getRoomId, canSend, isConnected, isSnapshotSeen } = options;

    function sendPlayback(type: PlaybackSendType, positionMs?: number, inProgress = false): void {
        if (!canSend()) {
            return;
        }
        const field = type === 'playback:seek' ? 'targetMs' : 'currentTimeMs';
        playerLog('send', type, { [field]: positionMs ?? null });
        socket.send({
            type,
            roomId: getRoomId(),
            ...(positionMs !== undefined ? { [field]: positionMs } : {}),
            ...(inProgress ? { inProgress: true } : {}),
        });
    }

    // playback:rate (the Speed row): owner or moderator, like the other playback senders.
    function sendRate(rate: number): void {
        if (!canSend()) {
            return;
        }
        socket.send(roomRateFrame(getRoomId(), rate));
    }

    function sendSeekPreview(active: boolean, targetMs: number | null): void {
        if (!canSend() || !isConnected() || !isSnapshotSeen()) {
            return;
        }
        logSeekPreview(active, targetMs, getRoomId());
        socket.send({
            type: 'seek:preview',
            roomId: getRoomId(),
            active,
            ...(active && targetMs !== null ? { targetMs } : {}),
        });
    }

    // cursor:point {active, x, y} (SYNC-270): any joined member, guests
    // included, so like sendAdvanceEnded only connected plus a seen snapshot
    // gate it. Positions are normalized to the picture rect.
    function sendCursorPoint(active: boolean, x?: number, y?: number): void {
        if (!isConnected() || !isSnapshotSeen()) {
            return;
        }
        socket.send({
            type: 'cursor:point',
            roomId: getRoomId(),
            active,
            ...(active ? { x, y } : {}),
        });
    }

    // playlist:advance {itemId, reason:'ended'} — end-of-media from any
    // joined member (guests included), so unlike sendPlayback this is not
    // canSend-gated: connected plus a seen snapshot is the join check.
    function sendAdvanceEnded(itemId: string): void {
        if (!isConnected() || !isSnapshotSeen() || itemId === '') {
            return;
        }
        socket.send({ type: 'playlist:advance', roomId: getRoomId(), itemId, reason: 'ended' });
    }

    // sponsorblock:cancel / sponsorblock:undo (SYNC-259): owner or moderator,
    // so gated like the playback senders.
    function sendSponsorCommand(type: SponsorCommandType): void {
        if (!canSend()) {
            return;
        }
        socket.send({ type, roomId: getRoomId() });
    }

    return {
        sendPlayback,
        sendRate,
        sendSeekPreview,
        sendCursorPoint,
        sendAdvanceEnded,
        sendSponsorCommand,
    };
}
