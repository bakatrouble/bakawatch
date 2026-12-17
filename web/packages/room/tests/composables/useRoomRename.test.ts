import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Router } from 'vue-router';

import { useRoomRename } from '../../src/composables/useRoomRename';

type Handler = (message: WireMessage) => void;

function socketStub() {
    const handlers = new Map<string, Handler>();
    const rejoin = vi.fn();
    const socket = {
        on: (type: string, handler: Handler) => {
            handlers.set(type, handler);
            return () => {
                handlers.delete(type);
            };
        },
        rejoin,
    } as unknown as RoomSocket;
    return { handlers, rejoin, socket };
}

function routerStub(query: Record<string, string> = {}) {
    const replace = vi.fn(() => Promise.resolve(undefined));
    const router = {
        currentRoute: { value: { query } },
        replace,
    } as unknown as Router;
    return { replace, router };
}

function renamedFrame(nextRoomId: unknown): WireMessage {
    return {
        payload: { nextRoomId, roomId: 'old-slug' },
        type: 'room:renamed',
    } as WireMessage;
}

describe('useRoomRename', () => {
    afterEach(() => {
        vi.restoreAllMocks();
    });

    it('a room:renamed frame re-joins under the new id and moves the route', () => {
        const { handlers, rejoin, socket } = socketStub();
        const { replace, router } = routerStub({ media: 'x' });
        useRoomRename({ routeName: 'player', router, socket });

        handlers.get('room:renamed')?.(renamedFrame('new-slug'));

        expect(rejoin).toHaveBeenCalledExactlyOnceWith('new-slug');
        expect(replace).toHaveBeenCalledExactlyOnceWith({
            name: 'player',
            params: { id: 'new-slug' },
            query: { media: 'x' },
        });
    });

    it('runs beforeMove before the socket and the URL follow', () => {
        const { handlers, rejoin, socket } = socketStub();
        const { replace, router } = routerStub();
        const order: string[] = [];
        const beforeMove = vi.fn(() => order.push('before'));
        rejoin.mockImplementation(() => order.push('rejoin'));
        replace.mockImplementation(() => {
            order.push('replace');
            return Promise.resolve(undefined);
        });
        useRoomRename({ beforeMove, routeName: 'room', router, socket });

        handlers.get('room:renamed')?.(renamedFrame('new-slug'));

        expect(beforeMove).toHaveBeenCalledWith('new-slug');
        expect(order).toEqual(['before', 'rejoin', 'replace']);
    });

    it('moveTo (the REST rename answer) makes the same move', () => {
        const { rejoin, socket } = socketStub();
        const { replace, router } = routerStub();
        const { moveTo } = useRoomRename({ routeName: 'control', router, socket });

        moveTo('answer-slug');

        expect(rejoin).toHaveBeenCalledExactlyOnceWith('answer-slug');
        expect(replace).toHaveBeenCalledExactlyOnceWith({
            name: 'control',
            params: { id: 'answer-slug' },
            query: {},
        });
    });

    it('a room:renamed frame without a nextRoomId is logged and moves nothing', () => {
        const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        const { handlers, rejoin, socket } = socketStub();
        const { replace, router } = routerStub();
        const beforeMove = vi.fn();
        useRoomRename({ beforeMove, routeName: 'embed', router, socket });

        for (const bad of ['', 42]) {
            handlers.get('room:renamed')?.(renamedFrame(bad));
        }

        expect(beforeMove).not.toHaveBeenCalled();
        expect(rejoin).not.toHaveBeenCalled();
        expect(replace).not.toHaveBeenCalled();
        expect(error).toHaveBeenCalledTimes(2);
    });

    it('a refused navigation is logged, the socket stays on the new id', async () => {
        const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        const { rejoin, socket } = socketStub();
        const failure = new Error('navigation aborted');
        const { replace, router } = routerStub();
        replace.mockImplementation(() => Promise.reject(failure));
        const { moveTo } = useRoomRename({ routeName: 'room', router, socket });

        moveTo('next-slug');
        await vi.waitFor(() => expect(error).toHaveBeenCalledTimes(1));

        expect(rejoin).toHaveBeenCalledWith('next-slug');
        expect(error.mock.calls[0]?.[1]).toBe(failure);
    });
});
