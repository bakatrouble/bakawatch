import { describe, expect, it, vi } from 'vitest';
import { createRoom, updateParticipantRole } from '../../src/http/rooms';
import { ApiError } from '../../src/types';

const { sdkMock } = vi.hoisted(() => ({ sdkMock: vi.fn() }));

vi.mock('../../src/generated', () => ({
    createRoomHandler: sdkMock,
    deleteRoomHandler: vi.fn(),
    patchRoomSettings: vi.fn(),
    updateParticipantRole: sdkMock,
}));

function snapshot(overrides: Record<string, unknown> = {}): Record<string, unknown> {
    return { roomId: 'room-1', participants: {}, ...overrides };
}

function ok(body: Record<string, unknown>): void {
    sdkMock.mockResolvedValueOnce({
        data: body,
        error: undefined,
        response: new Response(JSON.stringify(body), { status: 200 }),
    });
}

function fail(status: number, type: string): void {
    sdkMock.mockResolvedValueOnce({
        data: undefined,
        error: { type, title: 'Failed', status, error: type.split(':').pop() },
        response: new Response(JSON.stringify({ type }), { status }),
    });
}

async function codeOf(promise: Promise<unknown>): Promise<string> {
    try {
        await promise;
    } catch (error) {
        expect(error).toBeInstanceOf(ApiError);
        return (error as ApiError).code;
    }
    throw new Error('expected the call to reject');
}

describe('updateParticipantRole', () => {
    it('sends role plus the anonymous pair and resolves the snapshot', async () => {
        ok(snapshot());
        const pair = { userId: 'anon-1', userSecret: 's3cret' };
        const data = await updateParticipantRole('room-1', 'guest-1', 'cohost', pair);
        expect(data.roomId).toBe('room-1');
        expect(sdkMock).toHaveBeenCalledWith({
            path: { id: 'room-1', userId: 'guest-1' },
            body: { role: 'cohost', identity: { userId: 'anon-1', userSecret: 's3cret' } },
        });
    });

    it('omits the pair for logged-in callers', async () => {
        ok(snapshot());
        await updateParticipantRole('room-1', 'guest-1', 'guest', null);
        expect(sdkMock).toHaveBeenCalledWith({
            path: { id: 'room-1', userId: 'guest-1' },
            body: { role: 'guest' },
        });
    });

    it('maps problem codes to stable ApiError codes', async () => {
        fail(400, 'bakawatch:problem:last_owner');
        await expect(codeOf(updateParticipantRole('room-1', 'owner-1', 'guest'))).resolves.toBe(
            'last-owner',
        );
        fail(400, 'bakawatch:problem:invalid_payload');
        await expect(codeOf(updateParticipantRole('room-1', 'guest-1', 'guest'))).resolves.toBe(
            'invalid-payload',
        );
        fail(422, 'bakawatch:problem:unprocessable_entity');
        await expect(codeOf(updateParticipantRole('room-1', 'guest-1', 'guest'))).resolves.toBe(
            'invalid-payload',
        );
        fail(403, 'bakawatch:problem:unauthorized');
        await expect(codeOf(updateParticipantRole('room-1', 'guest-1', 'guest'))).resolves.toBe(
            'not-allowed',
        );
        fail(404, 'bakawatch:problem:target_not_in_room');
        await expect(codeOf(updateParticipantRole('room-1', 'nobody', 'guest'))).resolves.toBe(
            'not-found',
        );
    });
});

describe('createRoom', () => {
    it('posts no roomId for a random slug and resolves the claimed id', async () => {
        ok({ roomId: 'brave-otter' });
        await expect(createRoom(null, null)).resolves.toBe('brave-otter');
        expect(sdkMock).toHaveBeenCalledWith({ body: {} });
    });

    it('posts the custom slug and the anonymous pair', async () => {
        ok({ roomId: 'my-room' });
        const pair = { userId: 'anon-1', userSecret: 's3cret' };
        await expect(createRoom('my-room', pair)).resolves.toBe('my-room');
        expect(sdkMock).toHaveBeenCalledWith({
            body: { roomId: 'my-room', identity: { userId: 'anon-1', userSecret: 's3cret' } },
        });
    });

    it('maps each refusal to a stable ApiError code', async () => {
        const cases: Array<[number, string, string]> = [
            [409, 'bakawatch:problem:slug_taken', 'slug-taken'],
            [400, 'bakawatch:problem:slug_invalid', 'slug-invalid'],
            [403, 'bakawatch:problem:create_forbidden', 'not-allowed'],
            [403, 'bakawatch:problem:custom_slug_requires_login', 'custom-slug-requires-login'],
            [401, 'bakawatch:problem:unauthenticated', 'not-logged-in'],
            [500, 'bakawatch:problem:internal_error', 'create-failed'],
        ];
        for (const [status, type, code] of cases) {
            fail(status, type);
            expect(await codeOf(createRoom('x', null)), type).toBe(code);
        }
    });
});

describe('listMyRooms', () => {
    it('accepts the RFC 3339 createdAt and drops a numeric one', async () => {
        const { listMyRooms } = await import('../../src/http/rooms');
        const row = (createdAt: unknown) => ({
            roomId: 'room-1',
            createdAt,
            hasPassword: false,
            defaultJoinRole: 'guest',
            permanent: true,
            currentItem: null,
            viewerCount: 1,
        });
        const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
            new Response(
                JSON.stringify({
                    rooms: [row('2023-11-14T22:13:20.123Z'), row(1_700_000_000_123)],
                }),
                { status: 200 },
            ),
        );
        const rooms = await listMyRooms();
        expect(rooms.map((room) => room.createdAt)).toEqual(['2023-11-14T22:13:20.123Z']);
        fetchMock.mockRestore();
    });
});
