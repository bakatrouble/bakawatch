// Room mutations (delete, kick, participant role, settings) plus the owned-room
// list. The mutations go through the generated SDK; `listMyRooms` uses plain
// fetch.

import { readAnonymousIdentity } from '../../realtime/ws';
import { logApiFailure } from '../../telemetry/events';
import type {
    CreateRoomRequest,
    DeleteRequest,
    ParticipantKickRequest,
    ParticipantRoleRequest,
    RoomSettingsPatch,
    RoomSnapshotPayload,
} from '../generated';
import {
    createRoomHandler as createRoomHandlerSdk,
    deleteRoomHandler as deleteRoomHandlerSdk,
    kickParticipant as kickParticipantSdk,
    patchRoomSettings as patchRoomSettingsSdk,
    updateParticipantRole as updateParticipantRoleSdk,
} from '../generated';
import { ApiError } from '../types';
import { isMalformedBody, PROBLEM_TYPE, problemFrom, problemText } from './problem';
import { API_BASE, networkError } from './shared';

export type {
    ParticipantKickRequest,
    ParticipantRoleRequest,
    RoomSettingsPatch,
    RoomSnapshotPayload,
};

// GET /api/me/rooms row: every room the logged-in account owns, newest
// first, at most 200.
export interface MyRoomCurrentItem {
    // Item name, or the source URL when the item has no name.
    name: string;
    // Server thumbnail, null when the item has none yet.
    thumbnailUrl?: string | null;
}

export interface MyRoomRow {
    roomId: string;
    // Optional display name (null when unset); the header helper
    // falls back to the slug.
    displayName?: string | null;
    createdAt: number;
    hasPassword: boolean;
    defaultJoinRole: string;
    // Custom-slug rooms are permanent; random-slug rooms without it
    // are temporary and cleaned up after 24 h empty.
    permanent: boolean;
    // The current playlist item, null when nothing is queued.
    currentItem: MyRoomCurrentItem | null;
    // Joined viewers, from the live room state.
    viewerCount: number;
}

// GET /api/me/rooms through plain fetch, which keeps the row validation here
// and logs every failure through `logApiFailure`; the generated SDK also has
// this operation. Session cookie authenticates the call;
// 401 means nobody is logged in.
export async function listMyRooms(): Promise<MyRoomRow[]> {
    const startedAt = Date.now();
    let response: Response;
    try {
        response = await fetch(`${API_BASE}/api/me/rooms`, { credentials: 'same-origin' });
    } catch {
        logApiFailure('GET', '/api/me/rooms', 0, Date.now() - startedAt);
        throw networkError();
    }
    if (response.status === 401) {
        logApiFailure('GET', '/api/me/rooms', 401, Date.now() - startedAt);
        throw new ApiError('not-logged-in', 'Log in to see your rooms.');
    }
    if (!response.ok) {
        logApiFailure('GET', '/api/me/rooms', response.status, Date.now() - startedAt);
        throw new ApiError('rooms-failed', `Could not load rooms (HTTP ${response.status}).`);
    }
    let body: unknown;
    try {
        body = await response.json();
    } catch {
        throw new ApiError('rooms-failed', 'Could not load rooms.');
    }
    const rooms =
        typeof body === 'object' && body !== null && 'rooms' in body
            ? (body as { rooms: unknown }).rooms
            : undefined;
    if (!Array.isArray(rooms)) {
        throw new ApiError('rooms-failed', 'Could not load rooms.');
    }
    return rooms.filter(isMyRoomRow).slice(0, 200);
}

function isMyRoomRow(row: unknown): row is MyRoomRow {
    if (
        typeof row !== 'object' ||
        row === null ||
        !('roomId' in row) ||
        typeof (row as { roomId: unknown }).roomId !== 'string'
    ) {
        return false;
    }
    const displayName = (row as { displayName?: unknown }).displayName;
    const permanent = (row as { permanent?: unknown }).permanent;
    const viewerCount = (row as { viewerCount?: unknown }).viewerCount;
    const currentItem = (row as { currentItem?: unknown }).currentItem;
    return (
        'createdAt' in row &&
        typeof (row as { createdAt: unknown }).createdAt === 'number' &&
        'hasPassword' in row &&
        typeof (row as { hasPassword: unknown }).hasPassword === 'boolean' &&
        'defaultJoinRole' in row &&
        typeof (row as { defaultJoinRole: unknown }).defaultJoinRole === 'string' &&
        'permanent' in row &&
        typeof permanent === 'boolean' &&
        (displayName === undefined || displayName === null || typeof displayName === 'string') &&
        'viewerCount' in row &&
        typeof viewerCount === 'number' &&
        Number.isFinite(viewerCount) &&
        'currentItem' in row &&
        (currentItem === null || isMyRoomCurrentItem(currentItem))
    );
}

