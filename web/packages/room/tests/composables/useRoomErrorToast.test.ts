import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import { describe, expect, it, vi } from 'vitest';

import { useRoomActionToast, useRoomErrorToast } from '../../src/composables/useRoomErrorToast';

const added: unknown[] = [];

// Records each sonner call as one flat object: the title, its options, and the toast type.
vi.mock('vue-sonner', () => {
    // Must stay inside the hoisted factory: vi.mock runs above module-level consts (TDZ).
    // oxlint-disable-next-line unicorn/consistent-function-scoping
    const record =
        (type: string) =>
        (title: string, data: Record<string, unknown> = {}) => {
            added.push({ title, type, ...data });
            return data.id ?? 'toast';
        };
    return {
        toast: Object.assign(record('default'), {
            dismiss: vi.fn(),
            error: record('error'),
            loading: record('loading'),
            success: record('success'),
            warning: record('warning'),
        }),
    };
});

type Handler = (message: never) => void;

function socketStub(handlers: Map<string, Handler>): RoomSocket {
    return {
        on: (type: string, handler: Handler): (() => void) => {
            handlers.set(type, handler);
            return () => {
                handlers.delete(type);
            };
        },
        send: (): boolean => true,
    } as unknown as RoomSocket;
}

function emit(handlers: Map<string, Handler>, message: unknown): void {
    handlers.get('room:error')?.(message as never);
}

// Emits one room:error frame and returns the description of the toast it raised.
function descriptionFor(payload: Record<string, unknown>): string | undefined {
    added.length = 0;
    const handlers = new Map<string, Handler>();
    const controller = useRoomErrorToast(socketStub(handlers));
    emit(handlers, { payload, type: 'room:error' });
    controller.dispose();
    return (added.at(-1) as { description?: string } | undefined)?.description;
}

describe('useRoomActionToast', () => {
    it('toasts the description as a room error', () => {
        added.length = 0;
        useRoomActionToast()('The playlist is full.');
        expect(added).toEqual([
            { description: 'The playlist is full.', title: 'Room error', type: 'error' },
        ]);
    });
});

describe('useRoomErrorToast', () => {
    it('toasts on room:error with title and description', () => {
        added.length = 0;
        const handlers = new Map<string, Handler>();
        const controller = useRoomErrorToast(socketStub(handlers));
        emit(handlers, { payload: { code: 'unauthorized' }, type: 'room:error' });
        expect(added).toHaveLength(1);
        expect(added[0]).toMatchObject({
            description: 'Unauthorized.',
            title: 'Room error',
            type: 'error',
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
        emit(handlers, { payload: { code: 'room_not_found' }, type: 'room:error' });
        expect(added[0]).toMatchObject({ description: 'Room not found.', title: 'Room error' });
        expect(onRoomMissing).toHaveBeenCalledTimes(1);
        controller.dispose();
    });

    it('turns rate_limited into a wait, rounding the retry up to whole seconds', () => {
        expect(descriptionFor({ code: 'rate_limited', retryAfterMs: 1500 })).toBe(
            'Too many actions; slow down a moment. Try again in 2s.',
        );
        expect(descriptionFor({ code: 'rate_limited', retryAfterMs: 1000 })).toBe(
            'Too many actions; slow down a moment. Try again in 1s.',
        );
        expect(descriptionFor({ code: 'rate_limited', retryAfterMs: 1001 })).toBe(
            'Too many actions; slow down a moment. Try again in 2s.',
        );
    });

    it('omits the wait from rate_limited when no usable retry time is sent', () => {
        const plain = 'Too many actions; slow down a moment.';
        expect(descriptionFor({ code: 'rate_limited' })).toBe(plain);
        expect(descriptionFor({ code: 'rate_limited', retryAfterMs: 0 })).toBe(plain);
        expect(descriptionFor({ code: 'rate_limited', retryAfterMs: 'soon' })).toBe(plain);
    });

    it('humanizes other codes', () => {
        expect(descriptionFor({ code: 'invalid_payload' })).toBe('Invalid payload.');
        expect(descriptionFor({ code: 'x' })).toBe('X.');
    });

    it('reads an empty or missing code as a generic room error', () => {
        expect(descriptionFor({ code: '' })).toBe('Room error.');
        expect(descriptionFor({ code: '   ' })).toBe('Room error.');
        expect(descriptionFor({})).toBe('Room error.');
    });
});
