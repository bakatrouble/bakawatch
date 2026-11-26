// GET/PATCH /api/admin/users and GET /api/admin/rooms (src/routes/admin.rs,
// src/routes/admin_rooms.rs), through the generated SDK.

import { logApiFailure } from '../../telemetry/events';
import {
    listRooms as listRoomsSdk,
    listUsers as listUsersSdk,
    patchUser as patchUserSdk,
} from '../generated';
import { type AdminUser, ApiError } from '../types';
import { PROBLEM_TYPE, problemFrom, problemText } from './problem';
import { networkError } from './shared';

// GET /api/admin/users row (AdminUserRow in src/routes/admin.rs).
export interface AdminApiUser {
    id: string;
    username: string;
    siteRole: string;
    disabled: boolean;
    loginMethods: string[];
    identities: { provider: string; linkedAt: string }[];
    createdAt: string;
}

// PATCH /api/admin/users/{uid} body (PatchUser in src/routes/admin.rs).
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
// themselves (400 self_action_forbidden); other bad roles are
// 400 invalid_site_role.
export async function updateUser(uid: string, patch: UpdateUserPatch): Promise<AdminUser> {
    const startedAt = Date.now();
    const result = await patchUserSdk({ path: { uid }, body: patch });
    if (result.error === undefined && result.data !== undefined) {
        return toAdminUser(result.data);
    }
    if (result.response === undefined) {
        logApiFailure('PATCH', '/api/admin/users/{uid}', 0, Date.now() - startedAt);
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure('PATCH', '/api/admin/users/{uid}', status, Date.now() - startedAt);
    const body = result.error;
    const problem = problemFrom(result.response, body);
    if (status === 400 && problem.type === PROBLEM_TYPE.selfActionForbidden) {
        throw new ApiError(
            'self-action-forbidden',
            'An admin cannot disable or demote themselves.',
        );
    }
    if (status === 400 && problem.type === PROBLEM_TYPE.invalidSiteRole) {
        throw new ApiError('invalid-role', 'Site role must be "user" or "admin".');
    }
    throw adminError(status, body, 'Update failed.');
}

// GET /api/admin/rooms row (AdminRoomRow in src/routes/admin_rooms.rs).
export interface AdminRoomRow {
    id: string;
    slug: string;
    ownerId: string;
    ownerKind: string;
    participantCount: number;
    createdAt: number;
}

// GET /api/admin/rooms?limit=&offset= (max 200 per page). Pages through
// until total is reached so the admin table shows every room.
export async function listAllRooms(): Promise<AdminRoomRow[]> {
    const all: AdminRoomRow[] = [];
    const limit = 200;
    let offset = 0;
    let total = Number.POSITIVE_INFINITY;
    const startedAt = Date.now();
    while (offset < total) {
        const result = await listRoomsSdk({ query: { limit, offset } });
        if (result.error !== undefined) {
            if (result.response === undefined) {
                logApiFailure('GET', '/api/admin/rooms', 0, Date.now() - startedAt);
                throw networkError();
            }
            logApiFailure(
                'GET',
                '/api/admin/rooms',
                result.response.status,
                Date.now() - startedAt,
            );
            throw adminError(result.response.status, result.error, 'Could not load rooms.');
        }
        // listRooms answers 200 + {rooms, total} as untyped JSON.
        const page = result.data as { rooms?: unknown; total?: unknown };
        if (!Array.isArray(page.rooms) || typeof page.total !== 'number') {
            logApiFailure('GET', '/api/admin/rooms', 200, Date.now() - startedAt);
            throw adminError(200, result.data, 'Could not load rooms.');
        }
        all.push(...(page.rooms as AdminRoomRow[]));
        total = page.total;
        if (page.rooms.length === 0) {
            break;
        }
        offset += page.rooms.length;
    }
    return all;
}

function toAdminUser(data: AdminApiUser): AdminUser {
    return {
        uid: data.id,
        username: data.username,
        role: data.siteRole === 'admin' ? 'admin' : 'user',
        disabled: data.disabled,
        loginMethods: [...data.loginMethods],
        identities: data.identities.map((link) => ({ ...link })),
    };
}

// Shared 401/403/404 mapping for the admin endpoints (src/routes/admin.rs:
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