function isMyRoomCurrentItem(item: unknown): item is MyRoomCurrentItem {
    if (typeof item !== 'object' || item === null) {
        return false;
    }
    const record = item as { name?: unknown; thumbnailUrl?: unknown };
    if (typeof record.name !== 'string') {
        return false;
    }
    const thumbnailUrl = record.thumbnailUrl;
    return thumbnailUrl === undefined || thumbnailUrl === null || typeof thumbnailUrl === 'string';
}

// POST /api/rooms: create a room and answer with its id. `roomId` asks for a
// custom slug (logged-in callers only); null takes a random slug. Logged-in
// callers authenticate with the session cookie; anonymous callers pass their
// browser-kept pair as `identity`. Failures throw ApiError with a stable code.
export async function createRoom(
    roomId: string | null,
    anonymous: AnonymousRoomPair | null,
): Promise<string> {
    const startedAt = Date.now();
    const body: CreateRoomRequest = {};
    if (roomId !== null) {
        body.roomId = roomId;
    }
    if (anonymous) {
        body.identity = { userId: anonymous.userId, userSecret: anonymous.userSecret };
    }
    const result = await createRoomHandlerSdk({ body });
    if (result.error === undefined && result.data !== undefined) {
        return result.data.roomId;
    }
    if (result.response === undefined) {
        logApiFailure('POST', '/api/rooms', 0, Date.now() - startedAt);
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure('POST', '/api/rooms', status, Date.now() - startedAt);
    const problem = problemFrom(result.response, result.error);
    if (problem.type === PROBLEM_TYPE.slugTaken) {
        throw new ApiError('slug-taken', 'That slug is already taken.');
    }
    if (problem.type === PROBLEM_TYPE.slugInvalid) {
        throw new ApiError(
            'slug-invalid',
            'That slug is not valid. Use 1–128 chars: a–z, 0–9, - or _.',
        );
    }
    if (problem.type === PROBLEM_TYPE.createForbidden) {
        throw new ApiError(
            'not-allowed',
            'Room creation is disabled for guests right now. Log in first.',
        );
    }
    if (problem.type === PROBLEM_TYPE.customSlugRequiresLogin) {
        throw new ApiError(
            'custom-slug-requires-login',
            'Custom slugs need a login. Use the random room button or log in.',
        );
    }
    if (status === 401) {
        throw new ApiError('not-logged-in', 'Log in to create a room.');
    }
    throw new ApiError(
        'create-failed',
        problemText(problem, `Room creation failed (HTTP ${status}).`),
    );
}

// DELETE /api/rooms/{id}: body `{confirm: "<slug>"}` matches the room slug
// exactly. Logged-in callers authenticate with the session cookie; anonymous
// owners send the browser-kept userId + userSecret pair as `identity`, which
// the server ignores when a session is present.
export async function deleteRoom(id: string, confirm: string): Promise<void> {
    const startedAt = Date.now();
    const pair = readAnonymousIdentity();
    const body: DeleteRequest = pair
        ? { confirm, identity: { userId: pair.uid, userSecret: pair.secret } }
        : { confirm };
    const result = await deleteRoomHandlerSdk({ path: { id }, body });
    if (result.error === undefined && result.data !== undefined) {
        return;
    }
    if (result.response === undefined) {
        logApiFailure('DELETE', '/api/rooms/{id}', 0, Date.now() - startedAt);
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure('DELETE', '/api/rooms/{id}', status, Date.now() - startedAt);
    const problem = problemFrom(result.response, result.error);
    if (status === 400 && problem.type === PROBLEM_TYPE.confirmMismatch) {
        throw new ApiError('confirm-mismatch', 'Confirmation does not match the room slug.');
    }
    if (status === 401) {
        throw new ApiError('not-logged-in', 'Log in to delete this room.');
    }
    if (status === 403) {
        throw new ApiError('not-allowed', 'You are not allowed to delete this room.');
    }
    if (status === 404) {
        throw new ApiError('not-found', 'Room not found.');
    }
    throw new ApiError('delete-failed', problemText(problem, `Delete failed (HTTP ${status}).`));
}

// PUT /api/rooms/{id}/participants/{userId}/role: owner-only participant
// role change.
// socket message. Logged-in callers authenticate with the session cookie;
// anonymous owners pass their browser-kept userId + userSecret pair, which
// the server ignores when a session is present. Success resolves with the
// updated snapshot payload; failures throw ApiError with a stable code.
export type ParticipantRole = 'moderator' | 'guest';

export async function updateParticipantRole(
    id: string,
    targetUserId: string,
    role: ParticipantRole,
    anonymous?: AnonymousRoomPair | null,
): Promise<RoomSnapshotPayload> {
    const startedAt = Date.now();
    const body: ParticipantRoleRequest = { role };
    if (anonymous) {
        body.identity = { userId: anonymous.userId, userSecret: anonymous.userSecret };
    }
    const result = await updateParticipantRoleSdk({ path: { id, userId: targetUserId }, body });
    if (result.error === undefined && result.data !== undefined) {
        return result.data;
    }
    if (result.response === undefined) {
        logApiFailure(
            'PUT',
            '/api/rooms/{id}/participants/{userId}/role',
            0,
            Date.now() - startedAt,
        );
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure(
        'PUT',
        '/api/rooms/{id}/participants/{userId}/role',
        status,
        Date.now() - startedAt,
    );
    const problem = problemFrom(result.response, result.error);
    if (problem.type === PROBLEM_TYPE.cannotChangeOwner) {
        throw new ApiError('cannot-change-owner', 'The owner role cannot be changed.');
    }
    if (status === 404) {
        throw new ApiError('not-found', 'Room or participant not found.');
    }
    if (status === 403) {
        throw new ApiError('not-allowed', 'You are not allowed to change this role.');
    }
    if (status === 400 || isMalformedBody(status, problem)) {
        throw new ApiError('invalid-payload', problemText(problem, 'Invalid role value.'));
    }
    throw new ApiError('role-failed', problemText(problem, `Role change failed (HTTP ${status}).`));
}
export interface AnonymousRoomPair {
    userId: string;
    userSecret: string;
}

// PATCH /api/rooms/{id}/settings: every field is optional; absent means
// unchanged. Tri-state fields clear on explicit null (joinPassword,
// youtubeIframe, displayName). Logged-in callers authenticate with the
// session cookie; anonymous owners pass their browser-kept userId +
// userSecret pair, which the server ignores when a session is present.
// Success resolves with the updated snapshot payload (the new roomId after
// a rename); failures throw ApiError with a stable code.
export async function patchRoomSettings(
    id: string,
    patch: RoomSettingsPatch,
    anonymous?: AnonymousRoomPair | null,
): Promise<RoomSnapshotPayload> {
    const startedAt = Date.now();
    const body: RoomSettingsPatch = { ...patch };
    if (anonymous) {
        body.identity = { userId: anonymous.userId, userSecret: anonymous.userSecret };
    }
    const result = await patchRoomSettingsSdk({ path: { id }, body });
    if (result.error === undefined && result.data !== undefined) {
        return result.data;
    }
    if (result.response === undefined) {
        logApiFailure('PATCH', '/api/rooms/{id}/settings', 0, Date.now() - startedAt);
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure('PATCH', '/api/rooms/{id}/settings', status, Date.now() - startedAt);
    const problem = problemFrom(result.response, result.error);
    if (problem.type === PROBLEM_TYPE.slugTaken) {
        throw new ApiError('slug-taken', 'That slug is already taken.');
    }
    if (problem.type === PROBLEM_TYPE.slugInvalid) {
        throw new ApiError(
            'slug-invalid',
            'That slug is not valid. Use 1–128 chars: a–z, 0–9, - or _.',
        );
    }
    if (status === 404) {
        throw new ApiError('not-found', 'Room not found.');
    }
    if (status === 403) {
        throw new ApiError('not-allowed', 'You are not allowed to change these settings.');
    }
    if (status === 400 || isMalformedBody(status, problem)) {
        throw new ApiError('invalid-payload', problemText(problem, 'Invalid settings value.'));
    }
    throw new ApiError(
        'settings-failed',
        problemText(problem, `Settings failed (HTTP ${status}).`),
    );
}

// POST /api/rooms/{id}/participants/{userId}/kick: the owner removes any
// participant but themself; a moderator removes guests only. The removed
// user's sockets get room:kicked. Resolves with the snapshot without them.
export async function kickParticipant(
    id: string,
    targetUserId: string,
    anonymous?: AnonymousRoomPair | null,
): Promise<RoomSnapshotPayload> {
    const startedAt = Date.now();
    const path = '/api/rooms/{id}/participants/{userId}/kick';
    const body: ParticipantKickRequest = {};
    if (anonymous) {
        body.identity = { userId: anonymous.userId, userSecret: anonymous.userSecret };
    }
    const result = await kickParticipantSdk({ path: { id, userId: targetUserId }, body });
    if (result.error === undefined && result.data !== undefined) {
        return result.data;
    }
    if (result.response === undefined) {
        logApiFailure('POST', path, 0, Date.now() - startedAt);
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure('POST', path, status, Date.now() - startedAt);
    const problem = problemFrom(result.response, result.error);
    if (problem.code === 'cannot_kick_self') {
        throw new ApiError('cannot-kick-self', 'You cannot remove yourself.');
    }
    if (status === 404) {
        throw new ApiError('not-found', 'Room or participant not found.');
    }
    if (status === 403) {
        throw new ApiError('not-allowed', 'You are not allowed to remove this participant.');
    }
    if (status === 400 || isMalformedBody(status, problem)) {
        throw new ApiError(
            'invalid-payload',
            problemText(problem, 'Could not remove this participant.'),
        );
    }
    throw new ApiError('kick-failed', problemText(problem, `Remove failed (HTTP ${status}).`));
}
