// RoomSocket reconnect behaviour. The transport (generated client) is mocked so
// the test can drop the socket and deliver frames; RoomSocket itself is real.
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

const mock = vi.hoisted(() => {
    type Listener = (message: unknown) => void;
    class MockClient {
        isOpen = false;
        private listeners = new Map<string, Listener[]>();
        private closeHandlers: Array<() => void> = [];

        constructor() {
            mock.created.push(this);
        }

        connect(): Promise<void> {
            this.isOpen = true;
            return Promise.resolve();
        }

        close(): void {
            this.isOpen = false;
        }

        send(): void {}

        onBinary(): () => void {
            return () => {};
        }

        onClose(handler: () => void): () => void {
            this.closeHandlers.push(handler);
            return () => {};
        }

        on(type: string, listener: Listener): () => void {
            const list = this.listeners.get(type) ?? [];
            list.push(listener);
            this.listeners.set(type, list);
            return () => {};
        }

        // Deliver a server frame of `type` to the bridged listeners.
        emit(type: string, message: unknown): void {
            for (const listener of this.listeners.get(type) ?? []) {
                listener(message);
            }
        }

        // The server (or network) closes this socket.
        drop(): void {
            this.isOpen = false;
            for (const handler of this.closeHandlers) {
                handler();
            }
        }
    }
    const mock = { created: [] as MockClient[], MockClient };
    return mock;
});

vi.mock('./generated/client', () => ({
    BakawatchWebSocketAPIClient: mock.MockClient,
}));

vi.mock('../telemetry/events', () => ({
    logReconnectAttempt: () => {},
    logSocketStatus: () => {},
}));

import { RoomSocket } from './ws';

// Let the promise returned by client.connect() settle.
async function flush(): Promise<void> {
    await Promise.resolve();
    await Promise.resolve();
}

describe('RoomSocket reconnect', () => {
    let socket: RoomSocket | null = null;

    beforeAll(() => {
        // RoomSocket schedules through window.setTimeout; Node has no window.
        vi.stubGlobal('window', globalThis);
    });

    beforeEach(() => {
        vi.useFakeTimers();
        mock.created.length = 0;
        socket = null;
    });

    afterEach(() => {
        socket?.close();
        vi.useRealTimers();
    });

    it('re-opens and re-joins after an ordinary drop', async () => {
        socket = new RoomSocket();
        socket.connect({ roomId: 'room-a', sessionKind: 'room' });
        await flush();
        expect(mock.created).toHaveLength(1);

        mock.created[0]?.drop();
        await vi.advanceTimersByTimeAsync(2_000);

        expect(mock.created).toHaveLength(2);
    });

    it('does not reconnect after room:deleted, so the room is not recreated', async () => {
        socket = new RoomSocket();
        socket.connect({ roomId: 'room-a', sessionKind: 'room' });
        await flush();
        const first = mock.created[0];
        expect(first).toBeDefined();

        first?.emit('room:deleted', { type: 'room:deleted', payload: { roomId: 'room-a' } });
        first?.drop();
        await vi.advanceTimersByTimeAsync(60_000);

        expect(mock.created).toHaveLength(1);
    });

    it('does not reconnect after a join is refused as room_not_found', async () => {
        socket = new RoomSocket();
        socket.connect({ roomId: 'room-a', sessionKind: 'room' });
        await flush();
        const first = mock.created[0];
        first?.emit('room:join:rejected', {
            type: 'room:join:rejected',
            payload: { reason: 'room_not_found', roomId: 'room-a' },
        });
        first?.drop();
        await vi.advanceTimersByTimeAsync(60_000);

        expect(mock.created).toHaveLength(1);
    });

    it('a connect() after room:deleted starts a fresh session', async () => {
        socket = new RoomSocket();
        socket.connect({ roomId: 'room-a', sessionKind: 'room' });
        await flush();
        mock.created[0]?.emit('room:deleted', { type: 'room:deleted' });
        mock.created[0]?.drop();

        socket.connect({ roomId: 'room-b', sessionKind: 'room' });
        await flush();

        expect(mock.created).toHaveLength(2);
        mock.created[1]?.drop();
        await vi.advanceTimersByTimeAsync(2_000);
        expect(mock.created).toHaveLength(3);
    });
});
