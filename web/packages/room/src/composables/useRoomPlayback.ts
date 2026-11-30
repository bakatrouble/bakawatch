// Room playback senders (extracted from Room.vue to keep the page under
// the file cap): the playback:* control sender, the seek:preview and
// cursor:point senders, and the player's item write-backs, each
// gated on the caller's mutate/join state.

import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import {
    createOncePerItem,
    durationToReport,
    errorToReport,
    type ReportableItem,
    titleToReport,
} from '@bakawatch/player/item-reports.ts';
import { playerLog } from '@bakawatch/player/playerLog.ts';
import { roomRateFrame } from '@bakawatch/player/room-speed.ts';
import { logSeekPreview } from '@bakawatch/shared/telemetry/events.ts';

type PlaybackSendType = 'playback:play' | 'playback:pause' | 'playback:seek';
export type SponsorCommandType = 'sponsorblock:cancel' | 'sponsorblock:undo';

export function useRoomPlayback(options: {
    socket: RoomSocket;
    getRoomId: () => string;
    canSend: () => boolean;
    isConnected: () => boolean;
    isSnapshotSeen: () => boolean;
    // The room's current item (the queue head) from the snapshot.
    getCurrentItem: () => ReportableItem | null;
}) {
    const { socket, getRoomId, canSend, isConnected, isSnapshotSeen, getCurrentItem } = options;
    const onceFor = createOncePerItem();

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

    // playback:rate (the Speed row): owner or co-host, like the other playback senders.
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

    // cursor:point {active, x, y}: any joined member, guests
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

    // sponsorblock:cancel / sponsorblock:undo: owner or co-host,
    // so gated like the playback senders.
    function sendSponsorCommand(type: SponsorCommandType): void {
        if (!canSend()) {
            return;
        }
        socket.send({ type, roomId: getRoomId() });
    }

    // playlist:item:error / :duration / :title: the server takes
    // these from owners and co-hosts only, so the sender holds to the same
    // gate, and only the room's current item is written. Duration and title
    // go once per item; an error is not resent while the snapshot shows the
    // item failed (see errorToReport).
    function sendItemError(itemId: string, message: string): void {
        if (!canSend()) {
            return;
        }
        const error = errorToReport(getCurrentItem(), itemId, message);
        if (error !== null) {
            socket.send({ type: 'playlist:item:error', roomId: getRoomId(), itemId, error });
        }
    }

    function sendItemDuration(itemId: string, secs: number): void {
        if (!canSend()) {
            return;
        }
        const durationSeconds = durationToReport(getCurrentItem(), itemId, secs);
        if (durationSeconds !== null && onceFor.take('duration', itemId)) {
            socket.send({
                type: 'playlist:item:duration',
                roomId: getRoomId(),
                itemId,
                durationSeconds,
            });
        }
    }

    function sendItemTitle(itemId: string, title: string): void {
        if (!canSend()) {
            return;
        }
        const text = titleToReport(getCurrentItem(), itemId, title);
        if (text !== null && onceFor.take('title', itemId)) {
            socket.send({ type: 'playlist:item:title', roomId: getRoomId(), itemId, title: text });
        }
    }

    return {
        sendPlayback,
        sendRate,
        sendSeekPreview,
        sendCursorPoint,
        sendAdvanceEnded,
        sendSponsorCommand,
        sendItemError,
        sendItemDuration,
        sendItemTitle,
    };
}
