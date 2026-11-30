// GET/PATCH /api/admin/users and GET /api/admin/rooms (src/routes/admin/mod.rs,
// src/routes/admin/rooms.rs), through the generated SDK.

import { logApiFailure } from '@bakawatch/shared/telemetry/events.ts';

import {
    listRooms as listRoomsSdk,
    listUsers as listUsersSdk,
    patchUser as patchUserSdk,
} from '../generated';
import type { AdminRoomRow, AdminUserRow } from '../generated/types.gen.ts';
import { type AdminUser, ApiError } from '../types';
import { PROBLEM_TYPE, problemFrom, problemText } from './problem';
import { networkError } from './shared';

// PATCH /api/admin/users/{uid} body (PatchUser in src/routes/admin/mod.rs).
export interface UpdateUserPatch {
    siteRole?: 'user' | 'admin';
    disabled?: boolean;
}

// GET /api/admin/users?limit=&offset= (defaults 50/0, max 200).
export async function listUsers(limit = 50, offset = 0): Promise<AdminUser[]> {
    const startedAt = Date.now();
    const result = await listUsersSdk({ query: { limit, offset } });
    if (result.error === undefined && result.data !== undefined) {
        return result.data.map(toAdminUser);
    }
    if (result.response === undefined) {
        logApiFailure('GET', '/api/admin/users', 0, Date.now() - startedAt);
        throw networkError();
    }
    logApiFailure('GET', '/api/admin/users', result.response.status, Date.now() - startedAt);
    throw adminError(result.response.status, result.error, 'Could not load users.');
}

// PATCH /api/admin/users/{uid}: an admin cannot disable or demote
// themselves (400 self_action_forbidden). A site role other than user or
// admin is refused by the body decoder (422); the role picker never sends one.
export async function updateUser(uid: string, patch: UpdateUserPatch): Promise<AdminUser> {
    const startedAt = Date.now();
    const result = await patchUserSdk({ body: patch, path: { uid } });
    if (result.error === undefined && result.data !== undefined) {
        return toAdminUser(result.data);
    }
    if (result.response === undefined) {
        logApiFailure('PATCH', '/api/admin/users/{uid}', 0, Date.now() - startedAt);
        throw networkError();
    }
    const { status } = result.response;
    logApiFailure('PATCH', '/api/admin/users/{uid}', status, Date.now() - startedAt);
    throw updateUserError(status, result.response, result.error);
}

// The failed PATCH answer as the error the form shows.
function updateUserError(status: number, response: Response, body: unknown): ApiError {
    const problem = problemFrom(response, body);
    if (status === 400 && problem.type === PROBLEM_TYPE.selfActionForbidden) {
        return new ApiError(
            'self-action-forbidden',
            'An admin cannot disable or demote themselves.',
        );
    }
    return adminError(status, body, 'Update failed.');
}

// GET /api/admin/rooms?limit=&offset= (max 200 per page). Pages through
// until total is reached so the admin table shows every room.
export async function listAllRooms(): Promise<AdminRoomRow[]> {
    return collectAllRooms(Date.now());
}

interface RoomPage {
    rooms: AdminRoomRow[];
    total: number;
}

const ROOM_PAGE_LIMIT = 200;

async function fetchRoomPage(offset: number, startedAt: number): Promise<RoomPage> {
    const result = await listRoomsSdk({ query: { limit: ROOM_PAGE_LIMIT, offset } });
    if (result.error !== undefined) {
        if (result.response === undefined) {
            logApiFailure('GET', '/api/admin/rooms', 0, Date.now() - startedAt);
            throw networkError();
        }
        logApiFailure('GET', '/api/admin/rooms', result.response.status, Date.now() - startedAt);
        throw adminError(result.response.status, result.error, 'Could not load rooms.');
    }
    return result.data;
}

async function collectAllRooms(startedAt: number): Promise<AdminRoomRow[]> {
    const all: AdminRoomRow[] = [];
    let total = Number.POSITIVE_INFINITY;
    for (let offset = 0; offset < total;) {
        // oxlint-disable-next-line no-await-in-loop
        const { rooms, total: pageTotal } = await fetchRoomPage(offset, startedAt);
        all.push(...rooms);
        total = pageTotal;
        if (rooms.length === 0) {
            break;
        }
        offset += rooms.length;
    }
    return all;
}

function toAdminUser(data: AdminUserRow): AdminUser {
    return {
        disabled: data.disabled,
        identities: data.identities.map((link) => ({ ...link })),
        loginMethods: [...data.loginMethods],
        role: data.siteRole,
        uid: data.id,
        username: data.username,
    };
}

// Shared 401/403/404 mapping for the admin endpoints (src/routes/admin/mod.rs:
// no session is 401, non-admin is 403, unknown uid is 404 user_not_found).
// The status comes from the problem body; the answer's `status` member
// always matches the HTTP status.
function adminError(status: number, body: unknown, fallback: string): ApiError {
    if (status === 401) {
        return new ApiError('not-logged-in', 'Log in as a site admin first.');
    }
    if (status === 403) {
        return new ApiError('not-allowed', 'Admin only.');
    }
    if (status === 404) {
        return new ApiError('not-found', 'User not found.');
    }
    const problem = problemFrom(undefined, body);
    return new ApiError('admin-failed', problemText(problem, `${fallback} (HTTP ${status}).`));
}
