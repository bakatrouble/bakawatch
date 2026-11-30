import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import { ApiError } from '@bakawatch/api/types.ts';
import { describe, expect, it, vi } from 'vitest';

import { useRoomSecurity } from '../../src/composables/useRoomSecurity';

const { patchMock } = vi.hoisted(() => ({ patchMock: vi.fn() }));

vi.mock('@bakawatch/api/http/rooms.ts', () => ({
    patchRoomSettings: patchMock,
}));

type Handler = (message: never) => void;

function socketStub(handlers: Map<string, Handler>): RoomSocket {
    return {
        on: (type: string, handler: Handler): (() => void) => {
            handlers.set(type, handler);
            return () => {
                handlers.delete(type);
            };
        },
        send: (): boolean => {
            throw new Error('settings no longer send over the socket');
        },
    } as unknown as RoomSocket;
}

function emit(handlers: Map<string, Handler>, message: unknown): void {
    handlers.get('room:snapshot')?.(message as never);
}

function snapshotResponse(overrides: Record<string, unknown> = {}): Record<string, unknown> {
    return {
        actionLog: [],
        displayName: null,
        generation: 1,
        owners: ['owner-1'],
        participants: {},
        permanent: false,
        playback: {},
        playlist: [],
        revision: 1,
        roomId: 'room-1',
        roomSecurity: {
            admissionVersion: 1,
            defaultJoinRole: 'guest',
            joinPasswordEnabled: false,
            joinPasswordUpdatedAt: null,
        },
        updatedAt: 100,
        youtubeIframe: false,
        youtubeIframeOverride: null,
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
        const security = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse({ displayName: 'Lounge' }));
        await expect(security.setDisplayName('  Lounge  ')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledTimes(1);
        expect(patchMock).toHaveBeenCalledWith('room-1', { displayName: 'Lounge' }, null);
        expect(security.displayName.value).toBe('Lounge');
    });

    it('PATCHes null to clear a blank name', async () => {
        const handlers = new Map<string, Handler>();
        const security = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse({ displayName: null }));
        await expect(security.setDisplayName('   ')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { displayName: null }, null);
    });

    it('merges the snapshot display name into state', () => {
        const handlers = new Map<string, Handler>();
        const security = controller(handlers);
        expect(security.displayName.value).toBeNull();
        emit(handlers, {
            payload: { displayName: 'Lounge' },
            roomId: 'room-1',
            type: 'room:snapshot',
        });
        expect(security.displayName.value).toBe('Lounge');
        emit(handlers, { payload: { displayName: null }, roomId: 'room-1', type: 'room:snapshot' });
        expect(security.displayName.value).toBeNull();
    });

    it('surfaces rejections inline', async () => {
        const handlers = new Map<string, Handler>();
        const security = controller(handlers);
        patchMock.mockRejectedValue(new ApiError('slug-taken', 'That slug is already taken.'));
        await expect(security.setDisplayName('Lounge')).resolves.toBe(false);
        expect(security.settingsError.value).toBe('That slug is already taken.');
        expect(security.settingsPending.value).toBe(false);
    });
});

describe('useRoomSecurity slug', () => {
    it('PATCHes the trimmed slug and navigates to the new id', async () => {
        const handlers = new Map<string, Handler>();
        const renamed: string[] = [];
        const security = controller(handlers, renamed);
        patchMock.mockResolvedValue(snapshotResponse({ roomId: 'my-room' }));
        await expect(security.setSlug('  my-room  ')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { slug: 'my-room' }, null);
        expect(renamed).toEqual(['my-room']);
    });

    it('refuses blank and unchanged slugs without sending', async () => {
        const handlers = new Map<string, Handler>();
        const security = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse());
        await expect(security.setSlug('   ')).resolves.toBe(false);
        expect(patchMock).not.toHaveBeenCalled();
        emit(handlers, { payload: {}, roomId: 'room-1', type: 'room:snapshot' });
        expect(security.slug.value).toBe('room-1');
        await expect(security.setSlug('room-1')).resolves.toBe(false);
        expect(patchMock).not.toHaveBeenCalled();
    });

    it('tracks the snapshot room id for navigation after an upgrade', () => {
        const handlers = new Map<string, Handler>();
        const security = controller(handlers);
        expect(security.slug.value).toBeNull();
        emit(handlers, { payload: {}, roomId: 'old-room', type: 'room:snapshot' });
        expect(security.slug.value).toBe('old-room');
        emit(handlers, { payload: {}, roomId: 'new-room', type: 'room:snapshot' });
        expect(security.slug.value).toBe('new-room');
    });
});

describe('useRoomSecurity password and role', () => {
    it('PATCHes password set and clear', async () => {
        const handlers = new Map<string, Handler>();
        const security = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse());
        await expect(security.setPassword('')).resolves.toBe(false);
        expect(patchMock).not.toHaveBeenCalled();
        await expect(security.setPassword('s3cret')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { joinPassword: 's3cret' }, null);
        await expect(security.clearPassword()).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { joinPassword: null }, null);
    });

    it('skips unchanged role and iframe values', async () => {
        const handlers = new Map<string, Handler>();
        const security = controller(handlers);
        patchMock.mockResolvedValue(snapshotResponse());
        await expect(security.setDefaultRole('guest')).resolves.toBe(false);
        await expect(security.setYoutubeIframe(null)).resolves.toBe(false);
        expect(patchMock).not.toHaveBeenCalled();
    });

    it('sends the anonymous pair when one is provided', async () => {
        const handlers = new Map<string, Handler>();
        patchMock.mockReset();
        const pair = { userId: 'anon-1', userSecret: 's3cret' };
        const security = useRoomSecurity(socketStub(handlers), {
            getAnonymousPair: () => pair,
            getRoomId: () => 'room-1',
        });
        patchMock.mockResolvedValue(snapshotResponse({ displayName: 'Anon' }));
        await expect(security.setDisplayName('Anon')).resolves.toBe(true);
        expect(patchMock).toHaveBeenCalledWith('room-1', { displayName: 'Anon' }, pair);
    });
});
