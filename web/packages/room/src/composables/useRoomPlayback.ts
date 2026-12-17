// Room playback senders (extracted from Room.vue to keep the page under
// the file cap): the playback:* control sender, the seek:preview and
// cursor:point senders, and the player's item write-backs, each
// gated on the caller's mutate/join state.

import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import {
    type ReportableItem,
    createOncePerItem,
    durationToReport,
    errorToReport,
    titleToReport,
} from '@bakawatch/player/item-reports.ts';
import { playerLog } from '@bakawatch/player/playerLog.ts';
import { roomRateFrame } from '@bakawatch/player/room-speed.ts';
import { logSeekPreview } from '@bakawatch/shared/telemetry/events.ts';

type PlaybackSendType = 'playback:play' | 'playback:pause' | 'playback:seek';
export type SponsorCommandType = 'sponsorblock:cancel' | 'sponsorblock:undo';

interface SenderContext {
    canSend: () => boolean;
    getCurrentItem: () => ReportableItem | null;
    getRoomId: () => string;
    isConnected: () => boolean;
    isSnapshotSeen: () => boolean;
    onceFor: ReturnType<typeof createOncePerItem>;
    socket: RoomSocket;
}

function createSenders(context: SenderContext) {
    function sendPlayback(type: PlaybackSendType, positionMs?: number, inProgress = false): void {
        if (!context.canSend()) {
            return;
        }
        const field = type === 'playback:seek' ? 'targetMs' : 'currentTimeMs';
        playerLog('send', type, { [field]: positionMs ?? null });
        context.socket.send({
            roomId: context.getRoomId(),
            type,
            ...(positionMs !== undefined ? { [field]: positionMs } : {}),
            ...(inProgress ? { inProgress: true } : {}),
        });
    }

    // playback:rate (the Speed row): owner or co-host, like the other playback senders.
    function sendRate(rate: number): void {
        if (!context.canSend()) {
            return;
        }
        context.socket.send(roomRateFrame(context.getRoomId(), rate));
    }

    function sendSeekPreview(active: boolean, targetMs: number | null): void {
        if (!context.canSend() || !context.isConnected() || !context.isSnapshotSeen()) {
            return;
        }
        logSeekPreview(active, targetMs, context.getRoomId());
        context.socket.send({
            active,
            roomId: context.getRoomId(),
            type: 'seek:preview',
            ...(active && targetMs !== null ? { targetMs } : {}),
        });
    }

    // cursor:point {active, x, y}: any joined member, guests
    // included, so like sendAdvanceEnded only connected plus a seen snapshot
    // gate it. Positions are normalized to the picture rect.
    function sendCursorPoint(active: boolean, x?: number, y?: number): void {
        if (!context.isConnected() || !context.isSnapshotSeen()) {
            return;
        }
        context.socket.send({
            active,
            roomId: context.getRoomId(),
            type: 'cursor:point',
            ...(active ? { x, y } : {}),
        });
    }

    // playlist:advance {itemId, reason:'ended'} — end-of-media from any
    // joined member (guests included), so unlike sendPlayback this is not
    // canSend-gated: connected plus a seen snapshot is the join check.
    function sendAdvanceEnded(itemId: string): void {
        if (!context.isConnected() || !context.isSnapshotSeen() || itemId === '') {
            return;
        }
        context.socket.send({
            itemId,
            reason: 'ended',
            roomId: context.getRoomId(),
            type: 'playlist:advance',
        });
    }

    // sponsorblock:cancel / sponsorblock:undo: owner or co-host,
    // so gated like the playback senders.
    function sendSponsorCommand(type: SponsorCommandType): void {
        if (!context.canSend()) {
            return;
        }
        context.socket.send({ roomId: context.getRoomId(), type });
    }

    // playlist:item:error / :duration / :title: the server takes
    // these from owners and co-hosts only, so the sender holds to the same
    // gate, and only the room's current item is written. Duration and title
    // go once per item; an error is not resent while the snapshot shows the
    // item failed (see errorToReport).
    function sendItemError(itemId: string, message: string): void {
        if (!context.canSend()) {
            return;
        }
        const error = errorToReport(context.getCurrentItem(), itemId, message);
        if (error !== null) {
            context.socket.send({
                error,
                itemId,
                roomId: context.getRoomId(),
                type: 'playlist:item:error',
            });
        }
    }

    // A once-per-item report counts as sent only when the socket accepted it.
    // A refused send is logged and tried again on the player's next event.
    function sendOnceForItem(
        kind: 'duration' | 'title',
        itemId: string,
        frame: Record<string, unknown> & { type: string },
    ): void {
        context.onceFor.sendOnce(kind, itemId, () => {
            const sent = context.socket.send(frame);
            if (!sent) {
                console.error(`${frame.type} not sent: the socket is not open`, itemId);
            }
            return sent;
        });
    }

    function sendItemDuration(itemId: string, secs: number): void {
        if (!context.canSend()) {
            return;
        }
        const durationSeconds = durationToReport(context.getCurrentItem(), itemId, secs);
        if (durationSeconds !== null) {
            sendOnceForItem('duration', itemId, {
                durationSeconds,
                itemId,
                roomId: context.getRoomId(),
                type: 'playlist:item:duration',
            });
        }
    }

    function sendItemTitle(itemId: string, title: string): void {
        if (!context.canSend()) {
            return;
        }
        const text = titleToReport(context.getCurrentItem(), itemId, title);
        if (text !== null) {
            sendOnceForItem('title', itemId, {
                itemId,
                roomId: context.getRoomId(),
                title: text,
                type: 'playlist:item:title',
            });
        }
    }

    return {
        sendAdvanceEnded,
        sendCursorPoint,
        sendItemDuration,
        sendItemError,
        sendItemTitle,
        sendPlayback,
        sendRate,
        sendSeekPreview,
        sendSponsorCommand,
    };
}

export function useRoomPlayback(options: {
    socket: RoomSocket;
    getRoomId: () => string;
    canSend: () => boolean;
    isConnected: () => boolean;
    isSnapshotSeen: () => boolean;
    // The room's current item (the queue head) from the snapshot.
    getCurrentItem: () => ReportableItem | null;
}) {
    return createSenders({ ...options, onceFor: createOncePerItem() });
}
