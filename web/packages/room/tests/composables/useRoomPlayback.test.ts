import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import type { ReportableItem } from '@bakawatch/player/item-reports.ts';
import { describe, expect, it, vi } from 'vitest';
import { useRoomPlayback } from '../../src/composables/useRoomPlayback';

function setup(options: { canSend?: boolean; current?: ReportableItem | null } = {}) {
    const send = vi.fn(() => true);
    const current = options.current === undefined ? clip() : options.current;
    const playback = useRoomPlayback({
        socket: { send } as unknown as RoomSocket,
        getRoomId: () => 'room-1',
        canSend: () => options.canSend ?? true,
        isConnected: () => true,
        isSnapshotSeen: () => true,
        getCurrentItem: () => current,
    });
    return { send, playback };
}

function clip(overrides: Partial<ReportableItem> = {}): ReportableItem {
    return { id: 'item-1', name: 'Clip', ingestStatus: 'ready', ...overrides };
}

describe('item write-back senders', () => {
    it('sends playlist:item:error for the current item with the player message', () => {
        const { send, playback } = setup();
        playback.sendItemError('item-1', 'source not supported');
        expect(send).toHaveBeenCalledWith({
            type: 'playlist:item:error',
            roomId: 'room-1',
            itemId: 'item-1',
            error: 'source not supported',
        });
    });

    it('does not send an error for an item that is not the current one', () => {
        const { send, playback } = setup();
        playback.sendItemError('item-2', 'boom');
        expect(send).not.toHaveBeenCalled();
    });

    it('does not resend an error while the snapshot already shows the item failed', () => {
        const { send, playback } = setup({ current: clip({ ingestStatus: 'error' }) });
        playback.sendItemError('item-1', 'boom');
        expect(send).not.toHaveBeenCalled();
    });

    it('sends the duration once for a current item with none', () => {
        const { send, playback } = setup();
        playback.sendItemDuration('item-1', 3.2);
        playback.sendItemDuration('item-1', 3.2);
        expect(send).toHaveBeenCalledTimes(1);
        expect(send).toHaveBeenCalledWith({
            type: 'playlist:item:duration',
            roomId: 'room-1',
            itemId: 'item-1',
            durationSeconds: 3.2,
        });
    });

    it('does not send a duration for an item that already has one', () => {
        const { send, playback } = setup({ current: clip({ durationSeconds: 90 }) });
        playback.sendItemDuration('item-1', 3.2);
        expect(send).not.toHaveBeenCalled();
    });

    it('sends the title once, trimmed', () => {
        const { send, playback } = setup();
        playback.sendItemTitle('item-1', '  Real Title ');
        playback.sendItemTitle('item-1', 'Real Title');
        expect(send).toHaveBeenCalledTimes(1);
        expect(send).toHaveBeenCalledWith({
            type: 'playlist:item:title',
            roomId: 'room-1',
            itemId: 'item-1',
            title: 'Real Title',
        });
    });

    it('sends nothing from a member who may not mutate the room', () => {
        const { send, playback } = setup({ canSend: false });
        playback.sendItemError('item-1', 'boom');
        playback.sendItemDuration('item-1', 3.2);
        playback.sendItemTitle('item-1', 'Real Title');
        expect(send).not.toHaveBeenCalled();
    });
});
