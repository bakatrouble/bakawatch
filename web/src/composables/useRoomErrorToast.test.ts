import { describe, expect, it, vi } from 'vitest';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { describeRoomErrorToast, useRoomActionToast, useRoomErrorToast } from './useRoomErrorToast';

const added: unknown[] = [];

vi.mock('@nuxt/ui/composables', () => ({
    useToast: () => ({
        add: (toast: unknown) => {
            added.push(toast);
        },
    }),
}));

type Handler = (message: never) => void;

function socketStub(handlers: Map<string, Handler>): RoomSocket {
    return {
        send: (): boolean => true,
        on: (type: string, handler: Handler): (() => void) => {
            handlers.set(type, handler);
            return () => {
                handlers.delete(type);
            };
        },
    } as unknown as RoomSocket;
}

function emit(handlers: Map<string, Handler>, message: unknown): void {
    handlers.get('room:error')?.(message as never);
}

describe('describeRoomErrorToast', () => {
    it('maps rate_limited with the retry wait', () => {
        expect(
            describeRoomErrorToast({
                type: 'room:error',
                payload: { code: 'rate_limited', retryAfterMs: 1500 },
            } as unknown as WireMessage),
        ).toBe('Too many actions; slow down a moment. Try again in 2s.');
    });

    it('maps rate_limited without a retry wait', () => {
        expect(
            describeRoomErrorToast({
                type: 'room:error',
                payload: { code: 'rate_limited' },
            } as unknown as WireMessage),
        ).toBe('Too many actions; slow down a moment.');
    });

    it('humanizes other codes', () => {
        expect(
            describeRoomErrorToast({
                type: 'room:error',
                payload: { code: 'invalid_payload' },
            } as unknown as WireMessage),
        ).toBe('Invalid payload.');
    });

    it('ignores non-error frames', () => {
        expect(
            describeRoomErrorToast({ type: 'room:snapshot' } as unknown as WireMessage),
        ).toBeNull();
    });
});

describe('useRoomActionToast', () => {
    it('toasts the description as a room error', () => {
        added.length = 0;
        useRoomActionToast()('The playlist is full.');
        expect(added).toEqual([
            { title: 'Room error', description: 'The playlist is full.', color: 'error' },
        ]);
    });
});

describe('useRoomErrorToast', () => {
    it('toasts on room:error with title and description', () => {
        added.length = 0;
        const handlers = new Map<string, Handler>();
        const controller = useRoomErrorToast(socketStub(handlers));
        emit(handlers, { type: 'room:error', payload: { code: 'unauthorized' } });
        expect(added).toHaveLength(1);
        expect(added[0]).toMatchObject({
            title: 'Room error',
            description: 'Unauthorized.',
            color: 'error',
        });
        controller.dispose();
    });

    it('ignores unrelated frames', () => {
        added.length = 0;
        const handlers = new Map<string, Handler>();
        const controller = useRoomErrorToast(socketStub(handlers));
        emit(handlers, { type: 'room:snapshot' });
        expect(added).toHaveLength(0);
        controller.dispose();
    });

    it('hands a missing room to the page so it can leave', () => {
        added.length = 0;
        const handlers = new Map<string, Handler>();
        const onRoomMissing = vi.fn();
        const controller = useRoomErrorToast(socketStub(handlers), { onRoomMissing });
        emit(handlers, { type: 'room:error', payload: { code: 'room_not_found' } });
        expect(added[0]).toMatchObject({ title: 'Room error', description: 'Room not found.' });
        expect(onRoomMissing).toHaveBeenCalledTimes(1);
        controller.dispose();
    });
});
