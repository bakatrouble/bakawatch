// Room playback senders (extracted from Room.vue to keep the page under
// the file cap): the playback:* control sender plus the seek:preview
// sender, each gated on the caller's mutate/join state.

import { playerLog } from '../player/playerLog';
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

    return { sendPlayback, sendSeekPreview, sendAdvanceEnded, sendSponsorCommand };
}
