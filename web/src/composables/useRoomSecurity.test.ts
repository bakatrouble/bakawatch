import { describe, expect, it } from 'vitest';
import type { RoomSocket } from '../realtime/ws';
import { useRoomSecurity } from './useRoomSecurity';

type Handler = (message: never) => void;

function socketStub(sent: unknown[], handlers: Map<string, Handler>): RoomSocket {
    return {
        send: (message: Record<string, unknown> & { type: string }): boolean => {
            sent.push(message);
            return true;
        },
        on: (type: string, handler: Handler): (() => void) => {
            handlers.set(type, handler);
            return () => {
                handlers.delete(type);
            };
        },
    } as unknown as RoomSocket;
}

function emit(handlers: Map<string, Handler>, message: unknown): void {
    handlers.get('room:snapshot')?.(message as never);
}

describe('useRoomSecurity display name', () => {
    it('sends the trimmed value', () => {
        const sent: unknown[] = [];
        const handlers = new Map<string, Handler>();
        const controller = useRoomSecurity(socketStub(sent, handlers), () => 'room-1');
        expect(controller.setDisplayName('  Lounge  ')).toBe(true);
        expect(sent).toHaveLength(1);
        expect(sent[0]).toMatchObject({ type: 'room:display-name:set', displayName: 'Lounge' });
        controller.dispose();
    });

    it('sends null to clear a blank name', () => {
        const sent: unknown[] = [];
        const handlers = new Map<string, Handler>();
        const controller = useRoomSecurity(socketStub(sent, handlers), () => 'room-1');
        expect(controller.setDisplayName('   ')).toBe(true);
        expect(sent[0]).toMatchObject({ type: 'room:display-name:set', displayName: null });
        controller.dispose();
    });

    it('merges the snapshot display name into state', () => {
        const sent: unknown[] = [];
        const handlers = new Map<string, Handler>();
        const controller = useRoomSecurity(socketStub(sent, handlers), () => 'room-1');
        expect(controller.displayName.value).toBeNull();
        emit(handlers, {
            type: 'room:snapshot',
            roomId: 'room-1',
            payload: { displayName: 'Lounge' },
        });
        expect(controller.displayName.value).toBe('Lounge');
        emit(handlers, { type: 'room:snapshot', roomId: 'room-1', payload: { displayName: null } });
        expect(controller.displayName.value).toBeNull();
        controller.dispose();
    });
});

describe('useRoomSecurity slug', () => {
    it('sends the trimmed slug', () => {
        const sent: unknown[] = [];
        const handlers = new Map<string, Handler>();
        const controller = useRoomSecurity(socketStub(sent, handlers), () => 'room-1');
        expect(controller.setSlug('  my-room  ')).toBe(true);
        expect(sent).toHaveLength(1);
        expect(sent[0]).toMatchObject({ type: 'room:slug:set', slug: 'my-room' });
        controller.dispose();
    });

    it('refuses blank and unchanged slugs without sending', () => {
        const sent: unknown[] = [];
        const handlers = new Map<string, Handler>();
        const controller = useRoomSecurity(socketStub(sent, handlers), () => 'room-1');
        expect(controller.setSlug('   ')).toBe(false);
        expect(sent).toHaveLength(0);
        emit(handlers, { type: 'room:snapshot', roomId: 'room-1', payload: {} });
        expect(controller.slug.value).toBe('room-1');
        expect(controller.setSlug('room-1')).toBe(false);
        expect(sent).toHaveLength(0);
        controller.dispose();
    });

    it('tracks the snapshot room id for navigation after an upgrade', () => {
        const sent: unknown[] = [];
        const handlers = new Map<string, Handler>();
        const controller = useRoomSecurity(socketStub(sent, handlers), () => 'old-room');
        expect(controller.slug.value).toBeNull();
        emit(handlers, { type: 'room:snapshot', roomId: 'old-room', payload: {} });
        expect(controller.slug.value).toBe('old-room');
        emit(handlers, { type: 'room:snapshot', roomId: 'new-room', payload: {} });
        expect(controller.slug.value).toBe('new-room');
        controller.dispose();
    });
});
