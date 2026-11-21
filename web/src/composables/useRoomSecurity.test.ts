import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api/types';
import type { RoomSocket } from '../realtime/ws';
import { useRoomSecurity } from './useRoomSecurity';

const { patchMock } = vi.hoisted(() => ({ patchMock: vi.fn() }));

vi.mock('../api/http/rooms', () => ({
    patchRoomSettings: patchMock,
}));

type Handler = (message: never) => void;

function socketStub(handlers: Map<string, Handler>): RoomSocket {
    return {
        send: (): boolean => {
            throw new Error('settings no longer send over the socket');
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

function snapshotResponse(overrides: Record<string, unknown> = {}): Record<string, unknown> {
    return {
        roomId: 'room-1',
        ownerId: 'owner-1',
        displayName: null,
        playlist: [],
        currentIndex: 0,
        playback: {},
        participants: {},
        actionLog: [],
        roomSecurity: {
            joinPasswordEnabled: false,
            joinPasswordUpdatedAt: null,
            admissionVersion: 1,
            defaultJoinRole: 'guest',
        },
        youtubeIframe: false,
        youtubeIframeOverride: null,
        permanent: false,
        updatedAt: 100,
        generation: 1,
        structuralRevision: 1,
        ...overrides,
    };
}

function controller(handlers: Map<string, Handler>, renamed: string[] = []) {
    patchMock.mockReset();
    return useRoomSecurity(socketStub(handlers), {
        getRoomId: () => 'room-1',
        onRoomRenamed: (nextId: string) => {
            renamed.push(nextId);
        },
    });
}

describe('useRoomSecurity display name', () => {
    it('PATCHes the trimmed value', async () => {
        const handlers = new Map<string, Handler>();
        const c = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse({ displayName: 'Lounge' }));
        await expect(c.setDisplayName('  Lounge  ')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledTimes(1);
        expect(patchMock).toHaveBeenCalledWith('room-1', { displayName: 'Lounge' }, null);
        expect(c.displayName.value).toBe('Lounge');
        c.dispose();
    });

    it('PATCHes null to clear a blank name', async () => {
        const handlers = new Map<string, Handler>();
        const c = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse({ displayName: null }));
        await expect(c.setDisplayName('   ')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { displayName: null }, null);
        c.dispose();
    });

    it('merges the snapshot display name into state', () => {
        const handlers = new Map<string, Handler>();
        const c = controller(handlers);
        expect(c.displayName.value).toBeNull();
        emit(handlers, {
            type: 'room:snapshot',
            roomId: 'room-1',
            payload: { displayName: 'Lounge' },
        });
        expect(c.displayName.value).toBe('Lounge');
        emit(handlers, { type: 'room:snapshot', roomId: 'room-1', payload: { displayName: null } });
        expect(c.displayName.value).toBeNull();
        c.dispose();
    });

    it('surfaces rejections inline', async () => {
        const handlers = new Map<string, Handler>();
        const c = controller(handlers);
        patchMock.mockRejectedValue(new ApiError('slug-taken', 'That slug is already taken.'));
        await expect(c.setDisplayName('Lounge')).resolves.toBe(false);
        expect(c.settingsError.value).toBe('That slug is already taken.');
        expect(c.settingsPending.value).toBe(false);
        c.dispose();
    });
});

describe('useRoomSecurity slug', () => {
    it('PATCHes the trimmed slug and navigates to the new id', async () => {
        const handlers = new Map<string, Handler>();
        const renamed: string[] = [];
        const c = controller(handlers, renamed);
        patchMock.mockResolvedValue(snapshotResponse({ roomId: 'my-room' }));
        await expect(c.setSlug('  my-room  ')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { slug: 'my-room' }, null);
        expect(renamed).toEqual(['my-room']);
        c.dispose();
    });

    it('refuses blank and unchanged slugs without sending', async () => {
        const handlers = new Map<string, Handler>();
        const c = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse());
        await expect(c.setSlug('   ')).resolves.toBe(false);
        expect(patchMock).not.toHaveBeenCalled();
        emit(handlers, { type: 'room:snapshot', roomId: 'room-1', payload: {} });
        expect(c.slug.value).toBe('room-1');
        await expect(c.setSlug('room-1')).resolves.toBe(false);
        expect(patchMock).not.toHaveBeenCalled();
        c.dispose();
    });

    it('tracks the snapshot room id for navigation after an upgrade', () => {
        const handlers = new Map<string, Handler>();
        const c = controller(handlers);
        expect(c.slug.value).toBeNull();
        emit(handlers, { type: 'room:snapshot', roomId: 'old-room', payload: {} });
        expect(c.slug.value).toBe('old-room');
        emit(handlers, { type: 'room:snapshot', roomId: 'new-room', payload: {} });
        expect(c.slug.value).toBe('new-room');
        c.dispose();
    });
});

describe('useRoomSecurity password and role', () => {
    it('PATCHes password set and clear', async () => {
        const handlers = new Map<string, Handler>();
        const c = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse());
        await expect(c.setPassword('')).resolves.toBe(false);
        expect(patchMock).not.toHaveBeenCalled();
        await expect(c.setPassword('s3cret')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { joinPassword: 's3cret' }, null);
        await expect(c.clearPassword()).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { joinPassword: null }, null);
        c.dispose();
    });

    it('skips unchanged role and iframe values', async () => {
        const handlers = new Map<string, Handler>();
        const c = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse());
        await expect(c.setDefaultRole('guest')).resolves.toBe(false);
        await expect(c.setYoutubeIframe(null)).resolves.toBe(false);
        expect(patchMock).not.toHaveBeenCalled();
        c.dispose();
    });

    it('sends the anonymous pair when one is provided', async () => {
        const handlers = new Map<string, Handler>();
        patchMock.mockReset();
        const pair = { userId: 'anon-1', userSecret: 's3cret' };
        const c = useRoomSecurity(socketStub(handlers), {
            getRoomId: () => 'room-1',
            getAnonymousPair: () => pair,
        });
        patchMock.mockResolvedValue(snapshotResponse({ displayName: 'Anon' }));
        await expect(c.setDisplayName('Anon')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { displayName: 'Anon' }, pair);
        c.dispose();
    });
});
