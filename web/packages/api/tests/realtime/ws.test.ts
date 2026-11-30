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

        // Record every frame the socket writes (room:join included).
        send(message: unknown): void {
            mock.sent.push(message);
        }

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
    const mock = { created: [] as MockClient[], sent: [] as unknown[], MockClient };
    return mock;
});

vi.mock('../../src/realtime/generated/client', () => ({
    BakawatchWebSocketAPIClient: mock.MockClient,
}));

vi.mock('@bakawatch/shared/telemetry/events.ts', () => ({
    logReconnectAttempt: () => {},
    logSocketStatus: () => {},
}));

import { RoomSocket } from '../../src/realtime/ws';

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
        mock.sent.length = 0;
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

    describe('room:join frame built from connect()', () => {
        // The room:join frames the socket has written, in order.
        function joinFrames(): Record<string, unknown>[] {
            return mock.sent.filter(
                (frame): frame is Record<string, unknown> =>
                    typeof frame === 'object' &&
                    frame !== null &&
                    (frame as { type?: unknown }).type === 'room:join',
            );
        }

        async function connectAndJoin(join: Parameters<RoomSocket['connect']>[0]) {
            socket = new RoomSocket();
            socket.connect(join);
            await flush();
            return joinFrames();
        }

        it('trims the room id and defaults the session kind to room', async () => {
            const [frame] = await connectAndJoin({ roomId: '  room-a  ' });
            expect(frame).toMatchObject({
                type: 'room:join',
                roomId: 'room-a',
                sessionKind: 'room',
            });
            expect(typeof frame?.requestId).toBe('string');
        });

        it('forwards an explicit session kind', async () => {
            const [frame] = await connectAndJoin({ roomId: 'room-a', sessionKind: 'player' });
            expect(frame?.sessionKind).toBe('player');
        });

        it('sends the identity pair and username when present', async () => {
            const [frame] = await connectAndJoin({
                roomId: 'room-a',
                userId: 'u1',
                userSecret: 's1',
                username: 'Ana',
            });
            expect(frame).toMatchObject({ userId: 'u1', userSecret: 's1', username: 'Ana' });
        });

        it('omits the identity pair unless both halves are present', async () => {
            const [frame] = await connectAndJoin({ roomId: 'room-a', userId: 'u1' });
            expect(frame).not.toHaveProperty('userId');
            expect(frame).not.toHaveProperty('userSecret');
            expect(frame).not.toHaveProperty('username');
        });

        it('sends the join password only when it is non-empty', async () => {
            const [empty] = await connectAndJoin({ roomId: 'room-a', joinPassword: '' });
            expect(empty).not.toHaveProperty('joinPassword');

            mock.sent.length = 0;
            socket?.close();
            const [withPassword] = await connectAndJoin({ roomId: 'room-a', joinPassword: 'pw' });
            expect(withPassword?.joinPassword).toBe('pw');
        });

        it('never sends an initialMediaUrl field, even when the caller passes one', async () => {
            const withExtra = { roomId: 'room-1', initialMediaUrl: 'https://example.com/a.mp4' };
            const [frame] = await connectAndJoin(withExtra);
            expect(frame?.roomId).toBe('room-1');
            expect(frame).not.toHaveProperty('initialMediaUrl');
        });
    });
});
