// RoomSocket reconnect behaviour. The transport (generated client) is mocked so
// the test can drop the socket and deliver frames; RoomSocket itself is real.
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

const mock = vi.hoisted(() => {
    type Listener = (message: unknown) => void;
    class MockClient {
        isOpen = false;
        private listeners = new Map<string, Listener[]>();
        private closeHandlers: (() => void)[] = [];

        constructor() {
            state.created.push(this);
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
            state.sent.push(message);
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
    const state = { MockClient, created: [] as MockClient[], sent: [] as unknown[] };
    return state;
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

// The room:join frames the socket has written, in order.
function joinFrames(): Record<string, unknown>[] {
    return mock.sent.filter(
        (frame): frame is Record<string, unknown> =>
            typeof frame === 'object' &&
            frame !== null &&
            (frame as { type?: unknown }).type === 'room:join',
    );
}

describe('RoomSocket reconnect', () => {
    let socket: RoomSocket | null = null;

    async function connectAndJoin(join: Parameters<RoomSocket['connect']>[0]) {
        socket = new RoomSocket();
        socket.connect(join);
        await flush();
        return joinFrames();
    }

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
        await vi.advanceTimersByTimeAsync(2000);

        expect(mock.created).toHaveLength(2);
    });

    it('does not reconnect after room:deleted, so the room is not recreated', async () => {
        socket = new RoomSocket();
        socket.connect({ roomId: 'room-a', sessionKind: 'room' });
        await flush();
        const [first] = mock.created;
        expect(first).toBeDefined();

        first?.emit('room:deleted', { payload: { roomId: 'room-a' }, type: 'room:deleted' });
        first?.drop();
        await vi.advanceTimersByTimeAsync(60_000);

        expect(mock.created).toHaveLength(1);
    });

    it('does not reconnect after a join is refused as room_not_found', async () => {
        socket = new RoomSocket();
        socket.connect({ roomId: 'room-a', sessionKind: 'room' });
        await flush();
        const [first] = mock.created;
        first?.emit('room:join:rejected', {
            payload: { reason: 'room_not_found', roomId: 'room-a' },
            type: 'room:join:rejected',
        });
        first?.drop();
        await vi.advanceTimersByTimeAsync(60_000);

        expect(mock.created).toHaveLength(1);
    });

    it('a connect() after room:deleted starts a fresh session', async () => {
        await connectAndJoin({ roomId: 'room-a', sessionKind: 'room' });
        mock.created[0]?.emit('room:deleted', { type: 'room:deleted' });
        mock.created[0]?.drop();

        await connectAndJoin({ roomId: 'room-b', sessionKind: 'room' });

        expect(mock.created).toHaveLength(2);
        mock.created[1]?.drop();
        await vi.advanceTimersByTimeAsync(2000);
        expect(mock.created).toHaveLength(3);
    });

    describe('room:join frame built from connect()', () => {
        it('trims the room id and defaults the session kind to room', async () => {
            const [frame] = await connectAndJoin({ roomId: '  room-a  ' });
            expect(frame).toMatchObject({
                roomId: 'room-a',
                sessionKind: 'room',
                type: 'room:join',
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
            const [empty] = await connectAndJoin({ joinPassword: '', roomId: 'room-a' });
            expect(empty).not.toHaveProperty('joinPassword');

            mock.sent.length = 0;
            socket?.close();
            const [withPassword] = await connectAndJoin({ joinPassword: 'pw', roomId: 'room-a' });
            expect(withPassword?.joinPassword).toBe('pw');
        });

        it('never sends an initialMediaUrl field, even when the caller passes one', async () => {
            const withExtra = { initialMediaUrl: 'https://example.com/a.mp4', roomId: 'room-1' };
            const [frame] = await connectAndJoin(withExtra);
            expect(frame?.roomId).toBe('room-1');
            expect(frame).not.toHaveProperty('initialMediaUrl');
        });
    });
});

// A frame as the bridged client delivers it: the room id on the envelope and
// in the payload.
function serverFrame(type: string, roomId: string) {
    return { payload: { roomId }, roomId, type };
}

// A rejoin under another room: frames still in flight for the room left
// reach the socket before the new room's snapshot, and must not reach the page.
describe('RoomSocket rejoin', () => {
    let socket: RoomSocket | null = null;

    beforeAll(() => {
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

    async function joined(roomId: string): Promise<RoomSocket> {
        socket = new RoomSocket();
        socket.connect({ roomId, sessionKind: 'room' });
        await flush();
        return socket;
    }

    it('drops the frames of the room it left', async () => {
        const live = await joined('room-a');
        const rooms: string[] = [];
        live.on('presence:batch', (message) => rooms.push(String(message.roomId)));

        live.rejoin('room-b');
        const [client] = mock.created;
        client?.emit('presence:batch', serverFrame('presence:batch', 'room-a'));
        client?.emit('presence:batch', serverFrame('presence:batch', 'room-b'));

        expect(rooms).toEqual(['room-b']);
    });

    it('drops a late snapshot of the room it left and takes the new room snapshot', async () => {
        const live = await joined('room-a');
        const snapshots: string[] = [];
        live.on('room:snapshot', (message) => snapshots.push(String(message.roomId)));

        live.rejoin('room-b');
        const [client] = mock.created;
        client?.emit('room:snapshot', serverFrame('room:snapshot', 'room-a'));
        client?.emit('room:snapshot', serverFrame('room:snapshot', 'room-b'));

        expect(snapshots).toEqual(['room-b']);
    });

    it('drops a late frame of the room it left, after the new room snapshot', async () => {
        const live = await joined('room-a');
        const rooms: string[] = [];
        live.on('presence:batch', (message) => rooms.push(String(message.roomId)));

        live.rejoin('room-b');
        const [client] = mock.created;
        client?.emit('room:snapshot', serverFrame('room:snapshot', 'room-b'));
        client?.emit('presence:batch', serverFrame('presence:batch', 'room-a'));
        client?.emit('presence:batch', serverFrame('presence:batch', 'room-b'));

        expect(rooms).toEqual(['room-b']);
    });

    it('a rejoin under the same room id drops nothing', async () => {
        const live = await joined('room-a');
        const rooms: string[] = [];
        live.on('presence:batch', (message) => rooms.push(String(message.roomId)));

        live.rejoin('room-a');
        const [client] = mock.created;
        client?.emit('presence:batch', serverFrame('presence:batch', 'room-a'));

        expect(rooms).toEqual(['room-a']);
    });
});

describe('anonymous identity', () => {
    // The pair lives in module memory, so a fresh module instance is a fresh page load.
    async function pageLoad(): Promise<typeof import('../../src/realtime/ws')> {
        vi.resetModules();
        return import('../../src/realtime/ws');
    }

    beforeEach(() => {
        vi.stubGlobal('window', globalThis);
    });

    it('keeps the pair out of browser storage', async () => {
        const storage = {
            clear: vi.fn(),
            getItem: vi.fn((): string | null => null),
            key: vi.fn((): string | null => null),
            length: 0,
            removeItem: vi.fn(),
            setItem: vi.fn(),
        };
        vi.stubGlobal('localStorage', storage);
        const ws = await pageLoad();
        ws.ensureAnonymousIdentity();
        ws.readAnonymousIdentity();
        expect(storage.setItem).not.toHaveBeenCalled();
        expect(storage.getItem).not.toHaveBeenCalled();
    });

    it('reads null before any identity is made, then the same pair on every call', async () => {
        const ws = await pageLoad();
        expect(ws.readAnonymousIdentity()).toBeNull();
        const made = ws.ensureAnonymousIdentity();
        expect(made.uid).not.toBe('');
        expect(made.secret.length).toBeGreaterThanOrEqual(32);
        expect(ws.ensureAnonymousIdentity()).toEqual(made);
        expect(ws.readAnonymousIdentity()).toEqual(made);
    });

    it('hands out copies, so a caller cannot change the stored pair', async () => {
        const ws = await pageLoad();
        const made = ws.ensureAnonymousIdentity();
        made.secret = 'tampered';
        expect(ws.readAnonymousIdentity()?.secret).not.toBe('tampered');
    });

    it('a new page load mints a new identity (the documented tradeoff)', async () => {
        const first = (await pageLoad()).ensureAnonymousIdentity();
        const second = (await pageLoad()).ensureAnonymousIdentity();
        expect(second.uid).not.toBe(first.uid);
        expect(second.secret).not.toBe(first.secret);
    });
});
