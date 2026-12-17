import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import type { ReportableItem } from '@bakawatch/player/item-reports.ts';
import { describe, expect, it, vi } from 'vitest';

import { useRoomPlayback } from '../../src/composables/useRoomPlayback';

function setup(options: { canSend?: boolean; current?: ReportableItem | null } = {}) {
    const send = vi.fn(() => true);
    const current = options.current === undefined ? clip() : options.current;
    const playback = useRoomPlayback({
        canSend: () => options.canSend ?? true,
        getCurrentItem: () => current,
        getRoomId: () => 'room-1',
        isConnected: () => true,
        isSnapshotSeen: () => true,
        socket: { send } as unknown as RoomSocket,
    });
    return { playback, send };
}

function clip(overrides: Partial<ReportableItem> = {}): ReportableItem {
    return { id: 'item-1', ingestStatus: 'ready', name: 'Clip', ...overrides };
}

describe('item write-back senders', () => {
    it('sends playlist:item:error for the current item with the player message', () => {
        const { send, playback } = setup();
        playback.sendItemError('item-1', 'source not supported');
        expect(send).toHaveBeenCalledWith({
            error: 'source not supported',
            itemId: 'item-1',
            roomId: 'room-1',
            type: 'playlist:item:error',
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
            durationSeconds: 3.2,
            itemId: 'item-1',
            roomId: 'room-1',
            type: 'playlist:item:duration',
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
            itemId: 'item-1',
            roomId: 'room-1',
            title: 'Real Title',
            type: 'playlist:item:title',
        });
    });

    it('sends nothing from a member who may not mutate the room', () => {
        const { send, playback } = setup({ canSend: false });
        playback.sendItemError('item-1', 'boom');
        playback.sendItemDuration('item-1', 3.2);
        playback.sendItemTitle('item-1', 'Real Title');
        expect(send).not.toHaveBeenCalled();
    });

    it('sends the duration again after the socket refused the first send', () => {
        const errors = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        const { send, playback } = setup();
        send.mockReturnValueOnce(false);
        playback.sendItemDuration('item-1', 3.2);
        playback.sendItemDuration('item-1', 3.2);
        expect(send).toHaveBeenCalledTimes(2);
        expect(errors).toHaveBeenCalledWith(
            'playlist:item:duration not sent: the socket is not open',
            'item-1',
        );
        errors.mockRestore();
    });

    it('sends the title again after the socket refused the first send', () => {
        const errors = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        const { send, playback } = setup();
        send.mockReturnValueOnce(false);
        playback.sendItemTitle('item-1', 'Real Title');
        playback.sendItemTitle('item-1', 'Real Title');
        expect(send).toHaveBeenCalledTimes(2);
        errors.mockRestore();
    });
});
