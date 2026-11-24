import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api/types';
import type { RoomSocket } from '../realtime/ws';

const { httpMock } = vi.hoisted(() => ({
    httpMock: {
        addPlaylistUrl: vi.fn(),
        addPlaylistLocal: vi.fn(),
        importPlaylist: vi.fn(),
        movePlaylistItem: vi.fn(),
        removePlaylistItem: vi.fn(),
        renamePlaylistItem: vi.fn(),
        retryPlaylistItem: vi.fn(),
    },
}));

vi.mock('../api/http/playlist', () => ({
    addPlaylistUrl: httpMock.addPlaylistUrl,
    addPlaylistLocal: httpMock.addPlaylistLocal,
    importPlaylist: httpMock.importPlaylist,
    movePlaylistItem: httpMock.movePlaylistItem,
    removePlaylistItem: httpMock.removePlaylistItem,
    renamePlaylistItem: httpMock.renamePlaylistItem,
    retryPlaylistItem: httpMock.retryPlaylistItem,
}));

import { usePlaylist } from './usePlaylist';

const socket = {
    send: (): boolean => true,
    on: (): (() => void) => () => undefined,
} as unknown as RoomSocket;

const refused = new ApiError(
    'ssrf-blocked',
    'This address (10.0.0.3) is on a private network and is not allowed on this server.',
);
const offline = new ApiError('network-error', 'Could not reach the server.');

const localFile = {
    localMediaId: 'local-1',
    name: 'clip.mkv',
    mimeType: 'video/x-matroska',
    sizeBytes: 10,
};

const notify = vi.fn<(description: string) => void>();

function controller() {
    return usePlaylist(socket, () => 'room-1', notify);
}

describe('usePlaylist error exposure', () => {
    beforeEach(() => {
        notify.mockClear();
        for (const fn of Object.values(httpMock)) {
            fn.mockReset();
        }
    });

    it('addUrl exposes the refusal inline and does not toast', async () => {
        httpMock.addPlaylistUrl.mockRejectedValueOnce(refused);
        const playlist = controller();
        expect(await playlist.addUrl('http://10.0.0.3/x.webm')).toBe(false);
        expect(playlist.addError.value).toBe(refused.message);
        expect(notify).not.toHaveBeenCalled();
    });

    it('addUrl shows the network line when the server cannot be reached', async () => {
        httpMock.addPlaylistUrl.mockRejectedValueOnce(offline);
        const playlist = controller();
        expect(await playlist.addUrl('https://example.com/a')).toBe(false);
        expect(playlist.addError.value).toBe('Could not reach the server.');
    });

    it('addUrl clears the previous refusal on the next attempt', async () => {
        httpMock.addPlaylistUrl.mockRejectedValueOnce(refused);
        httpMock.addPlaylistUrl.mockResolvedValueOnce({ id: 'item-1' });
        const playlist = controller();
        await playlist.addUrl('http://10.0.0.3/x.webm');
        expect(await playlist.addUrl('https://example.com/a')).toBe(true);
        expect(playlist.addError.value).toBe('');
    });

    it('addUrl ignores a blank URL without a request', async () => {
        const playlist = controller();
        expect(await playlist.addUrl('   ')).toBe(false);
        expect(httpMock.addPlaylistUrl).not.toHaveBeenCalled();
        expect(playlist.addError.value).toBe('');
    });

    it('addLocalFile reports the refusal through the notifier', async () => {
        httpMock.addPlaylistLocal.mockRejectedValueOnce(
            new ApiError('playlist-full', 'The playlist is full.'),
        );
        expect(await controller().addLocalFile(localFile)).toBe(false);
        expect(notify).toHaveBeenCalledWith('The playlist is full.');
    });

    it('moveItem reports the refusal through the notifier', async () => {
        httpMock.movePlaylistItem.mockRejectedValueOnce(
            new ApiError('not-allowed', 'You are not allowed to change the playlist.'),
        );
        expect(await controller().moveItem('item-1', 2)).toBe(false);
        expect(notify).toHaveBeenCalledWith('You are not allowed to change the playlist.');
    });

    it('renameItem reports a network failure through the notifier', async () => {
        httpMock.renamePlaylistItem.mockRejectedValueOnce(offline);
        expect(await controller().renameItem('item-1', 'New name')).toBe(false);
        expect(notify).toHaveBeenCalledWith('Could not reach the server.');
    });

    it('removeItem reports the refusal through the notifier', async () => {
        httpMock.removePlaylistItem.mockRejectedValueOnce(
            new ApiError('not-found', 'The playlist item was not found.'),
        );
        expect(await controller().removeItem('item-1')).toBe(false);
        expect(notify).toHaveBeenCalledWith('The playlist item was not found.');
    });

    it('retryItem reports the refusal through the notifier', async () => {
        httpMock.retryPlaylistItem.mockRejectedValueOnce(
            new ApiError('playlist-failed', 'Retry failed (HTTP 500).'),
        );
        expect(await controller().retryItem('item-1')).toBe(false);
        expect(notify).toHaveBeenCalledWith('Retry failed (HTTP 500).');
    });

    it('a non-ApiError failure still produces a visible line', async () => {
        httpMock.removePlaylistItem.mockRejectedValueOnce(new TypeError('boom'));
        expect(await controller().removeItem('item-1')).toBe(false);
        expect(notify).toHaveBeenCalledWith('Something went wrong.');
    });

    it('successful row actions do not notify', async () => {
        httpMock.movePlaylistItem.mockResolvedValueOnce({});
        expect(await controller().moveItem('item-1', 0)).toBe(true);
        expect(notify).not.toHaveBeenCalled();
    });
});
