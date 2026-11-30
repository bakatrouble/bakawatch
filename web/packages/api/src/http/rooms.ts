// Room mutations (delete, kick, participant role, settings) plus the owned-room
// list. The mutations go through the generated SDK; `listMyRooms` uses plain
// fetch.

import { logApiFailure } from '@bakawatch/shared/telemetry/events.ts';

import {
    type CreateRoomRequest,
    type DeleteRequest,
    type ParticipantKickRequest,
    type ParticipantRoleRequest,
    type RoomSettingsPatch,
    type RoomSnapshotPayload,
    createRoomHandler as createRoomHandlerSdk,
    deleteRoomHandler as deleteRoomHandlerSdk,
    kickParticipant as kickParticipantSdk,
    patchRoomSettings as patchRoomSettingsSdk,
    updateParticipantRole as updateParticipantRoleSdk,
} from '../generated';
import { readAnonymousIdentity } from '../realtime/ws';
import { ApiError } from '../types';
import { PROBLEM_TYPE, isMalformedBody, problemFrom, problemText } from './problem';
import { API_BASE, networkError } from './shared';

export type {
    ParticipantKickRequest,
    ParticipantRoleRequest,
    RoomSettingsPatch,
    RoomSnapshotPayload,
} from '../generated';

// GET /api/me/rooms row: every room the logged-in account owns, newest
// first, at most 200.
interface MyRoomCurrentItem {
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
    createdAt: string;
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

// The parsed problem detail (ProblemError is not exported from problem.ts).
type RoomProblem = ReturnType<typeof problemFrom>;

interface FailedAnswer {
    problem: RoomProblem;
    status: number;
}

interface FailedAnswerInput {
    result: { error?: unknown; response?: Response };
    method: string;
    path: string;
    startedAt: number;
}

// Log the failed SDK answer and return its status with the parsed problem.
// A network-level failure (no response) logs 0 and throws the network error.
function failedAnswer(input: FailedAnswerInput): FailedAnswer {
    const { method, path, result, startedAt } = input;
    const { response } = result;
    if (response === undefined) {
        logApiFailure(method, path, 0, Date.now() - startedAt);
        throw networkError();
    }
    logApiFailure(method, path, response.status, Date.now() - startedAt);
    return { problem: problemFrom(response, result.error), status: response.status };
}

// GET /api/me/rooms through plain fetch, which keeps the row validation here
// and logs every failure through `logApiFailure`; the generated SDK also has
// this operation. Session cookie authenticates the call;
// 401 means nobody is logged in.
export async function listMyRooms(): Promise<MyRoomRow[]> {
    const startedAt = Date.now();
    const response = await fetchRoomsResponse(startedAt);
    checkRoomsResponse(response, startedAt);
    const rooms = roomsFieldOf(await readRoomsJson(response));
    if (!Array.isArray(rooms)) {
        throw new ApiError('rooms-failed', 'Could not load rooms.');
    }
    return rooms.filter(isMyRoomRow).slice(0, 200);
}

async function fetchRoomsResponse(startedAt: number): Promise<Response> {
    try {
        return await fetch(`${API_BASE}/api/me/rooms`, { credentials: 'same-origin' });
    } catch {
        logApiFailure('GET', '/api/me/rooms', 0, Date.now() - startedAt);
        throw networkError();
    }
}

function checkRoomsResponse(response: Response, startedAt: number): void {
    if (response.status === 401) {
        logApiFailure('GET', '/api/me/rooms', 401, Date.now() - startedAt);
        throw new ApiError('not-logged-in', 'Log in to see your rooms.');
    }
    if (!response.ok) {
        logApiFailure('GET', '/api/me/rooms', response.status, Date.now() - startedAt);
        throw new ApiError('rooms-failed', `Could not load rooms (HTTP ${response.status}).`);
    }
}

async function readRoomsJson(response: Response): Promise<unknown> {
    try {
        return await response.json();
    } catch {
        throw new ApiError('rooms-failed', 'Could not load rooms.');
    }
}

function roomsFieldOf(body: unknown): unknown {
    if (typeof body === 'object' && body !== null && 'rooms' in body) {
        return (body as { rooms: unknown }).rooms;
    }
    return undefined;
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
    const { displayName } = row as { displayName?: unknown };
    const { permanent } = row as { permanent?: unknown };
    const { viewerCount } = row as { viewerCount?: unknown };
    const { currentItem } = row as { currentItem?: unknown };
    return (
        'createdAt' in row &&
        typeof (row as { createdAt: unknown }).createdAt === 'string' &&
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
    const { thumbnailUrl } = record;
    return thumbnailUrl === undefined || thumbnailUrl === null || typeof thumbnailUrl === 'string';
}

function identityOf(anonymous: AnonymousRoomPair): { userId: string; userSecret: string } {
    return { userId: anonymous.userId, userSecret: anonymous.userSecret };
}

function createRoomBody(
    roomId: string | null,
    anonymous: AnonymousRoomPair | null,
): CreateRoomRequest {
    const body: CreateRoomRequest = {};
    if (roomId !== null) {
        body.roomId = roomId;
    }
    if (anonymous) {
        body.identity = identityOf(anonymous);
    }
    return body;
}

function throwSlugFailure(problem: RoomProblem): void {
    if (problem.type === PROBLEM_TYPE.slugTaken) {
        throw new ApiError('slug-taken', 'That slug is already taken.');
    }
    if (problem.type === PROBLEM_TYPE.slugInvalid) {
        throw new ApiError(
            'slug-invalid',
            'That slug is not valid. Use 1–128 chars: a–z, 0–9, - or _.',
        );
    }
}

function throwCreateRoomFailure(status: number, problem: RoomProblem): never {
    throwSlugFailure(problem);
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

// POST /api/rooms: create a room and answer with its id. `roomId` asks for a
// custom slug (logged-in callers only); null takes a random slug. Logged-in
// callers authenticate with the session cookie; anonymous callers pass their
// browser-kept pair as `identity`. Failures throw ApiError with a stable code.
export async function createRoom(
    roomId: string | null,
    anonymous: AnonymousRoomPair | null,
): Promise<string> {
    const startedAt = Date.now();
    const result = await createRoomHandlerSdk({ body: createRoomBody(roomId, anonymous) });
    if (result.error === undefined && result.data !== undefined) {
        return result.data.roomId;
    }
    const { problem, status } = failedAnswer({
        method: 'POST',
        path: '/api/rooms',
        result,
        startedAt,
    });
    throwCreateRoomFailure(status, problem);
}

function deleteRoomBody(confirm: string): DeleteRequest {
    const pair = readAnonymousIdentity();
    if (!pair) {
        return { confirm };
    }
    return { confirm, identity: { userId: pair.uid, userSecret: pair.secret } };
}

function throwDeleteRoomFailure(status: number, problem: RoomProblem): never {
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

// DELETE /api/rooms/{id}: body `{confirm: "<slug>"}` matches the room slug
// exactly. Logged-in callers authenticate with the session cookie; anonymous
// owners send the browser-kept userId + userSecret pair as `identity`, which
// the server ignores when a session is present.
export async function deleteRoom(id: string, confirm: string): Promise<void> {
    const startedAt = Date.now();
    const result = await deleteRoomHandlerSdk({ body: deleteRoomBody(confirm), path: { id } });
    if (result.error === undefined && result.data !== undefined) {
        return;
    }
    const { problem, status } = failedAnswer({
        method: 'DELETE',
        path: '/api/rooms/{id}',
        result,
        startedAt,
    });
    throwDeleteRoomFailure(status, problem);
}

export type ParticipantRole = 'owner' | 'cohost' | 'guest';

function roleBody(
    role: ParticipantRole,
    anonymous?: AnonymousRoomPair | null,
): ParticipantRoleRequest {
    const body: ParticipantRoleRequest = { role };
    if (anonymous) {
        body.identity = identityOf(anonymous);
    }
    return body;
}

function throwRoleChangeFailure(status: number, problem: RoomProblem): never {
    if (problem.type === PROBLEM_TYPE.lastOwner) {
        throw new ApiError('last-owner', 'The last owner cannot be demoted.');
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

// PUT /api/rooms/{id}/participants/{userId}/role: owner-only participant
// role change.
// socket message. Logged-in callers authenticate with the session cookie;
// anonymous owners pass their browser-kept userId + userSecret pair, which
// the server ignores when a session is present. Success resolves with the
// updated snapshot payload; failures throw ApiError with a stable code.
export async function updateParticipantRole(
    id: string,
    targetUserId: string,
    role: ParticipantRole,
    anonymous?: AnonymousRoomPair | null,
): Promise<RoomSnapshotPayload> {
    const startedAt = Date.now();
    const result = await updateParticipantRoleSdk({
        body: roleBody(role, anonymous),
        path: { id, userId: targetUserId },
    });
    if (result.error === undefined && result.data !== undefined) {
        return result.data;
    }
    const { problem, status } = failedAnswer({
        method: 'PUT',
        path: '/api/rooms/{id}/participants/{userId}/role',
        result,
        startedAt,
    });
    throwRoleChangeFailure(status, problem);
}

export interface AnonymousRoomPair {
    userId: string;
    userSecret: string;
}

function settingsBody(
    patch: RoomSettingsPatch,
    anonymous?: AnonymousRoomPair | null,
): RoomSettingsPatch {
    const body: RoomSettingsPatch = { ...patch };
    if (anonymous) {
        body.identity = identityOf(anonymous);
    }
    return body;
}

function throwSettingsFailure(status: number, problem: RoomProblem): never {
    throwSlugFailure(problem);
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
    const result = await patchRoomSettingsSdk({
        body: settingsBody(patch, anonymous),
        path: { id },
    });
    if (result.error === undefined && result.data !== undefined) {
        return result.data;
    }
    const { problem, status } = failedAnswer({
        method: 'PATCH',
        path: '/api/rooms/{id}/settings',
        result,
        startedAt,
    });
    throwSettingsFailure(status, problem);
}

function kickBody(anonymous?: AnonymousRoomPair | null): ParticipantKickRequest {
    const body: ParticipantKickRequest = {};
    if (anonymous) {
        body.identity = identityOf(anonymous);
    }
    return body;
}

function throwKickFailure(status: number, problem: RoomProblem): never {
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

// POST /api/rooms/{id}/participants/{userId}/kick: the owner removes any
// participant but themself; a co-host removes guests only. The removed
// user's sockets get room:kicked. Resolves with the snapshot without them.
export async function kickParticipant(
    id: string,
    targetUserId: string,
    anonymous?: AnonymousRoomPair | null,
): Promise<RoomSnapshotPayload> {
    const startedAt = Date.now();
    const path = '/api/rooms/{id}/participants/{userId}/kick';
    const result = await kickParticipantSdk({
        body: kickBody(anonymous),
        path: { id, userId: targetUserId },
    });
    if (result.error === undefined && result.data !== undefined) {
        return result.data;
    }
    const { problem, status } = failedAnswer({ method: 'POST', path, result, startedAt });
    throwKickFailure(status, problem);
}
