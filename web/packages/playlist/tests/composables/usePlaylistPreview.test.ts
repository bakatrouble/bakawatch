import type { RoomSocket, SocketStatus, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@bakawatch/api/http/playlist.ts', () => ({
    addPlaylistUrl: vi.fn(),
    importPlaylist: vi.fn(),
    movePlaylistItem: vi.fn(),
    removePlaylistItem: vi.fn(),
    retryPlaylistItem: vi.fn(),
}));

import { usePlaylist } from '../../src/composables/usePlaylist';

type Handler = (message: WireMessage) => void;

// A socket that keeps the subscribed handlers, so a test can deliver frames
// and status changes the way the RoomSocket would.
function fakeSocket(sendResult = true) {
    const handlers = new Map<string, Set<Handler>>();
    const statusHandlers = new Set<(status: SocketStatus) => void>();
    const socket = {
        on(type: string, handler: Handler) {
            const set = handlers.get(type) ?? new Set<Handler>();
            set.add(handler);
            handlers.set(type, set);
            return () => set.delete(handler);
        },
        onStatus(handler: (status: SocketStatus) => void) {
            statusHandlers.add(handler);
            return () => statusHandlers.delete(handler);
        },
        send: vi.fn(() => sendResult),
    };
    return {
        emit(type: string, message: WireMessage) {
            for (const handler of handlers.get(type) ?? []) {
                handler(message);
            }
        },
        setStatus(status: SocketStatus) {
            for (const handler of statusHandlers) {
                handler(status);
            }
        },
        socket: socket as unknown as RoomSocket,
    };
}

const URL = 'https://example.com/playlist?list=abc';
const notify = vi.fn<(description: string) => void>();

function roomError(code: string): WireMessage {
    return { code, type: 'room:error' } as unknown as WireMessage;
}

function startPreview(sendResult = true) {
    const fake = fakeSocket(sendResult);
    const controller = usePlaylist(fake.socket, () => 'room-1', notify);
    return { controller, fake };
}

describe('usePlaylist preview round-trip', () => {
    beforeEach(() => {
        notify.mockClear();
        vi.spyOn(console, 'error').mockImplementation(() => undefined);
    });

    it('a room:error the preview can answer with ends the pending preview', () => {
        const { controller, fake } = startPreview();
        controller.requestPreview(URL);
        expect(controller.previewPending.value).toBe(true);
        fake.emit('room:error', roomError('ssrf_blocked'));
        expect(controller.previewPending.value).toBe(false);
        expect(controller.previewError.value).toContain('ssrf_blocked');
    });

    it('a room:error of another kind leaves the pending preview alone', () => {
        const { controller, fake } = startPreview();
        controller.requestPreview(URL);
        fake.emit('room:error', roomError('forbidden'));
        expect(controller.previewPending.value).toBe(true);
        expect(controller.previewError.value).toBe('');
    });

    it('a socket that drops while a preview is pending ends it with a retry line', () => {
        const { controller, fake } = startPreview();
        controller.requestPreview(URL);
        fake.setStatus('reconnecting');
        expect(controller.previewPending.value).toBe(false);
        expect(controller.previewError.value).toBe('Preview did not arrive. Try again.');
    });

    it('a closed socket ends a pending preview the same way', () => {
        const { controller, fake } = startPreview();
        controller.requestPreview(URL);
        fake.setStatus('closed');
        expect(controller.previewPending.value).toBe(false);
        expect(controller.previewError.value).toBe('Preview did not arrive. Try again.');
    });

    it('an open socket keeps a pending preview waiting for its answer', () => {
        const { controller, fake } = startPreview();
        controller.requestPreview(URL);
        fake.setStatus('open');
        expect(controller.previewPending.value).toBe(true);
        expect(controller.previewError.value).toBe('');
    });

    it('a status change with no preview pending shows nothing', () => {
        const { controller, fake } = startPreview();
        fake.setStatus('reconnecting');
        expect(controller.previewPending.value).toBe(false);
        expect(controller.previewError.value).toBe('');
    });

    it('a preview that cannot be sent reports not connected at once', () => {
        const { controller } = startPreview(false);
        expect(controller.requestPreview(URL)).toBe(false);
        expect(controller.previewPending.value).toBe(false);
        expect(controller.previewError.value).toBe('Not connected.');
    });
});
